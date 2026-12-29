//! `read_image_metadata(path)`: one row for each file. Files are opened through DuckDB, so every
//! place it can reach works, and only the parts that hold notes are fetched.

use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicUsize, Ordering},
};

use duckdb_neo::{
    DuckDBType, Error, Result,
    bind_arguments::BindArguments,
    connection::Context,
    data_chunk::DataChunk,
    enums::LogicalTypeID,
    extension::Extension,
    file::{File, FileBuilder, FileSystem},
    signature::{FunctionDocumentationBuilder, FunctionParameter, SignatureBuilder},
    table_function::{
        BindFunctionHandle, ExecColumnInfo, InitColumnData, OrderPreservation, TableFunctionBuilder,
        TableFunctionCallbacks,
    },
    types::{Any, List},
    vector::Unknown,
};
use image_metadata_reader::{FIELDS, Source};

use crate::{
    CATEGORY,
    fields::{column_type, write_column},
};

const NAME: &str = "read_image_metadata";

/// How many files a worker reads before it hands over their rows.
const FILES_AT_ONCE: usize = 16;

struct PictureFile {
    file: File,
    size: u64,
    remote: bool,
}

impl Source for PictureFile {
    type Error = Error;

    fn size(&self) -> u64 {
        self.size
    }

    fn read_exact_at(&mut self, position: u64, buffer: &mut [u8]) -> Result<()> {
        self.file.read_exact_at(position as usize, buffer)
    }

    fn least_read(&self) -> u64 {
        if self.remote { 64 * 1024 } else { 8 * 1024 }
    }
}

struct Files {
    paths: Vec<String>,
    /// The next file nobody has taken yet.
    next: AtomicUsize,
}

struct ReadImageMetadata;

impl TableFunctionCallbacks for ReadImageMetadata {
    /// The patterns. A prepared statement keeps them, so the files are looked up anew each time.
    type BindData = Vec<String>;
    type GlobalState = Files;
    type LocalState = ();

    fn bind(
        &self,
        context: &Context,
        arguments: BindArguments,
        columns: BindFunctionHandle<'_>,
    ) -> Result<Self::BindData> {
        let path = arguments.arg(0)?;
        let patterns = match path.logical_type()?.id()? {
            LogicalTypeID::Varchar => vec![path.resolved_value::<String>()?.flatten()],
            LogicalTypeID::List => match path.resolved_value::<List<String>>()?.flatten() {
                Some(paths) => paths.0,
                None => vec![None],
            },
            _ => return Err(Error::invalid_input(format!("{NAME} needs a path or a list of paths"))),
        };

        let patterns: Option<Vec<String>> = patterns.into_iter().collect();
        let patterns = patterns.ok_or_else(|| Error::invalid_input(format!("{NAME} cannot read a NULL path")))?;

        columns.add_result_column("filename", &String::logical_type(context)?)?;
        for field in FIELDS {
            columns.add_result_column(field.name, &column_type(context, field)?)?;
        }
        columns.set_order(OrderPreservation::None)?;
        Ok(patterns)
    }

    fn init_global_state(
        &self,
        context: &Context,
        patterns: &Self::BindData,
        _columns: InitColumnData<'_>,
    ) -> Result<Option<Self::GlobalState>> {
        let files = FileSystem::new(context)?;
        let mut paths = Vec::new();
        for pattern in patterns {
            let mut found = files.glob(pattern)?;
            if found.is_empty() {
                return Err(Error::invalid_input(format!("No files found that match the pattern \"{pattern}\"")));
            }
            found.sort();
            paths.extend(found);
        }
        Ok(Some(Files { paths, next: AtomicUsize::new(0) }))
    }

    fn init_local_state(
        &self,
        _context: &Context,
        _patterns: &Self::BindData,
        _files: Option<&Self::GlobalState>,
        _columns: InitColumnData<'_>,
    ) -> Result<Option<Self::LocalState>> {
        Ok(None)
    }

    fn max_threads(
        &self,
        _context: &Context,
        _patterns: &Self::BindData,
        files: Option<&Self::GlobalState>,
        _columns: InitColumnData<'_>,
    ) -> Result<Option<NonZeroUsize>> {
        Ok(files.and_then(|files| NonZeroUsize::new(files.paths.len().div_ceil(FILES_AT_ONCE))))
    }

    fn progress(
        &self,
        _context: &Context,
        _patterns: &Self::BindData,
        files: Option<&Self::GlobalState>,
    ) -> Result<Option<f64>> {
        Ok(files.map(|files| {
            let all = files.paths.len();
            files.next.load(Ordering::Relaxed).min(all) as f64 / all.max(1) as f64
        }))
    }

    fn exec(
        &self,
        context: &Context,
        _patterns: &Self::BindData,
        _local_state: Option<&mut Self::LocalState>,
        files: Option<&Self::GlobalState>,
        output: &mut DataChunk,
        columns: ExecColumnInfo<'_>,
    ) -> Result<()> {
        let Files { paths, next } =
            files.ok_or_else(|| Error::internal(format!("{NAME}: the shared state is missing")))?;
        let start = next.fetch_add(FILES_AT_ONCE, Ordering::Relaxed).min(paths.len());
        let paths = &paths[start..(start + FILES_AT_ONCE).min(paths.len())];

        let wanted = (0..columns.count()?).map(|position| columns.get_column_index(position));
        let wanted = wanted.collect::<Result<Vec<_>>>()?;
        let files = FileSystem::new(context)?;
        let mut rows = Vec::with_capacity(paths.len());
        // Asking for the names alone opens no file.
        if wanted.iter().any(|column| *column > 0) {
            for path in paths {
                let file = FileBuilder::new(&files, path)?.read().open()?;
                let (size, remote) = (file.size()?, files.is_remote(path)?);
                rows.push(image_metadata_reader::read(PictureFile { file, size, remote })?);
            }
        }

        for (position, column) in wanted.into_iter().enumerate() {
            let mut vector = output.get_vector_at_mut::<Unknown>(position)?;
            vector.set_size(paths.len())?;
            match column.checked_sub(1) {
                None => {
                    let mut names = vector.cast::<String>()?;
                    let mut writer = names.writer()?;
                    for (index, path) in paths.iter().enumerate() {
                        writer.set(index, path)?;
                    }
                }
                Some(field) => write_column(vector, &FIELDS[field], &rows)?,
            }
        }
        Ok(())
    }
}

pub fn register(extension: &Extension) -> Result<()> {
    TableFunctionBuilder::new(
        NAME,
        SignatureBuilder::new().param(FunctionParameter::new::<Any>("path")).documentation(
            FunctionDocumentationBuilder::new()
                .description(
                    "One row for each picture file that matches a path, a pattern or a list of them: size, camera, \
                     place, words and AI marks. Only the parts of a file that hold them are read.",
                )
                .add_example("Every photo in a folder", "FROM read_image_metadata('photos/**/*.jpg')")
                .add_category(CATEGORY),
        ),
        ReadImageMetadata,
    )
    .with_projection_pushdown(true)
    .with_progress()
    .register(extension)
}

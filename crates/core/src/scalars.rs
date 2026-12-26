//! `image_metadata(data)` and `image_ai_origin(data)`: pictures that are already in a query, from
//! `read_blob` or from a column of a table.

use duckdb_neo::{
    DuckDBType, Result,
    connection::Context,
    data_chunk::VectorCollection,
    extension::Extension,
    scalar::{ScalarCallbacks, ScalarFunctionBuilder},
    signature::{FunctionDocumentationBuilder, FunctionParameter, SignatureBuilder},
    types::{BlobValue, Struct},
    vector::{Unknown, Vector},
};
use image_metadata_reader::Metadata;

use crate::{
    CATEGORY,
    fields::{ai_origin, record_type, write_all, write_record},
};

/// The notes of every picture in the first argument.
fn read_all(vectors: &VectorCollection) -> Result<Vec<Option<Metadata>>> {
    let data = vectors.get_vector_at::<BlobValue>(0)?;
    let read = |bytes: &[u8]| {
        let Ok(picture) = image_metadata_reader::read(bytes);
        picture
    };
    Ok(data.reader()?.iter().map(|bytes| bytes.and_then(read)).collect())
}

struct ImageMetadata;

impl ScalarCallbacks for ImageMetadata {
    type BindData = ();
    type InitData = ();

    fn exec(
        &self,
        _context: &Context,
        _bind_data: Option<&Self::BindData>,
        _init_data: Option<&mut Self::InitData>,
        vectors: &mut VectorCollection,
        output: Vector<'_, Unknown>,
    ) -> Result<()> {
        let mut output = output.cast::<Struct>()?;
        output.set_size(vectors.row_count()?)?;
        let rows = read_all(vectors)?;
        if let Some(parts) = output.children_mut() {
            write_record(parts, &rows)?;
        }
        write_all(&mut output.writer()?, &rows, |_| Some(()))
    }
}

struct ImageAiOrigin;

impl ScalarCallbacks for ImageAiOrigin {
    type BindData = ();
    type InitData = ();

    fn exec(
        &self,
        _context: &Context,
        _bind_data: Option<&Self::BindData>,
        _init_data: Option<&mut Self::InitData>,
        vectors: &mut VectorCollection,
        output: Vector<'_, Unknown>,
    ) -> Result<()> {
        let mut output = output.cast::<String>()?;
        output.set_size(vectors.row_count()?)?;
        let rows = read_all(vectors)?;
        write_all(&mut output.writer()?, &rows, ai_origin)
    }
}

pub fn register(extension: &Extension) -> Result<()> {
    let signature = |documentation: FunctionDocumentationBuilder| {
        SignatureBuilder::new()
            .param(FunctionParameter::new::<BlobValue>("data"))
            .documentation(documentation.add_category(CATEGORY))
    };
    ScalarFunctionBuilder::new(
        "image_metadata",
        signature(
            FunctionDocumentationBuilder::new()
                .description(
                    "What a picture says about itself: size, camera, place, words and AI marks. \
                     NULL when the bytes are not a picture in a known format.",
                )
                .add_example(
                    "The camera of each photo",
                    "SELECT filename, image_metadata(content).camera_model FROM read_blob('photos/*.jpg')",
                ),
        )
        .return_type(record_type(extension)?),
        ImageMetadata,
    )
    .register(extension)?;
    ScalarFunctionBuilder::new(
        "image_ai_origin",
        signature(
            FunctionDocumentationBuilder::new()
                .description(
                    "'generated' when a picture is marked as made with AI, 'edited' when it is marked as \
                     partly made with AI, NULL when it carries no such mark.",
                )
                .add_example(
                    "Pictures by origin",
                    "SELECT image_ai_origin(content), count(*) FROM pictures GROUP BY ALL",
                ),
        )
        .return_type(String::logical_type(extension)?),
        ImageAiOrigin,
    )
    .register(extension)
}

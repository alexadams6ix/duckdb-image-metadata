//! The functions of the extension. What is read from a picture is decided in
//! `image_metadata_reader`; here it becomes columns.

use duckdb_neo::{Result, extension::Extension};

mod fields;
mod scalars;
mod scan;

/// The category of every function here in `duckdb_functions()`.
const CATEGORY: &str = "image";

pub fn register(extension: &Extension) -> Result<()> {
    scalars::register(extension)?;
    scan::register(extension)
}

//! Writes the fields of the reader into DuckDB: as the parts of the record that `image_metadata`
//! gives, and as the columns of `read_image_metadata`.

use std::borrow::Borrow;

use duckdb_neo::{
    Result,
    connection::FFILink,
    data_chunk::ChildrenMut,
    logical_type::LogicalType,
    types::{List, TimestampValue},
    vector::{ChildVector, Unknown, Vector, VectorWriter, WritableNativeElement},
};
use image_metadata_reader::{FIELDS, Field, Metadata, Value};

type Row = Option<Metadata>;

fn sql_type(field: &Field) -> &'static str {
    match field.value {
        Value::Flag(_) => "BOOLEAN",
        Value::Number(_) => "UINTEGER",
        Value::Fraction(_) => "DOUBLE",
        Value::Time(_) => "TIMESTAMP",
        Value::Text(_) => "VARCHAR",
        Value::Words(_) => "VARCHAR[]",
    }
}

pub fn column_type<L: FFILink>(link: &L, field: &Field) -> Result<LogicalType> {
    LogicalType::from_text(link, sql_type(field))
}

/// All fields as one record.
pub fn record_type<L: FFILink>(link: &L) -> Result<LogicalType> {
    let fields: Vec<String> = FIELDS.iter().map(|field| format!("{} {}", field.name, sql_type(field))).collect();
    LogicalType::from_text(link, &format!("STRUCT({})", fields.join(", ")))
}

/// Write one field of every row. A column of a table and a part of a record are different types
/// with the same methods, hence a macro.
macro_rules! write_field {
    ($vector:expr, $field:expr, $rows:expr) => {{
        let rows = $rows;
        match $field.value {
            Value::Flag(value) => {
                write_all(&mut $vector.cast::<bool>()?.writer()?, rows, |picture| Some(value(picture)))
            }
            Value::Number(value) => write_all(&mut $vector.cast::<u32>()?.writer()?, rows, value),
            Value::Fraction(value) => write_all(&mut $vector.cast::<f64>()?.writer()?, rows, value),
            Value::Time(value) => write_all(&mut $vector.cast::<TimestampValue>()?.writer()?, rows, |picture| {
                value(picture).map(TimestampValue)
            }),
            Value::Text(value) => write_all(&mut $vector.cast::<String>()?.writer()?, rows, value),
            Value::Words(value) => {
                let mut vector = $vector.cast::<List<String>>()?;
                vector.set_child_size(rows.iter().flatten().map(|picture| value(picture).len()).sum())?;
                let mut writer = vector.list_writer()?;
                for (index, row) in rows.iter().enumerate() {
                    match row {
                        Some(picture) => {
                            writer.set_elements(index, value(picture).iter().map(|word| Some(word.as_str())))?
                        }
                        None => writer.set_null(index)?,
                    }
                }
                Ok(())
            }
        }
    }};
}

/// Fill a column of a table; its size must be set already.
pub fn write_column(vector: Vector<'_, Unknown>, field: &Field, rows: &[Row]) -> Result<()> {
    write_field!(vector, field, rows)
}

/// Fill the parts of a record.
pub fn write_record(mut parts: ChildrenMut<'_>, rows: &[Row]) -> Result<()> {
    for (index, field) in FIELDS.iter().enumerate() {
        let part: ChildVector<'_, Unknown> = parts.get_untyped_vector_at_mut(index)?;
        write_field!(part, field, rows)?;
    }
    Ok(())
}

/// A missing row and a missing value are both NULL.
pub fn write_all<'r, T, V>(
    writer: &mut VectorWriter<'_, T>,
    rows: &'r [Row],
    value: impl Fn(&'r Metadata) -> Option<V>,
) -> Result<()>
where
    T: WritableNativeElement,
    V: Borrow<T::Write>,
{
    for (index, row) in rows.iter().enumerate() {
        match row.as_ref().and_then(&value) {
            Some(value) => writer.set(index, value.borrow())?,
            None => writer.set_null(index)?,
        }
    }
    Ok(())
}

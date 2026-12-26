//! The one list of what a picture can say: names, SQL types and where each value comes from. The
//! record of `image_metadata` and the columns of `read_image_metadata` are both made from it.

use std::borrow::Borrow;

use duckdb_neo::{
    Result,
    connection::FFILink,
    data_chunk::ChildrenMut,
    logical_type::LogicalType,
    types::{List, TimestampValue},
    vector::{ChildVector, Unknown, Vector, VectorWriter, WritableNativeElement},
};
use image_metadata_reader::Metadata;

type Row = Option<Metadata>;

enum Kind {
    Flag(fn(&Metadata) -> bool),
    Number(fn(&Metadata) -> Option<u32>),
    Fraction(fn(&Metadata) -> Option<f64>),
    Time(fn(&Metadata) -> Option<i64>),
    Text(fn(&Metadata) -> Option<&str>),
    Words(fn(&Metadata) -> &[String]),
}

pub struct Field {
    pub name: &'static str,
    kind: Kind,
}

const fn field(name: &'static str, kind: Kind) -> Field {
    Field { name, kind }
}

pub const FIELDS: &[Field] = &[
    field("format", Kind::Text(|picture| Some(picture.format.name()))),
    field("width", Kind::Number(|picture| picture.width)),
    field("height", Kind::Number(|picture| picture.height)),
    field("orientation", Kind::Number(|picture| picture.orientation)),
    field("taken_at", Kind::Time(|picture| picture.taken_at)),
    field("camera_make", Kind::Text(|picture| picture.camera_make.as_deref())),
    field("camera_model", Kind::Text(|picture| picture.camera_model.as_deref())),
    field("lens_model", Kind::Text(|picture| picture.lens_model.as_deref())),
    field("focal_length", Kind::Fraction(|picture| picture.focal_length)),
    field("f_number", Kind::Fraction(|picture| picture.f_number)),
    field("exposure_time", Kind::Fraction(|picture| picture.exposure_time)),
    field("iso", Kind::Number(|picture| picture.iso)),
    field("latitude", Kind::Fraction(|picture| picture.latitude)),
    field("longitude", Kind::Fraction(|picture| picture.longitude)),
    field("altitude", Kind::Fraction(|picture| picture.altitude)),
    field("software", Kind::Text(|picture| picture.software.as_deref())),
    field("title", Kind::Text(|picture| picture.title.as_deref())),
    field("description", Kind::Text(|picture| picture.description.as_deref())),
    field("creator", Kind::Text(|picture| picture.creator.as_deref())),
    field("copyright", Kind::Text(|picture| picture.copyright.as_deref())),
    field("keywords", Kind::Words(|picture| &picture.keywords)),
    field("ai_origin", Kind::Text(ai_origin)),
    field("ai_evidence", Kind::Text(|picture| picture.ai.as_ref().map(|ai| ai.evidence.name()))),
    field("ai_system", Kind::Text(|picture| picture.ai.as_ref()?.system.as_deref())),
    field("has_c2pa", Kind::Flag(|picture| picture.has_c2pa)),
];

/// `generated`, `edited` or nothing.
pub fn ai_origin(picture: &Metadata) -> Option<&str> {
    picture.ai.as_ref().map(|ai| ai.origin.name())
}

impl Field {
    pub fn logical_type<L: FFILink>(&self, link: &L) -> Result<LogicalType> {
        LogicalType::from_text(link, self.sql_type())
    }

    fn sql_type(&self) -> &'static str {
        match self.kind {
            Kind::Flag(_) => "BOOLEAN",
            Kind::Number(_) => "UINTEGER",
            Kind::Fraction(_) => "DOUBLE",
            Kind::Time(_) => "TIMESTAMP",
            Kind::Text(_) => "VARCHAR",
            Kind::Words(_) => "VARCHAR[]",
        }
    }
}

/// All fields as one record.
pub fn record_type<L: FFILink>(link: &L) -> Result<LogicalType> {
    let fields: Vec<String> = FIELDS.iter().map(|field| format!("{} {}", field.name, field.sql_type())).collect();
    LogicalType::from_text(link, &format!("STRUCT({})", fields.join(", ")))
}

/// Write one field of every row. A column of a table and a part of a record are different types
/// with the same methods, hence a macro.
macro_rules! write_field {
    ($vector:expr, $field:expr, $rows:expr) => {{
        let rows = $rows;
        match $field.kind {
            Kind::Flag(value) => {
                write_all(&mut $vector.cast::<bool>()?.writer()?, rows, |picture| Some(value(picture)))
            }
            Kind::Number(value) => write_all(&mut $vector.cast::<u32>()?.writer()?, rows, value),
            Kind::Fraction(value) => write_all(&mut $vector.cast::<f64>()?.writer()?, rows, value),
            Kind::Time(value) => write_all(&mut $vector.cast::<TimestampValue>()?.writer()?, rows, |picture| {
                value(picture).map(TimestampValue)
            }),
            Kind::Text(value) => write_all(&mut $vector.cast::<String>()?.writer()?, rows, value),
            Kind::Words(value) => {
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

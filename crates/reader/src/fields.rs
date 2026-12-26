//! The one list of what a picture can say: the names of the fields and where each value comes from.
//! Every database gets its columns from it.

use crate::Metadata;

/// Where a value comes from, by the type it has.
pub enum Value {
    Flag(fn(&Metadata) -> bool),
    Number(fn(&Metadata) -> Option<u32>),
    Fraction(fn(&Metadata) -> Option<f64>),
    /// Microseconds since 1970, by the clock of the camera.
    Time(fn(&Metadata) -> Option<i64>),
    Text(fn(&Metadata) -> Option<&str>),
    Words(fn(&Metadata) -> &[String]),
}

pub struct Field {
    pub name: &'static str,
    pub value: Value,
}

const fn field(name: &'static str, value: Value) -> Field {
    Field { name, value }
}

pub const FIELDS: &[Field] = &[
    field("format", Value::Text(|picture| Some(picture.format.name()))),
    field("width", Value::Number(|picture| picture.width)),
    field("height", Value::Number(|picture| picture.height)),
    field("orientation", Value::Number(|picture| picture.orientation)),
    field("taken_at", Value::Time(|picture| picture.taken_at)),
    field("camera_make", Value::Text(|picture| picture.camera_make.as_deref())),
    field("camera_model", Value::Text(|picture| picture.camera_model.as_deref())),
    field("lens_model", Value::Text(|picture| picture.lens_model.as_deref())),
    field("focal_length", Value::Fraction(|picture| picture.focal_length)),
    field("f_number", Value::Fraction(|picture| picture.f_number)),
    field("exposure_time", Value::Fraction(|picture| picture.exposure_time)),
    field("iso", Value::Number(|picture| picture.iso)),
    field("latitude", Value::Fraction(|picture| picture.latitude)),
    field("longitude", Value::Fraction(|picture| picture.longitude)),
    field("altitude", Value::Fraction(|picture| picture.altitude)),
    field("software", Value::Text(|picture| picture.software.as_deref())),
    field("title", Value::Text(|picture| picture.title.as_deref())),
    field("description", Value::Text(|picture| picture.description.as_deref())),
    field("creator", Value::Text(|picture| picture.creator.as_deref())),
    field("copyright", Value::Text(|picture| picture.copyright.as_deref())),
    field("keywords", Value::Words(|picture| &picture.keywords)),
    field("ai_origin", Value::Text(Metadata::ai_origin)),
    field("ai_evidence", Value::Text(|picture| picture.ai.map(|ai| ai.evidence.name()))),
    field("ai_system", Value::Text(|picture| picture.ai_system.as_deref())),
    field("has_c2pa", Value::Flag(|picture| picture.has_c2pa)),
];

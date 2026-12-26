//! Reads what a picture file says about itself: its size, the notes of the camera, the words
//! people wrote into it, and whether it is marked as made or edited with AI.
//!
//! Only the parts of a file that can hold such notes are fetched through [`Source`], so a picture
//! in a bucket is not downloaded whole. Pixels are never decoded. A damaged file gives fewer
//! fields; only the source itself can fail.

#![forbid(unsafe_code)]

mod ai;
mod bmff;
mod cursor;
mod fields;
mod jpeg;
mod metadata;
mod png;
mod source;
mod text;
mod tiff;
mod webp;
mod xmp;

pub use ai::{Ai, AiEvidence, AiOrigin};
pub use fields::{FIELDS, Field, Value};
pub use metadata::{Format, Metadata};
pub use source::Source;

use metadata::Notes;
use source::Reader;

/// Read the notes of one picture, or `None` when the bytes are not a picture in a known format.
pub fn read<S: Source>(source: S) -> Result<Option<Metadata>, S::Error> {
    let mut file = Reader::new(source);
    let Some(format) = detect(&mut file)? else {
        return Ok(None);
    };
    let mut notes = Notes::default();
    match format {
        Format::Jpeg => jpeg::scan(&mut file, &mut notes)?,
        Format::Png => png::scan(&mut file, &mut notes)?,
        Format::Webp => webp::scan(&mut file, &mut notes)?,
        Format::Avif | Format::Heic => bmff::scan(&mut file, &mut notes)?,
        Format::Tiff => notes.exif = Some(tiff::scan(&mut file)?),
        Format::Gif => {
            notes.size = file.bytes(6, 4)?.map(|size| {
                let side = |at: usize| u32::from(u16::from_le_bytes([size[at], size[at + 1]]));
                (side(0), side(2))
            })
        }
    }
    Ok(Some(notes.into_metadata(format)))
}

fn detect<S: Source>(file: &mut Reader<S>) -> Result<Option<Format>, S::Error> {
    let length = file.size().min(64) as usize;
    let head = file.bytes(0, length)?.unwrap_or_default();
    Ok(match head {
        [0xFF, 0xD8, 0xFF, ..] => Some(Format::Jpeg),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', ..] => Some(Format::Png),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Format::Gif),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Format::Webp),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Some(Format::Tiff),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => bmff::brand(head),
        _ => None,
    })
}

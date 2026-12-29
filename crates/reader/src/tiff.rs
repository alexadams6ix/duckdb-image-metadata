//! TIFF directories: a TIFF file is made of them, and the EXIF block of every other format is a
//! small TIFF file of its own.

use crate::{
    source::{MAX_BLOCK, Reader, Source},
    text,
};

/// What one set of directories says.
#[derive(Default)]
pub(crate) struct Exif {
    pub size: Option<(u32, u32)>,
    pub orientation: Option<u32>,
    pub taken_at: Option<i64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub focal_length: Option<f64>,
    pub f_number: Option<f64>,
    pub exposure_time: Option<f64>,
    pub iso: Option<u32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude: Option<f64>,
    pub software: Option<String>,
    pub description: Option<String>,
    pub creator: Option<String>,
    pub copyright: Option<String>,
    pub comment: Option<String>,
    pub xmp: Option<Vec<u8>>,
    pub c2pa: Option<Vec<u8>>,
}

/// Reduced copies of the picture that a directory may point at; the full picture can be among them.
const MAX_SUB_DIRECTORIES: usize = 16;

/// Read an EXIF block that has already been taken out of a picture.
pub(crate) fn from_block(block: &[u8]) -> Exif {
    let block = block.strip_prefix(b"Exif\0\0").unwrap_or(block);
    let Ok(exif) = scan(&mut Reader::new(block));
    exif
}

pub(crate) fn scan<S: Source>(file: &mut Reader<S>) -> Result<Exif, S::Error> {
    let mut exif = Exif::default();
    let little = match file.bytes(0, 4)? {
        Some([b'I', b'I', 42, 0]) => true,
        Some([b'M', b'M', 0, 42]) => false,
        _ => return Ok(exif),
    };
    let mut tiff = Tiff { file, little };
    let Some(first) = tiff.file.bytes(4, 4)?.map(|bytes| number(bytes, little)) else {
        return Ok(exif);
    };

    let main = tiff.directory(first)?;
    exif.size = tiff.size(&main)?;
    for offset in tiff.numbers(&main, 0x014A, MAX_SUB_DIRECTORIES)? {
        let directory = tiff.directory(offset)?;
        let size = tiff.size(&directory)?;
        exif.size = larger(exif.size, size);
    }
    exif.description = tiff.text(&main, 0x010E)?;
    exif.camera_make = tiff.text(&main, 0x010F)?;
    exif.camera_model = tiff.text(&main, 0x0110)?;
    exif.orientation = tiff.number(&main, 0x0112)?.filter(|value| (1..=8).contains(value));
    exif.software = tiff.text(&main, 0x0131)?;
    exif.creator = tiff.text(&main, 0x013B)?;
    exif.copyright = tiff.text(&main, 0x8298)?;
    exif.xmp = tiff.data(&main, 0x02BC)?.map(|(_, data)| data);
    exif.c2pa = tiff.data(&main, 0xCD41)?.map(|(_, data)| data);

    if let Some(offset) = tiff.number(&main, 0x8769)? {
        let photo = tiff.directory(offset)?;
        // A camera without a clock fills the first with zeros.
        let times = [tiff.text(&photo, 0x9003)?, tiff.text(&photo, 0x9004)?];
        exif.taken_at = times.iter().flatten().find_map(|time| text::timestamp(time));
        exif.exposure_time = tiff.fraction(&photo, 0x829A)?;
        exif.f_number = tiff.fraction(&photo, 0x829D)?.filter(|value| *value > 0.0);
        exif.iso = tiff.number(&photo, 0x8827)?.filter(|value| *value > 0);
        exif.focal_length = tiff.fraction(&photo, 0x920A)?.filter(|value| *value > 0.0);
        exif.lens_model = tiff.text(&photo, 0xA434)?;
        exif.comment = tiff.comment(&photo)?;
    }

    if let Some(offset) = tiff.number(&main, 0x8825)? {
        let place = tiff.directory(offset)?;
        exif.latitude = tiff.degrees(&place, 2, 1, *b"NS", 90.0)?;
        exif.longitude = tiff.degrees(&place, 4, 3, *b"EW", 180.0)?;
        // Half a position is no position.
        if exif.latitude.is_none() || exif.longitude.is_none() {
            (exif.latitude, exif.longitude) = (None, None);
        }
        let below_the_sea = tiff.number(&place, 5)?.is_some_and(|side| side % 2 == 1);
        let altitude = tiff.fraction(&place, 6)?;
        exif.altitude = altitude.map(|metres| if below_the_sea { -metres.abs() } else { metres });
    }
    Ok(exif)
}

fn larger(one: Option<(u32, u32)>, other: Option<(u32, u32)>) -> Option<(u32, u32)> {
    let area = |size: Option<(u32, u32)>| size.map(|(width, height)| u64::from(width) * u64::from(height));
    if area(other) > area(one) { other } else { one }
}

struct Entry {
    tag: u32,
    kind: u32,
    count: u32,
    /// The value itself when it fits into four bytes, else where it stands.
    value: [u8; 4],
}

struct Tiff<'f, S> {
    file: &'f mut Reader<S>,
    little: bool,
}

fn number(bytes: &[u8], little: bool) -> u32 {
    let add = |number: u32, byte: &u8| number << 8 | u32::from(*byte);
    match little {
        true => bytes.iter().rev().fold(0, add),
        false => bytes.iter().fold(0, add),
    }
}

impl<S: Source> Tiff<'_, S> {
    fn directory(&mut self, offset: u32) -> Result<Vec<Entry>, S::Error> {
        let (start, little) = (u64::from(offset), self.little);
        let Some(count) = self.file.bytes(start, 2)?.map(|bytes| number(bytes, little)) else {
            return Ok(Vec::new());
        };
        let table = self.file.block(start + 2, u64::from(count) * 12)?.unwrap_or_default();
        Ok(table
            .as_chunks::<12>()
            .0
            .iter()
            .map(|entry| Entry {
                tag: number(&entry[..2], little),
                kind: number(&entry[2..4], little),
                count: number(&entry[4..8], little),
                value: [entry[8], entry[9], entry[10], entry[11]],
            })
            .collect())
    }

    /// The kind of a value and its bytes.
    fn data(&mut self, directory: &[Entry], tag: u32) -> Result<Option<(u32, Vec<u8>)>, S::Error> {
        let Some(entry) = directory.iter().find(|entry| entry.tag == tag) else {
            return Ok(None);
        };
        let size = match entry.kind {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return Ok(None),
        };
        let length = size * u64::from(entry.count);
        // All of a value or nothing: a place without its minutes is another place.
        let data = match length {
            1..=4 => Some(entry.value[..length as usize].to_vec()),
            5..=MAX_BLOCK => {
                let start = u64::from(number(&entry.value, self.little));
                self.file.bytes(start, length as usize)?.map(<[u8]>::to_vec)
            }
            _ => None,
        };
        Ok(data.map(|data| (entry.kind, data)))
    }

    fn numbers(&mut self, directory: &[Entry], tag: u32, most: usize) -> Result<Vec<u32>, S::Error> {
        let little = self.little;
        let (size, data) = match self.data(directory, tag)? {
            Some((1 | 7, data)) => (1, data),
            Some((3, data)) => (2, data),
            Some((4 | 13, data)) => (4, data),
            _ => return Ok(Vec::new()),
        };
        Ok(data.chunks_exact(size).take(most).map(|bytes| number(bytes, little)).collect())
    }

    fn number(&mut self, directory: &[Entry], tag: u32) -> Result<Option<u32>, S::Error> {
        Ok(self.numbers(directory, tag, 1)?.first().copied())
    }

    /// A zero below the line stands for "unknown".
    fn fractions(&mut self, directory: &[Entry], tag: u32) -> Result<Vec<Option<f64>>, S::Error> {
        let little = self.little;
        let (signed, data) = match self.data(directory, tag)? {
            Some((kind @ (5 | 10), data)) => (kind == 10, data),
            _ => return Ok(Vec::new()),
        };
        let part = |bytes: &[u8]| match number(bytes, little) {
            part if signed => f64::from(part.cast_signed()),
            part => f64::from(part),
        };
        let fraction = |pair: &[u8; 8]| {
            let (top, bottom) = (part(&pair[..4]), part(&pair[4..]));
            (bottom != 0.0).then(|| top / bottom)
        };
        Ok(data.as_chunks().0.iter().map(fraction).collect())
    }

    fn fraction(&mut self, directory: &[Entry], tag: u32) -> Result<Option<f64>, S::Error> {
        Ok(self.fractions(directory, tag)?.first().copied().flatten())
    }

    fn text(&mut self, directory: &[Entry], tag: u32) -> Result<Option<String>, S::Error> {
        Ok(self.data(directory, tag)?.and_then(|(_, data)| text::decode(&data)))
    }

    fn size(&mut self, directory: &[Entry]) -> Result<Option<(u32, u32)>, S::Error> {
        let width = self.number(directory, 0x0100)?;
        Ok(width.zip(self.number(directory, 0x0101)?))
    }

    /// Degrees, minutes and seconds as one number; south and west are negative.
    fn degrees(
        &mut self,
        directory: &[Entry],
        tag: u32,
        side_tag: u32,
        [positive, negative]: [u8; 2],
        most: f64,
    ) -> Result<Option<f64>, S::Error> {
        let parts = self.fractions(directory, tag)?;
        // A phone without a position writes zeros and leaves the side empty.
        let side = self.data(directory, side_tag)?.and_then(|(_, side)| side.first().map(u8::to_ascii_uppercase));
        let side = side.filter(|side| [positive, negative].contains(side));
        // A part that is not there is zero. One that is unknown is not: without its minutes a
        // place is another place. Only the seconds are small enough to do without.
        let part = |index: usize| parts.get(index).copied().unwrap_or(Some(0.0));
        let (Some(Some(degrees)), Some(minutes), Some(side)) = (parts.first(), part(1), side) else {
            return Ok(None);
        };
        let value = degrees + minutes / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
        // The side says it all: a number below zero would be a second opinion.
        let value = if side == negative { -value } else { value };
        Ok((*degrees >= 0.0 && value.abs() <= most).then_some(value))
    }

    /// The comment of the person or program that wrote the file; its first 8 bytes name the letters.
    fn comment(&mut self, directory: &[Entry]) -> Result<Option<String>, S::Error> {
        let data = self.data(directory, 0x9286)?.map(|(_, data)| data).unwrap_or_default();
        Ok(match data.split_at_checked(8) {
            Some((b"UNICODE\0", words)) => text::decode_utf16(words, self.little),
            Some((_, words)) => text::decode(words),
            None => None,
        })
    }
}

//! HEIC and AVIF: boxes in boxes. The `meta` box lists the items of the file and says where the
//! bytes of each one stand.

use std::ops::Range;

use crate::{
    cursor::Cursor,
    metadata::{Format, Notes},
    source::{MAX_BLOCK, Reader, Source},
    tiff,
};

/// The id of the box that holds Content Credentials.
const C2PA: [u8; 16] = [0xD8, 0xFE, 0xC3, 0xD6, 0x1B, 0x0E, 0x48, 0x3C, 0x92, 0x97, 0x58, 0x28, 0x87, 0x7E, 0xC4, 0x81];

/// Which of the two formats the `ftyp` box at the start of a file names.
pub(crate) fn brand(head: &[u8]) -> Option<Format> {
    let end = (Cursor(head).u32()? as usize).min(head.len());
    // The brand, its version, and the brands it can be read as.
    let (brands, _) = head.get(8..end)?.as_chunks::<4>();
    let named =
        |names: &[&[u8; 4]]| brands.iter().enumerate().any(|(index, brand)| index != 1 && names.contains(&brand));
    if named(&[b"avif", b"avis"]) {
        Some(Format::Avif)
    } else if named(&[b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1"]) {
        Some(Format::Heic)
    } else {
        None
    }
}

pub(crate) fn scan<S: Source>(file: &mut Reader<S>, notes: &mut Notes) -> Result<(), S::Error> {
    let mut position = 0;
    let mut items = None;
    while let Some((kind, body)) = file_box(file, position)? {
        match &kind {
            b"meta" if items.is_none() => {
                let block = file.block(body.start, body.end - body.start)?;
                items = block.and_then(|block| Items::parse(&block));
            }
            b"uuid" => {
                let start = body.start + C2PA.len() as u64;
                if start < body.end && file.bytes(body.start, C2PA.len())? == Some(&C2PA) {
                    notes.c2pa.extend(file.block(start, body.end - start)?.unwrap_or_default());
                }
            }
            _ => {}
        }
        position = body.end;
    }

    let Some(items) = items else {
        return Ok(());
    };
    notes.size = items.size;
    if let Some(exif) = items.exif {
        let block = exif.read(file)?;
        // Four bytes say how far behind them the block starts.
        notes.exif = Cursor(&block).u32().and_then(|skip| block.get(4 + skip as usize..)).map(tiff::from_block);
    }
    if let Some(xmp) = items.xmp {
        notes.xmp.push(xmp.read(file)?);
    }
    Ok(())
}

/// The kind of a box and where its content stands.
type FileBox = ([u8; 4], Range<u64>);

fn file_box<S: Source>(file: &mut Reader<S>, start: u64) -> Result<Option<FileBox>, S::Error> {
    let size = file.size();
    let head = file.bytes(start, (size.saturating_sub(start)).min(16) as usize)?.unwrap_or_default();
    let mut head = Cursor(head);
    let (Some(short), Some(kind)) = (head.u32(), head.take(4)) else {
        return Ok(None);
    };
    let (header, length) = match short {
        // The box reaches to the end of the file.
        0 => (8, size - start),
        1 => (16, head.number(8).unwrap_or(0)),
        _ => (8, u64::from(short)),
    };
    let end = start.checked_add(length).filter(|end| *end <= size && length >= header);
    Ok(end.map(|end| ([kind[0], kind[1], kind[2], kind[3]], start + header..end)))
}

/// The boxes inside another one that is already in memory.
fn inner_boxes(block: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut rest = Cursor(block);
    std::iter::from_fn(move || {
        let length = rest.u32()? as usize;
        let kind = rest.take(4)?;
        let body = match length {
            0 => rest.take(rest.0.len())?,
            _ => rest.take(length.checked_sub(8)?)?,
        };
        Some(([kind[0], kind[1], kind[2], kind[3]], body))
    })
}

/// Where the bytes of an item stand, piece by piece.
#[derive(Default)]
struct Place {
    pieces: Vec<Range<u64>>,
    /// Bytes that stand in the `meta` box itself.
    inside: Vec<u8>,
}

impl Place {
    fn read<S: Source>(self, file: &mut Reader<S>) -> Result<Vec<u8>, S::Error> {
        let mut bytes = self.inside;
        for piece in self.pieces {
            bytes.extend(file.block(piece.start, piece.end - piece.start)?.unwrap_or_default());
        }
        Ok(bytes)
    }
}

#[derive(Default)]
struct Items {
    size: Option<(u32, u32)>,
    exif: Option<Place>,
    xmp: Option<Place>,
}

impl Items {
    fn parse(meta: &[u8]) -> Option<Self> {
        let content = meta.get(4..)?;
        let find = |wanted: &[u8; 4]| inner_boxes(content).find(|(kind, _)| kind == wanted).map(|(_, body)| body);
        let kinds = find(b"iinf").map(item_kinds).unwrap_or_default();
        let inside = find(b"idat").unwrap_or_default();
        let place = |wanted: ItemKind| {
            let (id, _) = kinds.iter().find(|(_, kind)| *kind == wanted)?;
            item_place(find(b"iloc")?, *id, inside)
        };
        Some(Self {
            size: find(b"iprp").and_then(|properties| picture_size(properties, find(b"pitm").and_then(main_item))),
            exif: place(ItemKind::Exif),
            xmp: place(ItemKind::Xmp),
        })
    }
}

#[derive(PartialEq)]
enum ItemKind {
    Exif,
    Xmp,
}

/// `iinf`: the items that hold notes, by their number.
fn item_kinds(body: &[u8]) -> Vec<(u32, ItemKind)> {
    let count = if body.first() == Some(&0) { 2 } else { 4 };
    let entries = body.get(4 + count..).unwrap_or_default();
    let kind = |entry: &[u8]| {
        let mut entry = Cursor(entry);
        let version = entry.u8()?;
        entry.take(3)?;
        let id = entry.number(if version < 3 { 2 } else { 4 })? as u32;
        entry.take(2)?;
        match (version, entry.take(4)?) {
            (2.., b"Exif") => Some((id, ItemKind::Exif)),
            (2.., b"mime") => {
                entry.until_zero()?;
                let content = entry.0.split(|byte| *byte == 0).next()?;
                (content == b"application/rdf+xml").then_some((id, ItemKind::Xmp))
            }
            _ => None,
        }
    };
    inner_boxes(entries).filter(|(name, _)| name == b"infe").filter_map(|(_, entry)| kind(entry)).collect()
}

/// `pitm`: the number of the picture that is shown.
fn main_item(body: &[u8]) -> Option<u32> {
    let mut body = Cursor(body);
    let version = body.u8()?;
    body.take(3)?;
    body.number(if version == 0 { 2 } else { 4 }).map(|id| id as u32)
}

/// `iloc`: where the bytes of one item stand.
fn item_place(body: &[u8], wanted: u32, inside: &[u8]) -> Option<Place> {
    let mut body = Cursor(body);
    let version = body.u8()?;
    body.take(3)?;
    let sizes = body.u16()?;
    let size = |shift: u32| usize::from(sizes >> shift & 0xF).min(8);
    let (offset_size, length_size, base_size) = (size(12), size(8), size(4));
    let index_size = if version == 0 { 0 } else { size(0) };
    let id_size = if version < 2 { 2 } else { 4 };

    for _ in 0..body.number(id_size)? {
        let id = body.number(id_size)? as u32;
        let method = if version == 0 { 0 } else { body.u16()? & 0xF };
        body.u16()?;
        let base = body.number(base_size)?;
        let pieces = body.u16()?;
        if id != wanted {
            body.take(usize::from(pieces) * (index_size + offset_size + length_size))?;
            continue;
        }
        let mut place = Place::default();
        for _ in 0..pieces {
            body.number(index_size)?;
            let start = base.checked_add(body.number(offset_size)?)?;
            let end = start.checked_add(body.number(length_size)?)?;
            match method {
                0 => place.pieces.push(start..end),
                1 => place.inside.extend(inside.get(start as usize..end as usize)?),
                _ => return None,
            }
            // Every piece can name the same bytes again.
            if place.inside.len() as u64 > MAX_BLOCK {
                return None;
            }
        }
        return Some(place);
    }
    None
}

/// `iprp`: the size that belongs to the shown picture, else the largest one there is.
fn picture_size(body: &[u8], main: Option<u32>) -> Option<(u32, u32)> {
    let find = |wanted: &[u8; 4]| inner_boxes(body).find(|(kind, _)| kind == wanted).map(|(_, body)| body);
    let sizes: Vec<Option<(u32, u32)>> = inner_boxes(find(b"ipco")?)
        .map(|(kind, property)| {
            let mut property = Cursor(property);
            property.take(4)?;
            (&kind == b"ispe").then_some((property.u32()?, property.u32()?))
        })
        .collect();
    let of_main = main.zip(find(b"ipma")).and_then(|(main, links)| {
        // Properties are counted from one.
        property_numbers(links, main)?.into_iter().find_map(|index| *sizes.get(index.checked_sub(1)?)?)
    });
    of_main.or_else(|| sizes.into_iter().flatten().max_by_key(|(width, height)| u64::from(*width) * u64::from(*height)))
}

/// `ipma`: which properties belong to an item.
fn property_numbers(body: &[u8], wanted: u32) -> Option<Vec<usize>> {
    let mut body = Cursor(body);
    let version = body.u8()?;
    let wide = body.take(3)?[2] & 1 == 1;
    for _ in 0..body.u32()? {
        let id = body.number(if version == 0 { 2 } else { 4 })? as u32;
        let mut numbers = Vec::new();
        for _ in 0..body.u8()? {
            // The first bit only says whether a reader may ignore the property.
            numbers.push(match wide {
                true => usize::from(body.u16()? & 0x7FFF),
                false => usize::from(body.u8()? & 0x7F),
            });
        }
        if id == wanted {
            return Some(numbers);
        }
    }
    None
}

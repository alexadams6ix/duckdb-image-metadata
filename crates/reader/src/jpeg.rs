//! JPEG: notes stand in segments of at most 64 KB before the picture itself.

use crate::{
    cursor::Cursor,
    metadata::Notes,
    source::{Reader, Source},
};

const MORE_XMP: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";

/// Length and kind of a box; repeated in every segment the box is spread over.
const BOX_HEADER: usize = 8;

/// The kind of box that holds Content Credentials. It stands in the first box inside, behind the two headers.
const C2PA: &[u8; 16] = b"c2pa\x00\x11\x00\x10\x80\x00\x00\xAA\x00\x38\x9B\x71";

pub(crate) fn scan<S: Source>(file: &mut Reader<S>, notes: &mut Notes) -> Result<(), S::Error> {
    let mut more_xmp = Vec::new();
    let mut boxes = Vec::new();
    let mut position = 2;

    while let Some([0xFF, marker]) = file.bytes(position, 2)? {
        let marker = *marker;
        match marker {
            // Fill bytes, then markers that stand alone.
            0xFF => {
                position += 1;
                continue;
            }
            0x01 | 0xD0..=0xD8 => {
                position += 2;
                continue;
            }
            // The picture itself, or the end.
            0xD9 | 0xDA => break,
            _ => {}
        }
        let Some(length) = file.bytes(position + 2, 2)?.and_then(|bytes| Cursor(bytes).u16()) else {
            break;
        };
        // The length counts its own two bytes.
        let Some(length) = u64::from(length).checked_sub(2) else {
            break;
        };
        let start = position + 4;
        match marker {
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                notes.size = notes.size.or(file.bytes(start, 5)?.and_then(|frame| {
                    let mut frame = Cursor(&frame[1..]);
                    let height = u32::from(frame.u16()?);
                    Some((u32::from(frame.u16()?), height))
                }));
            }
            0xE1 => {
                let block = file.block(start, length)?.unwrap_or_default();
                match block.strip_prefix(MORE_XMP) {
                    Some(piece) => more_xmp.extend(xmp_piece(piece)),
                    None => notes.add_app1(&block),
                }
            }
            0xEB => {
                let block = file.block(start, length)?.unwrap_or_default();
                boxes.extend(box_piece(&block));
            }
            _ => {}
        }
        position = start + length;
    }

    if !more_xmp.is_empty() {
        more_xmp.sort_by_key(|(offset, _)| *offset);
        notes.xmp.push(more_xmp.into_iter().flat_map(|(_, piece)| piece).collect());
    }
    boxes.sort_by_key(|(order, _)| *order);
    // Other notes come in such boxes too, the brightness map of an HDR photo for one.
    let is_c2pa = |piece: &[u8]| piece.get(2 * BOX_HEADER..).is_some_and(|rest| rest.starts_with(C2PA));
    let numbers: Vec<u16> = boxes.iter().filter(|(_, piece)| is_c2pa(piece)).map(|((number, _), _)| *number).collect();
    boxes.retain(|((number, _), _)| numbers.contains(number));
    notes.c2pa.extend(boxes.into_iter().flat_map(|(_, piece)| piece));
    Ok(())
}

/// XMP that does not fit into one segment: an id, the full length, the place of the piece.
fn xmp_piece(piece: &[u8]) -> Option<(u32, Vec<u8>)> {
    let mut piece = Cursor(piece);
    piece.take(32 + 4)?;
    let offset = piece.u32()?;
    Some((offset, piece.0.to_vec()))
}

/// Content Credentials: "JP", the number of the box, the number of the piece, the piece.
fn box_piece(piece: &[u8]) -> Option<((u16, u32), Vec<u8>)> {
    let mut piece = Cursor(piece.strip_prefix(b"JP")?);
    let order = (piece.u16()?, piece.u32()?);
    if order.1 > 1 {
        piece.take(BOX_HEADER)?;
    }
    Some((order, piece.0.to_vec()))
}

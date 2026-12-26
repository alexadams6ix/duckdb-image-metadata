//! WebP: a RIFF file, chunks with little-endian lengths; the notes usually stand at the end.

use crate::{
    metadata::Notes,
    source::{Reader, Source},
    tiff,
};

pub(crate) fn scan<S: Source>(file: &mut Reader<S>, notes: &mut Notes) -> Result<(), S::Error> {
    let mut position = 12;
    while let Some(&[a, b, c, d, l0, l1, l2, l3]) = file.bytes(position, 8)? {
        let length = u64::from(u32::from_le_bytes([l0, l1, l2, l3]));
        let start = position + 8;
        match &[a, b, c, d] {
            b"VP8X" => {
                if let Some(&[_, _, _, _, w0, w1, w2, h0, h1, h2]) = file.bytes(start, 10)? {
                    let side = |bytes: [u8; 4]| u32::from_le_bytes(bytes) + 1;
                    notes.size = Some((side([w0, w1, w2, 0]), side([h0, h1, h2, 0])));
                }
            }
            b"VP8 " => {
                if let Some(&[_, _, _, 0x9D, 0x01, 0x2A, w0, w1, h0, h1]) = file.bytes(start, 10)? {
                    let side = |bytes: [u8; 2]| u32::from(u16::from_le_bytes(bytes) & 0x3FFF);
                    notes.size.get_or_insert((side([w0, w1]), side([h0, h1])));
                }
            }
            b"VP8L" => {
                if let Some(&[0x2F, s0, s1, s2, s3]) = file.bytes(start, 5)? {
                    let sides = u32::from_le_bytes([s0, s1, s2, s3]);
                    notes.size.get_or_insert(((sides & 0x3FFF) + 1, (sides >> 14 & 0x3FFF) + 1));
                }
            }
            b"EXIF" => {
                if let Some(block) = file.block(start, length)? {
                    notes.exif.get_or_insert_with(|| tiff::from_block(&block));
                }
            }
            b"XMP " => notes.xmp.extend(file.block(start, length)?),
            b"C2PA" => notes.c2pa.extend(file.block(start, length)?.unwrap_or_default()),
            _ => {}
        }
        // Chunks start at even places.
        position = start + length + length % 2;
    }
    Ok(())
}

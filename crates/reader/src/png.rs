//! PNG: a row of chunks, each with a length, a kind and a checksum.

use crate::{
    cursor::Cursor,
    metadata::Notes,
    source::{Reader, Source},
    text, tiff,
};

/// The names of the text chunks that are read.
const NAMES: [&str; 12] = [
    "XML:com.adobe.xmp",
    "Raw profile type xmp",
    "Raw profile type exif",
    "Raw profile type APP1",
    "parameters",
    "prompt",
    "AIGC",
    "Software",
    "Title",
    "Description",
    "Author",
    "Copyright",
];

pub(crate) fn scan<S: Source>(file: &mut Reader<S>, notes: &mut Notes) -> Result<(), S::Error> {
    let mut position = 8;
    while let Some(header) = file.bytes(position, 8)?.and_then(|header| header.first_chunk::<8>().copied()) {
        let [l0, l1, l2, l3, kind @ ..] = header;
        let length = u64::from(u32::from_be_bytes([l0, l1, l2, l3]));
        if &kind == b"IDAT" {
            position = last_alike(file, position, &header, length + 12)?;
        }
        let start = position + 8;
        match &kind {
            b"IHDR" => {
                notes.size = file.bytes(start, 8)?.and_then(|size| {
                    let mut size = Cursor(size);
                    Some((size.u32()?, size.u32()?))
                });
            }
            b"eXIf" => {
                if let Some(block) = file.block(start, length)? {
                    notes.exif.get_or_insert_with(|| tiff::from_block(&block));
                }
            }
            b"caBX" => notes.c2pa.extend(file.block(start, length)?.unwrap_or_default()),
            b"tEXt" | b"zTXt" | b"iTXt" => {
                let block = file.block(start, length)?.unwrap_or_default();
                if let Some((key, words)) = words(file, &kind, &block) {
                    match key.as_str() {
                        "XML:com.adobe.xmp" => notes.xmp.push(words),
                        "Raw profile type xmp" => notes.xmp.extend(raw_profile(&words)),
                        "Raw profile type exif" | "Raw profile type APP1" => {
                            notes.add_app1(&raw_profile(&words).unwrap_or_default());
                        }
                        _ => notes.words.extend(text::decode(&words).map(|words| (key, words))),
                    }
                }
            }
            b"IEND" => break,
            _ => {}
        }
        position = start + length + 4;
    }
    Ok(())
}

/// The pixels stand in one run of chunks, nearly all of the same length. Where the same header
/// stands some chunks further on, everything in between is pixels too, so doubling the steps finds
/// the last chunk of that length without a look at each one.
fn last_alike<S: Source>(file: &mut Reader<S>, first: u64, header: &[u8; 8], length: u64) -> Result<u64, S::Error> {
    let (mut last, mut step) = (first, length);
    while file.has(last.saturating_add(step), header)? {
        last += step;
        step *= 2;
    }
    while step > length {
        step /= 2;
        if file.has(last.saturating_add(step), header)? {
            last += step;
        }
    }
    Ok(last)
}

/// ImageMagick writes a block as text: its name, its length and its bytes as hexadecimal digits.
fn raw_profile(words: &[u8]) -> Option<Vec<u8>> {
    let digits = words.trim_ascii_start().splitn(3, |byte| *byte == b'\n').nth(2)?;
    let digits = digits.iter().filter(|byte| !byte.is_ascii_whitespace());
    let digits: Option<Vec<u8>> = digits.map(|byte| char::from(*byte).to_digit(16).map(|digit| digit as u8)).collect();
    Some(digits?.as_chunks().0.iter().map(|[high, low]| high << 4 | low).collect())
}

/// The key and the words of a text chunk, unpacked; `None` when nobody asks for that key.
fn words<S: Source>(file: &mut Reader<S>, kind: &[u8; 4], block: &[u8]) -> Option<(String, Vec<u8>)> {
    let mut block = Cursor(block);
    let key = text::decode(block.until_zero()?).filter(|key| NAMES.contains(&key.as_str()))?;
    let packed = match kind {
        b"zTXt" => {
            block.u8()?;
            true
        }
        b"iTXt" => {
            let packed = block.u8()? == 1;
            block.u8()?;
            // The language, and the key in that language.
            block.until_zero()?;
            block.until_zero()?;
            packed
        }
        _ => false,
    };
    let words = match packed {
        true => file.unpack(block.0)?,
        false => block.0.to_vec(),
    };
    Some((key, words))
}

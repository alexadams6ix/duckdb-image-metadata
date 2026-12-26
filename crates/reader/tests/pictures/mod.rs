//! Builds small picture files that hold notes but no pixels, which is all the reader looks at.
//! The tests and the example that writes `test/images` use it, neither of them all of it.

#![allow(dead_code)]

const IPTC: &str = "http://cv.iptc.org/newscodes/digitalsourcetype/";

/// The value of a TIFF entry, written big-endian.
pub enum Value {
    Short(u16),
    Text(&'static str),
    Bytes(Vec<u8>),
    Fractions(Vec<(u32, u32)>),
    /// A directory that follows this one.
    Directory(Vec<(u16, Value)>),
}

use Value::{Bytes, Directory, Fractions, Short, Text};

/// A TIFF file, which is also what an EXIF block is.
pub fn tiff(entries: Vec<(u16, Value)>) -> Vec<u8> {
    let mut file = b"MM\0\x2A\0\0\0\x08".to_vec();
    directory(&mut file, entries);
    file
}

fn directory(file: &mut Vec<u8>, entries: Vec<(u16, Value)>) {
    let table = file.len() + 2;
    file.extend((entries.len() as u16).to_be_bytes());
    file.resize(table + entries.len() * 12 + 4, 0);
    for (index, (tag, value)) in entries.into_iter().enumerate() {
        let end = file.len() as u32;
        let (kind, count, data): (u16, usize, Vec<u8>) = match value {
            Short(number) => (3, 1, number.to_be_bytes().to_vec()),
            Text(text) => (2, text.len() + 1, [text.as_bytes(), b"\0"].concat()),
            Bytes(bytes) => (7, bytes.len(), bytes),
            Fractions(parts) => {
                let bytes = parts.iter().flat_map(|(top, bottom)| [top.to_be_bytes(), bottom.to_be_bytes()]);
                (5, parts.len(), bytes.flatten().collect())
            }
            Directory(entries) => {
                directory(file, entries);
                (4, 1, end.to_be_bytes().to_vec())
            }
        };
        let mut entry = [tag.to_be_bytes(), kind.to_be_bytes()].concat();
        entry.extend((count as u32).to_be_bytes());
        if data.len() <= 4 {
            entry.extend(&data);
            entry.resize(12, 0);
        } else {
            entry.extend((file.len() as u32).to_be_bytes());
            file.extend(data);
        }
        file[table + index * 12..][..12].copy_from_slice(&entry);
    }
}

/// What a camera writes, for a photo taken below the CN Tower in Toronto.
pub fn camera() -> Vec<(u16, Value)> {
    vec![
        (0x010E, Text("OLYMPUS DIGITAL CAMERA")),
        (0x010F, Text("Example")),
        (0x0110, Text("Camera One")),
        (0x0112, Short(6)),
        (0x0131, Text("Firmware 1.2")),
        (0x013B, Text("Someone")),
        (0x8298, Text("(c) Someone")),
        (
            0x8769,
            Directory(vec![
                (0x829A, Fractions(vec![(1, 250)])),
                (0x829D, Fractions(vec![(28, 10)])),
                (0x8827, Short(200)),
                (0x9003, Text("2026:12:25 18:50:25")),
                (0x920A, Fractions(vec![(35, 1)])),
                (0xA434, Text("35mm F2.8")),
            ]),
        ),
        (
            0x8825,
            Directory(vec![
                (1, Text("N")),
                (2, Fractions(vec![(43, 1), (38, 1), (3336, 100)])),
                (3, Text("W")),
                (4, Fractions(vec![(79, 1), (23, 1), (1356, 100)])),
                (5, Bytes(vec![0])),
                (6, Fractions(vec![(765, 10)])),
            ]),
        ),
    ]
}

/// An XMP packet with these properties inside its description.
pub fn xmp(properties: &str) -> Vec<u8> {
    format!(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\" \
         xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" \
         xmlns:TC260=\"http://www.tc260.org.cn/ns/AIGC/1.0/\">{properties}</rdf:Description>\
         </rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    )
    .into_bytes()
}

/// What a person writes in an editor.
pub fn words() -> Vec<u8> {
    let list = |kind: &str, items: &[&str]| {
        let items: String = items.iter().map(|item| format!("<rdf:li>{item}</rdf:li>")).collect();
        format!("<rdf:{kind}>{items}</rdf:{kind}>")
    };
    xmp(&format!(
        "<dc:title>{}</dc:title><dc:description>{}</dc:description><dc:creator>{}</dc:creator>\
         <dc:rights>{}</dc:rights><dc:subject>{}</dc:subject>",
        list("Alt", &["Tower at night"]),
        list("Alt", &["The tower &amp; the lake"]),
        list("Seq", &["Ada", "Grace"]),
        list("Alt", &["(c) Ada and Grace"]),
        list("Bag", &["toronto", "tower", "night", "tower"]),
    ))
}

/// The mark of the IPTC standard, with the name of the AI system.
pub fn iptc_mark(source_type: &str) -> Vec<u8> {
    xmp(&format!(
        "<Iptc4xmpExt:DigitalSourceType>{IPTC}{source_type}</Iptc4xmpExt:DigitalSourceType>\
         <Iptc4xmpExt:AISystemUsed>Example Model 1</Iptc4xmpExt:AISystemUsed>"
    ))
}

/// The part of Content Credentials that names a source type, inside the boxes it comes in.
pub fn credentials(source_types: &[&str]) -> Vec<u8> {
    let mut steps = Vec::new();
    for source_type in source_types {
        let link = format!("{IPTC}{source_type}");
        steps.extend(b"\xA2\x66action\x6Cc2pa.created\x71digitalSourceType\x78");
        steps.push(link.len() as u8);
        steps.extend(link.bytes());
    }
    boxed(
        b"jumb",
        &[boxed(b"jumd", b"c2pa\0\x11\0\x10\x80\0\0\xAA\0\x38\x9B\x71\x03c2pa\0"), boxed(b"cbor", &steps)].concat(),
    )
}

/// A JPEG file with these segments.
pub fn jpeg(width: u16, height: u16, segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut file = vec![0xFF, 0xD8];
    let size = [&[8][..], &height.to_be_bytes(), &width.to_be_bytes(), &[1, 1, 0x11, 0]].concat();
    for (marker, data) in segments.iter().chain([&(0xC0, size)]) {
        file.extend([0xFF, *marker]);
        file.extend((data.len() as u16 + 2).to_be_bytes());
        file.extend(data);
    }
    file.extend([0xFF, 0xDA, 0, 2, 0xFF, 0xD9]);
    file
}

pub fn exif_segment(block: &[u8]) -> (u8, Vec<u8>) {
    (0xE1, [b"Exif\0\0", block].concat())
}

pub fn xmp_segment(packet: &[u8]) -> (u8, Vec<u8>) {
    (0xE1, [b"http://ns.adobe.com/xap/1.0/\0", packet].concat())
}

/// Content Credentials cut into segments of at most `most` bytes.
pub fn credential_segments(block: &[u8], most: usize) -> Vec<(u8, Vec<u8>)> {
    let (header, body) = block.split_at(8);
    let pieces = body.chunks(most).enumerate();
    pieces
        .map(|(index, piece)| (0xEB, [b"JP\0\x01", &(index as u32 + 1).to_be_bytes()[..], header, piece].concat()))
        .collect()
}

/// XMP in pieces, as JPEG files hold it when it is too long for one segment.
pub fn long_xmp_segments(packet: &[u8], most: usize) -> Vec<(u8, Vec<u8>)> {
    let pieces = packet.chunks(most).enumerate().map(|(index, piece)| {
        let place = [packet.len() as u32, (index * most) as u32].map(u32::to_be_bytes).concat();
        (0xE1, [b"http://ns.adobe.com/xmp/extension/\0", &[b'A'; 32][..], &place, piece].concat())
    });
    pieces.collect()
}

/// A PNG file with these chunks.
pub fn png(width: u32, height: u32, chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1A\n".to_vec();
    let size = [&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", size)].iter().chain(chunks).chain(&[(b"IDAT", vec![0; 9000]), (b"IEND", vec![])]) {
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(*kind);
        file.extend(data);
        file.extend(checksum(&[&kind[..], data].concat()).to_be_bytes());
    }
    file
}

fn checksum(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| if sum & 1 == 1 { sum >> 1 ^ 0xEDB8_8320 } else { sum >> 1 })
    })
}

pub fn png_text(key: &str, words: &str) -> (&'static [u8; 4], Vec<u8>) {
    (b"tEXt", [key.as_bytes(), b"\0", words.as_bytes()].concat())
}

pub fn png_xmp(packet: &[u8]) -> (&'static [u8; 4], Vec<u8>) {
    (b"iTXt", [b"XML:com.adobe.xmp\0\0\0\0\0", packet].concat())
}

/// The way ImageMagick writes a block: packed, as hexadecimal digits in lines.
pub fn png_raw_profile(name: &str, block: &[u8]) -> (&'static [u8; 4], Vec<u8>) {
    let digits: Vec<String> = block.iter().map(|byte| format!("{byte:02x}")).collect();
    let lines: Vec<String> = digits.chunks(36).map(|line| line.concat()).collect();
    let words = format!("\n{name}\n{:8}\n{}\n", block.len(), lines.join("\n"));
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(words.as_bytes(), 6);
    (b"zTXt", [b"Raw profile type ", name.as_bytes(), b"\0\0", &packed].concat())
}

/// A WebP file with these chunks behind its extended header.
pub fn webp(width: u32, height: u32, chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let side = |side: u32| (side - 1).to_le_bytes()[..3].to_vec();
    let header = [vec![0x0C, 0, 0, 0], side(width), side(height)].concat();
    let mut body = b"WEBP".to_vec();
    for (kind, data) in [(b"VP8X", header), (b"VP8L", vec![0x2F, 0, 0, 0, 0])].iter().chain(chunks) {
        body.extend(*kind);
        body.extend((data.len() as u32).to_le_bytes());
        body.extend(data);
        body.resize(body.len() + data.len() % 2, 0);
    }
    [b"RIFF", &(body.len() as u32).to_le_bytes()[..], &body].concat()
}

pub fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
}

/// A HEIC or AVIF file: a picture made of tiles, each with a size of its own, and its notes.
pub fn heif(brand: &[u8; 4], width: u32, height: u32, exif: Option<&[u8]>, xmp: Option<&[u8]>, more: &[u8]) -> Vec<u8> {
    let size = |width: u32, height: u32| boxed(b"ispe", &[0, width, height].map(u32::to_be_bytes).concat());
    let item = |id: u8, rest: &[u8]| boxed(b"infe", &[&[2, 0, 0, 0, 0, id, 0, 0][..], rest].concat());
    let notes = [exif.map(|exif| [b"\0\0\0\x06Exif\0\0", exif].concat()), xmp.map(<[u8]>::to_vec)];

    let start = boxed(b"ftyp", &[brand, &b"\0\0\0\0mif1"[..], brand].concat());
    let meta = |places: &[u8]| {
        let kinds =
            [item(1, b"hvc1\0"), item(2, b"grid\0"), item(3, b"Exif\0"), item(4, b"mime\0application/rdf+xml\0")];
        // The tile is item 1 with the first size, the whole picture is item 2 with the second one.
        let links = b"\0\0\0\0\0\0\0\x02\0\x01\x01\x81\0\x02\x01\x82";
        let sizes = boxed(b"ipco", &[size(512, 512), size(width, height)].concat());
        boxed(
            b"meta",
            &[
                &[0; 4][..],
                &boxed(b"pitm", b"\0\0\0\0\0\x02"),
                &boxed(b"iinf", &[&b"\0\0\0\0\0\x04"[..], &kinds.concat()].concat()),
                &boxed(b"iloc", places),
                &boxed(b"iprp", &[sizes, boxed(b"ipma", links)].concat()),
            ]
            .concat(),
        )
    };
    let places = |first: usize| {
        let mut position = first;
        let mut table = b"\0\0\0\0\x44\0\0\x02".to_vec();
        for (id, note) in [3u8, 4].iter().zip(&notes) {
            let length = note.as_ref().map_or(0, Vec::len);
            table.extend([0, *id, 0, 0, 0, 1]);
            table.extend((position as u32).to_be_bytes());
            table.extend((length as u32).to_be_bytes());
            position += length;
        }
        table
    };
    let first = start.len() + meta(&places(0)).len() + more.len() + 8;
    [
        start,
        meta(&places(first)),
        more.to_vec(),
        boxed(b"mdat", &notes.into_iter().flatten().collect::<Vec<_>>().concat()),
    ]
    .concat()
}

/// The box that holds Content Credentials in a HEIC or AVIF file.
pub fn credential_box(block: &[u8]) -> Vec<u8> {
    let id = [0xD8, 0xFE, 0xC3, 0xD6, 0x1B, 0x0E, 0x48, 0x3C, 0x92, 0x97, 0x58, 0x28, 0x87, 0x7E, 0xC4, 0x81];
    boxed(b"uuid", &[&id[..], b"\0\0\0\0manifest\0\0\0\0\0\0\0\0\0", block].concat())
}

pub fn gif(width: u16, height: u16) -> Vec<u8> {
    [b"GIF89a", &width.to_le_bytes()[..], &height.to_le_bytes(), &[0, 0, 0, 0x3B]].concat()
}

/// The settings line of a Stable Diffusion program.
pub const SETTINGS: &str = "a red fox in the snow\nNegative prompt: blurry\nSteps: 28, Sampler: DPM++ 2M, CFG scale: 6, \
     Seed: 42, Size: 1024x1024, Model hash: 0123456789, Model: example_xl, Version: v1.10.1";

/// The steps of a ComfyUI run that started from a photo.
pub const STEPS: &str = r#"{"1": {"inputs": {"image": "photo.png"}, "class_type": "LoadImage"}, "3": {"inputs": {"seed": 42, "steps": 20}, "class_type": "KSampler"}}"#;

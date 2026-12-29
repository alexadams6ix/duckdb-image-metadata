//! Reads whole pictures, whole and damaged.

mod pictures;

use image_metadata_reader::{AiEvidence, AiOrigin, Format, Metadata, Source, read};
use pictures::*;

fn metadata(file: &[u8]) -> Metadata {
    let Ok(picture) = read(file);
    picture.expect("a picture")
}

fn ai(file: &[u8]) -> Option<(AiOrigin, AiEvidence)> {
    metadata(file).ai.map(|ai| (ai.origin, ai.evidence))
}

/// One file of every kind, with every note that kind can hold.
fn all() -> Vec<(Format, Vec<u8>)> {
    let (exif, xmp) = (tiff(camera()), words());
    let credentials = credentials(&["trainedAlgorithmicMedia"]);
    let mut segments = vec![exif_segment(&exif), xmp_segment(&xmp)];
    segments.extend(credential_segments(&credentials, 60));
    let mut in_directory = camera();
    in_directory.splice(0..0, [(0x0100, Value::Short(4032)), (0x0101, Value::Short(3024))]);
    in_directory.push((0x02BC, Value::Bytes(xmp.clone())));
    in_directory.push((0xCD41, Value::Bytes(credentials.clone())));
    vec![
        (Format::Jpeg, jpeg(4032, 3024, &segments)),
        (Format::Png, png(4032, 3024, &[(b"eXIf", exif.clone()), png_xmp(&xmp), (b"caBX", credentials.clone())])),
        (
            Format::Webp,
            webp(4032, 3024, &[(b"EXIF", exif.clone()), (b"XMP ", xmp.clone()), (b"C2PA", credentials.clone())]),
        ),
        (Format::Heic, heif(b"heic", 4032, 3024, Some(&exif), Some(&xmp), &credential_box(&credentials))),
        (Format::Avif, heif(b"avif", 4032, 3024, Some(&exif), Some(&xmp), &credential_box(&credentials))),
        (Format::Tiff, tiff(in_directory)),
    ]
}

#[test]
fn reads_the_same_notes_from_every_format() {
    for (format, file) in all() {
        let picture = metadata(&file);
        assert_eq!(picture.format, format);
        assert_eq!((picture.width, picture.height), (Some(4032), Some(3024)), "{format:?}");
        assert_eq!(picture.orientation, Some(6), "{format:?}");
        assert_eq!(picture.taken_at, Some(1_798_224_625_000_000), "{format:?}");
        assert_eq!(picture.camera_make.as_deref(), Some("Example"), "{format:?}");
        assert_eq!(picture.camera_model.as_deref(), Some("Camera One"), "{format:?}");
        assert_eq!(picture.lens_model.as_deref(), Some("35mm F2.8"), "{format:?}");
        assert_eq!(picture.focal_length, Some(35.0), "{format:?}");
        assert_eq!(picture.f_number, Some(2.8), "{format:?}");
        assert_eq!(picture.exposure_time, Some(0.004), "{format:?}");
        assert_eq!(picture.iso, Some(200), "{format:?}");
        assert!((picture.latitude.unwrap() - 43.6426).abs() < 1e-9, "{format:?}");
        assert!((picture.longitude.unwrap() + 79.3871).abs() < 1e-9, "{format:?}");
        assert_eq!(picture.altitude, Some(76.5), "{format:?}");
        assert_eq!(picture.software.as_deref(), Some("Firmware 1.2"), "{format:?}");
        // The words of a person win over what the camera filled in.
        assert_eq!(picture.title.as_deref(), Some("Tower at night"), "{format:?}");
        assert_eq!(picture.description.as_deref(), Some("The tower & the lake"), "{format:?}");
        assert_eq!(picture.creator.as_deref(), Some("Ada, Grace"), "{format:?}");
        assert_eq!(picture.copyright.as_deref(), Some("(c) Ada and Grace"), "{format:?}");
        assert_eq!(picture.keywords, ["toronto", "tower", "night"], "{format:?}");
        let ai = picture.ai.expect("a mark");
        assert_eq!((ai.origin, ai.evidence), (AiOrigin::Generated, AiEvidence::C2pa), "{format:?}");
        assert_eq!(picture.ai_system, None, "{format:?}");
        assert!(picture.has_c2pa, "{format:?}");
    }
}

#[test]
fn reads_a_plain_picture() {
    let picture = metadata(&jpeg(640, 480, &[]));
    assert_eq!((picture.width, picture.height), (Some(640), Some(480)));
    assert_eq!((picture.camera_make, picture.description, picture.ai, picture.has_c2pa), (None, None, None, false));
    assert_eq!(metadata(&gif(320, 240)).height, Some(240));
}

#[test]
fn reads_what_is_left_of_a_cut_off_file() {
    let file = jpeg(4032, 3024, &[exif_segment(&tiff(camera())), xmp_segment(&words())]);
    let picture = metadata(&file[..300]);
    assert_eq!(picture.camera_model.as_deref(), Some("Camera One"));
    assert_eq!((picture.width, picture.title), (None, None));

    // Never half a value: each place is the right one or missing.
    for end in 4..file.len() {
        let place = metadata(&file[..end]).latitude;
        assert!(place.is_none_or(|latitude| (latitude - 43.6426).abs() < 1e-9), "cut off at {end}: {place:?}");
    }
}

#[test]
fn reads_a_place_only_when_it_is_known() {
    let latitude = |parts: Vec<(u32, u32)>, side: &'static str| {
        let place = vec![
            (1, Value::Text(side)),
            (2, Value::Fractions(parts)),
            (3, Value::Text("E")),
            (4, Value::Fractions(vec![(0, 1), (30, 1), (0, 1)])),
        ];
        let picture = metadata(&tiff(vec![(0x8825, Value::Directory(place))]));
        assert_eq!(picture.latitude.is_some(), picture.longitude.is_some());
        picture.latitude
    };
    assert_eq!(latitude(vec![(51, 1), (30, 1), (0, 1)], "N"), Some(51.5));
    assert_eq!(latitude(vec![(51, 1), (30, 1), (0, 1)], "S"), Some(-51.5));
    assert_eq!(latitude(vec![(51, 1), (30, 1), (0, 0)], "N"), Some(51.5));
    assert_eq!(latitude(vec![(515, 10)], "N"), Some(51.5));
    assert_eq!(latitude(vec![(51, 1), (0, 0), (0, 0)], "N"), None);
    assert_eq!(latitude(vec![(0, 0), (0, 0), (0, 0)], "N"), None);
    assert_eq!(latitude(vec![(91, 1), (0, 1), (0, 1)], "N"), None);
    assert_eq!(latitude(vec![], "N"), None);
    // Zeros and no side are what a phone without a position writes.
    assert_eq!(latitude(vec![(0, 1), (0, 1), (0, 1)], ""), None);
    assert_eq!(latitude(vec![(0, 1), (0, 1), (0, 1)], "N"), Some(0.0));
}

#[test]
fn takes_the_second_time_when_the_first_is_empty() {
    let times = vec![(0x9003, Value::Text("0000:00:00 00:00:00")), (0x9004, Value::Text("2026:12:25 18:50:25"))];
    let file = tiff(vec![(0x8769, Value::Directory(times))]);
    assert_eq!(metadata(&file).taken_at, Some(1_798_224_625_000_000));
}

#[test]
fn leaves_other_files_alone() {
    for file in [
        &b""[..],
        b"\xFF",
        b"words",
        b"RIFF\0\0\0\0WAVE",
        b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom",
        b"II\x2B\0",
        b"GIF90a",
    ] {
        assert_eq!(read(file), Ok(None), "{file:?}");
    }
}

#[test]
fn reads_the_marks_of_ai() {
    let generated = iptc_mark("trainedAlgorithmicMedia");
    let edited = iptc_mark("compositeWithTrainedAlgorithmicMedia");
    let png = |chunk| png(8, 8, &[chunk]);
    let attribute = "<rdf:Description xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/>";
    assert_eq!(ai(&png(png_xmp(&generated))), Some((AiOrigin::Generated, AiEvidence::Iptc)));
    assert_eq!(ai(&png(png_xmp(&edited))), Some((AiOrigin::Edited, AiEvidence::Iptc)));
    assert_eq!(ai(&png(png_xmp(&iptc_mark("digitalCapture")))), None);
    assert_eq!(ai(&png(png_xmp(attribute.as_bytes()))), None);
    assert_eq!(ai(&png(png_text("parameters", SETTINGS))), Some((AiOrigin::Generated, AiEvidence::Parameters)));
    assert_eq!(ai(&png(png_text("prompt", STEPS))), Some((AiOrigin::Edited, AiEvidence::Parameters)));
    assert_eq!(ai(&png(png_text("prompt", "a red fox"))), None);
    assert_eq!(ai(&png(png_text("AIGC", r#"{"Label":"1"}"#))), Some((AiOrigin::Generated, AiEvidence::Aigc)));
    let listed = xmp("<Iptc4xmpExt:DigitalSourceType><rdf:Bag><rdf:li rdf:resource=\"http://cv.iptc.org/newscodes/\
                      digitalsourcetype/trainedAlgorithmicMedia\"/></rdf:Bag></Iptc4xmpExt:DigitalSourceType>");
    assert_eq!(ai(&png(png_xmp(&listed))), Some((AiOrigin::Generated, AiEvidence::Iptc)));
    let label = "<TC260:AIGC>{\"Label\":\"1\",\"ContentProducer\":\"x\"}</TC260:AIGC>";
    assert_eq!(ai(&jpeg(8, 8, &[xmp_segment(&xmp(label))])), Some((AiOrigin::Generated, AiEvidence::Aigc)));

    assert_eq!(metadata(&png(png_xmp(&generated))).ai_system.as_deref(), Some("Example Model 1"));
    // The name of a system is a note of its own, not a mark.
    assert_eq!(metadata(&png(png_xmp(&iptc_mark("softwareImage")))).ai_system.as_deref(), Some("Example Model 1"));
    assert_eq!(metadata(&png(png_text("parameters", SETTINGS))).ai_system.as_deref(), Some("example_xl"));
}

#[test]
fn reads_the_settings_in_the_comment_of_a_jpeg() {
    let words: Vec<u8> = SETTINGS.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let comment = Value::Bytes([b"UNICODE\0", &words[..]].concat());
    let block = tiff(vec![(0x8769, Value::Directory(vec![(0x9286, comment)]))]);
    assert_eq!(ai(&jpeg(8, 8, &[exif_segment(&block)])), Some((AiOrigin::Generated, AiEvidence::Parameters)));
}

#[test]
fn does_not_take_the_mark_of_another_picture() {
    let made_from = "<xmpMM:Ingredients><rdf:Bag><rdf:li rdf:parseType=\"Resource\"><Iptc4xmpExt:DigitalSourceType>\
                     trainedAlgorithmicMedia</Iptc4xmpExt:DigitalSourceType></rdf:li></rdf:Bag></xmpMM:Ingredients>";
    assert_eq!(ai(&png(8, 8, &[png_xmp(&xmp(made_from))])), None);
}

#[test]
fn joins_what_jpeg_cuts_into_pieces() {
    let mut segments = vec![xmp_segment(&xmp("<xmp:CreatorTool>Editor</xmp:CreatorTool>"))];
    let mut pieces = long_xmp_segments(&words(), 100);
    pieces.reverse();
    segments.extend(pieces);
    let mut pieces = credential_segments(&credentials(&["digitalCapture", "trainedAlgorithmicMedia"]), 30);
    pieces.reverse();
    segments.extend(pieces);
    let file = jpeg(8, 8, &segments);
    assert_eq!(metadata(&file).software.as_deref(), Some("Editor"));
    assert_eq!(metadata(&file).title.as_deref(), Some("Tower at night"));
    assert_eq!(ai(&file), Some((AiOrigin::Edited, AiEvidence::C2pa)));
}

#[test]
fn reads_the_blocks_imagemagick_writes_as_text() {
    let file = png(
        8,
        8,
        &[png_raw_profile("xmp", &words()), png_raw_profile("exif", &[b"Exif\0\0", &tiff(camera())[..]].concat())],
    );
    assert_eq!(metadata(&file).title.as_deref(), Some("Tower at night"));
    assert_eq!(metadata(&file).camera_model.as_deref(), Some("Camera One"));
}

#[test]
fn reads_xmp_in_utf16() {
    let words = String::from_utf8(words()).unwrap();
    for packet in [
        words.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>(),
        words.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    ] {
        assert_eq!(metadata(&jpeg(8, 8, &[xmp_segment(&packet)])).title.as_deref(), Some("Tower at night"));
    }
}

#[test]
fn knows_content_credentials_from_other_boxes() {
    let other = [&b"\0\0\0\x28jumb\0\0\0\x20jumd"[..], b"json\0\x11\0\x10\x80\0\0\xAA\0\x38\x9B\x71\x03map\0"].concat();
    let mut segments = credential_segments(&other, 60);
    assert!(!metadata(&jpeg(8, 8, &segments)).has_c2pa);
    // Both in one file, each with a number of its own.
    let mut mark = credential_segments(&credentials(&["trainedAlgorithmicMedia"]), 60);
    mark.iter_mut().for_each(|(_, piece)| piece[3] = 2);
    segments.extend(mark);
    let picture = metadata(&jpeg(8, 8, &segments));
    assert!(picture.has_c2pa);
    assert_eq!(picture.ai.map(|ai| ai.evidence), Some(AiEvidence::C2pa));
}

#[test]
fn never_reads_past_the_end_of_a_box() {
    // The id of Content Credentials begins in a box of 16 bytes and goes on behind it.
    let mut file = heif(b"heic", 8, 8, None, None, &[]);
    file.extend(b"\0\0\0\x10uuid\xD8\xFE\xC3\xD6\x1B\x0E\x48\x3C\x92\x97\x58\x28\x87\x7E\xC4\x81");
    file.extend(credentials(&["trainedAlgorithmicMedia"]));
    assert!(!metadata(&file).has_c2pa);
}

#[test]
fn never_fails_on_damaged_files() {
    for (_, file) in all() {
        for end in 0..file.len() {
            let _ = read(&file[..end]);
        }
        let mut damaged = file.clone();
        for index in 0..file.len() {
            for byte in [0, 0x7F, 0xFF, file[index].wrapping_add(1)] {
                damaged[index] = byte;
                let _ = read(&damaged[..]);
            }
            damaged[index] = file[index];
        }
    }
}

#[test]
fn never_fails_on_hostile_xmp() {
    let deep = xmp(&"<a>".repeat(200_000));
    let wide = xmp(&"<a/>".repeat(600_000));
    let growing = "<!DOCTYPE a [<!ENTITY b \"bbbbbbbbbb\"><!ENTITY c \"&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;\">]><a>&c;</a>";
    for packet in [&deep[..], &wide, growing.as_bytes()] {
        assert_eq!(metadata(&png(8, 8, &[png_xmp(packet)])).title, None);
    }
}

#[test]
fn does_not_unpack_without_a_limit() {
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&vec![b' '; 64 * 1024 * 1024], 6);
    let title = || (b"zTXt", [b"Title\0\0", &packed[..]].concat());
    assert_eq!(metadata(&png(8, 8, &[title()])).title, None);

    // Two hundred of them are not much slower than one, and leave no room for what follows.
    let start = std::time::Instant::now();
    let mut chunks: Vec<_> = (0..200).map(|_| title()).collect();
    chunks.push(png_raw_profile("xmp", &words()));
    assert_eq!(metadata(&png(8, 8, &chunks)).title, None);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn takes_no_more_than_its_share_of_memory() {
    // An item of 65,535 pieces that all name the same 65,535 bytes: 4 GB out of 130 KB.
    let pieces = [&[0xFF, 0xFF][..]; 65_535].concat();
    for method in [0, 1] {
        let place = [&[1, 0, 0, 0, 0x02, 0, 0, 1, 0, 1, 0, method, 0, 0, 0xFF, 0xFF][..], &pieces].concat();
        let entry = boxed(b"infe", &[&[2, 0, 0, 0, 0, 1, 0, 0][..], b"Exif\0"].concat());
        let items = boxed(b"iinf", &[&[0, 0, 0, 0, 0, 1][..], &entry].concat());
        let meta = [&[0; 4][..], &items, &boxed(b"idat", &[7; 65_535]), &boxed(b"iloc", &place)].concat();
        let file = [boxed(b"ftyp", b"heic\0\0\0\0mif1"), boxed(b"meta", &meta)].concat();
        let start = std::time::Instant::now();
        assert_eq!(metadata(&file).camera_model, None);
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }
}

#[test]
fn reads_many_keywords_in_good_time() {
    let items: String = (0..120_000).map(|number| format!("<rdf:li>{number}</rdf:li>")).collect();
    let file = png(8, 8, &[png_xmp(&xmp(&format!("<dc:subject><rdf:Bag>{items}</rdf:Bag></dc:subject>")))]);
    let start = std::time::Instant::now();
    assert_eq!(metadata(&file).keywords.len(), 120_000);
    assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
}

/// Counts the reads and the bytes they fetch.
#[derive(Default)]
struct Counted<'a> {
    file: &'a [u8],
    reads: std::cell::RefCell<Vec<usize>>,
}

impl Counted<'_> {
    /// How often something was fetched, and how much of it in all.
    fn cost(&self) -> (usize, usize) {
        let reads = self.reads.borrow();
        (reads.len(), reads.iter().sum())
    }
}

impl Source for &Counted<'_> {
    type Error = &'static str;

    fn size(&self) -> u64 {
        self.file.len() as u64
    }

    fn read_exact_at(&mut self, position: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        self.reads.borrow_mut().push(buffer.len());
        buffer.copy_from_slice(&self.file[position as usize..][..buffer.len()]);
        Ok(())
    }
}

#[test]
fn fetches_only_the_notes() {
    let mut file = jpeg(4032, 3024, &[exif_segment(&tiff(camera())), xmp_segment(&words())]);
    file.resize(12_000_000, 0);
    let file = Counted { file: &file, ..Default::default() };
    assert_eq!(read(&file).unwrap().unwrap().title.as_deref(), Some("Tower at night"));
    assert_eq!(file.cost(), (1, 8 * 1024));
}

#[test]
fn leaps_over_the_pixels_of_a_png() {
    // Up to 2,000 chunks of pixels and a shorter one, with notes on both sides of them.
    for count in [1, 2, 3, 4, 7, 8, 9, 31, 100, 2000] {
        let mut chunks = vec![png_text("Title", "Before")];
        chunks.extend((0..count).map(|_| (b"IDAT", vec![0; 8192])));
        chunks.extend([(b"IDAT", vec![0; 77]), png_text("Author", "After")]);
        let file = png(8, 8, &chunks);
        let file = Counted { file: &file, ..Default::default() };
        let picture = read(&file).unwrap().unwrap();
        assert_eq!(picture.title.as_deref(), Some("Before"), "{count} chunks");
        assert_eq!(picture.creator.as_deref(), Some("After"), "{count} chunks");
        let (reads, bytes) = file.cost();
        assert!(reads <= 32 && bytes <= 64 * 1024, "{count} chunks: {reads} reads, {bytes} bytes");
    }
}

struct Broken;

impl Source for Broken {
    type Error = &'static str;

    fn size(&self) -> u64 {
        100
    }

    fn read_exact_at(&mut self, _position: u64, _buffer: &mut [u8]) -> Result<(), Self::Error> {
        Err("the disk is gone")
    }
}

#[test]
fn passes_on_the_errors_of_the_source() {
    assert_eq!(read(Broken), Err("the disk is gone"));
}

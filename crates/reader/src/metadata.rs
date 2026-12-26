use crate::{
    ai::{self, Ai, AiEvidence},
    text,
    tiff::{self, Exif},
    xmp::{self, Xmp},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Avif,
    Gif,
    Heic,
    Jpeg,
    Png,
    Tiff,
    Webp,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Avif => "avif",
            Self::Gif => "gif",
            Self::Heic => "heic",
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Tiff => "tiff",
            Self::Webp => "webp",
        }
    }
}

/// What a picture file says about itself. Everything but the format can be missing.
#[derive(Clone, Debug, PartialEq)]
pub struct Metadata {
    pub format: Format,
    /// Width and height as stored, before the picture is turned.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// How to turn the picture before showing it, 1 to 8 as in EXIF.
    pub orientation: Option<u32>,
    /// When the picture was taken by the clock of the camera, in microseconds since 1970.
    pub taken_at: Option<i64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    /// In millimetres.
    pub focal_length: Option<f64>,
    pub f_number: Option<f64>,
    /// In seconds.
    pub exposure_time: Option<f64>,
    pub iso: Option<u32>,
    /// In degrees; south and west are negative.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// In metres above the sea.
    pub altitude: Option<f64>,
    pub software: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub creator: Option<String>,
    pub copyright: Option<String>,
    pub keywords: Vec<String>,
    pub ai: Option<Ai>,
    /// The AI model or program, where the file names one.
    pub ai_system: Option<String>,
    /// The file carries Content Credentials (C2PA). Their signature is not checked.
    pub has_c2pa: bool,
}

impl Metadata {
    /// `generated`, `edited` or nothing.
    pub fn ai_origin(&self) -> Option<&'static str> {
        self.ai.map(|ai| ai.origin.name())
    }
}

/// What was found in a file, before it is put in order.
#[derive(Default)]
pub(crate) struct Notes {
    pub size: Option<(u32, u32)>,
    pub exif: Option<Exif>,
    pub xmp: Vec<Vec<u8>>,
    pub c2pa: Vec<u8>,
    /// The text chunks of a PNG file.
    pub words: Vec<(String, String)>,
}

impl Notes {
    /// The block of a JPEG file that holds either EXIF or XMP, told apart by its first bytes.
    pub fn add_app1(&mut self, block: &[u8]) {
        if block.starts_with(b"Exif\0\0") {
            self.exif.get_or_insert_with(|| tiff::from_block(block));
        } else if let Some(packet) = block.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
            self.xmp.push(packet.to_vec());
        }
    }

    /// For the same fact, the camera's own EXIF note goes first; for words, what people wrote in
    /// an editor (XMP) goes first, as cameras fill the EXIF ones with their name.
    pub fn into_metadata(self, format: Format) -> Metadata {
        let mut exif = self.exif.unwrap_or_default();
        let packets: Vec<String> = self.xmp.iter().chain(&exif.xmp).map(|packet| xmp::decode(packet)).collect();
        let packets: Vec<Xmp> = packets.iter().filter_map(|packet| Xmp::parse(packet)).collect();
        let all = |space: &str, name: &str| -> Vec<String> {
            packets.iter().flat_map(|packet| packet.values(space, name)).collect()
        };
        let one = |space: &str, name: &str| all(space, name).into_iter().next();
        let word = |key: &str| self.words.iter().find(|(name, _)| name == key).map(|(_, words)| words.clone());

        let has_c2pa = !self.c2pa.is_empty() || exif.c2pa.is_some();
        let mut model = None;
        let ai = ai::from_c2pa(&self.c2pa)
            .or_else(|| ai::from_c2pa(exif.c2pa.as_deref()?))
            .map(|origin| (origin, AiEvidence::C2pa))
            .or_else(|| {
                let source_types = all(xmp::IPTC, "DigitalSourceType");
                Some((ai::from_source_types(source_types.iter().map(String::as_str))?, AiEvidence::Iptc))
            })
            .or_else(|| {
                let settings = [word("parameters"), exif.comment.clone()];
                let (origin, name) = settings.iter().flatten().find_map(|settings| ai::from_parameters(settings))?;
                model = name;
                Some((origin, AiEvidence::Parameters))
            })
            .or_else(|| Some((ai::from_workflow(&word("prompt")?)?, AiEvidence::Parameters)))
            .or_else(|| {
                let comment = exif.comment.clone().filter(|comment| comment.contains("AIGC"));
                let labels = [one(xmp::AIGC, "AIGC"), word("AIGC"), comment];
                Some((labels.iter().flatten().find_map(|label| ai::from_aigc(label))?, AiEvidence::Aigc))
            })
            .map(|(origin, evidence)| Ai { origin, evidence });

        let mut keywords: Vec<String> = Vec::new();
        for keyword in all(xmp::DC, "subject") {
            if !keywords.contains(&keyword) {
                keywords.push(keyword);
            }
        }
        let creators = all(xmp::DC, "creator");
        let size = self.size.or(exif.size);
        let number = |space: &str, name: &str| one(space, name).and_then(|value| value.parse().ok());

        Metadata {
            format,
            width: size.map(|(width, _)| width),
            height: size.map(|(_, height)| height),
            orientation: exif
                .orientation
                .or_else(|| number(xmp::TIFF, "Orientation").filter(|value| (1..=8).contains(value))),
            taken_at: exif.taken_at.or_else(|| {
                let written = one(xmp::EXIF, "DateTimeOriginal").or_else(|| one(xmp::PHOTOSHOP, "DateCreated"))?;
                text::timestamp(&written)
            }),
            camera_make: exif.camera_make.take().or_else(|| one(xmp::TIFF, "Make")),
            camera_model: exif.camera_model.take().or_else(|| one(xmp::TIFF, "Model")),
            lens_model: exif
                .lens_model
                .take()
                .or_else(|| one(xmp::EXIF_EX, "LensModel"))
                .or_else(|| one(xmp::AUX, "Lens")),
            focal_length: exif.focal_length,
            f_number: exif.f_number,
            exposure_time: exif.exposure_time,
            iso: exif.iso,
            latitude: exif.latitude,
            longitude: exif.longitude,
            altitude: exif.altitude,
            software: exif.software.take().or_else(|| one(xmp::BASIC, "CreatorTool")).or_else(|| word("Software")),
            title: one(xmp::DC, "title").or_else(|| word("Title")),
            description: one(xmp::DC, "description").or(exif.description.take()).or_else(|| word("Description")),
            creator: (!creators.is_empty())
                .then(|| creators.join(", "))
                .or(exif.creator.take())
                .or_else(|| word("Author")),
            copyright: one(xmp::DC, "rights").or(exif.copyright.take()).or_else(|| word("Copyright")),
            keywords,
            ai,
            ai_system: one(xmp::IPTC, "AISystemUsed").or(model),
            has_c2pa,
        }
    }
}

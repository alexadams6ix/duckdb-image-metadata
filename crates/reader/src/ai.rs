//! Whether a picture is marked as made or edited with AI.
//!
//! A mark is a statement of whoever wrote the file. The signature of Content Credentials is not
//! checked here, and a picture without a mark can still be made with AI.

/// How much of the picture the mark is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiOrigin {
    /// Made with AI as a whole.
    Generated,
    /// A mix: a photo or drawing with parts made by AI.
    Edited,
}

impl AiOrigin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Generated => "generated",
            Self::Edited => "edited",
        }
    }
}

/// Where the mark stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiEvidence {
    /// Content Credentials, a signed record of how the file came to be.
    C2pa,
    /// The digital source type of the IPTC photo metadata standard.
    Iptc,
    /// The settings that Stable Diffusion programs write into their pictures.
    Parameters,
    /// The label that Chinese law asks for.
    Aigc,
}

impl AiEvidence {
    pub fn name(self) -> &'static str {
        match self {
            Self::C2pa => "c2pa",
            Self::Iptc => "iptc",
            Self::Parameters => "parameters",
            Self::Aigc => "aigc",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ai {
    pub origin: AiOrigin,
    pub evidence: AiEvidence,
    /// The model or program, where the mark names it.
    pub system: Option<String>,
}

/// The words of <https://cv.iptc.org/newscodes/digitalsourcetype/>, as links or on their own.
pub(crate) fn from_source_types<'a>(source_types: impl IntoIterator<Item = &'a str>) -> Option<AiOrigin> {
    let (mut generated, mut mixed, mut other) = (false, false, false);
    for source_type in source_types {
        match source_type.rsplit('/').next().unwrap_or_default() {
            "trainedAlgorithmicMedia" | "trainedAlgorithmicData" => generated = true,
            "compositeWithTrainedAlgorithmicMedia" | "compositeSynthetic" => mixed = true,
            // Say what was done to a picture, not where it comes from.
            "algorithmicallyEnhanced" | "humanEdits" | "minorHumanEdits" | "empty" => {}
            _ => other = true,
        }
    }
    if mixed || (generated && other) { Some(AiOrigin::Edited) } else { generated.then_some(AiOrigin::Generated) }
}

/// The source types in a Content Credentials block, which holds one for each step it records.
pub(crate) fn from_c2pa(block: &[u8]) -> Option<AiOrigin> {
    let links = strings_after(block, b"digitalSourceType");
    from_source_types(links.filter(|link| link.contains("/digitalsourcetype/")))
}

/// The settings line of Stable Diffusion programs, and the model it names.
pub(crate) fn from_parameters(settings: &str) -> Option<(AiOrigin, Option<String>)> {
    if !(settings.contains("Steps: ") && settings.contains("Sampler: ")) {
        return None;
    }
    // Set when there was a picture to start from, and for the second pass over a large one.
    let edited = settings.contains("Denoising strength: ") && !settings.contains("Hires ");
    let model = settings.split_once("Model: ").and_then(|(_, rest)| rest.split([',', '\n']).next());
    let origin = if edited { AiOrigin::Edited } else { AiOrigin::Generated };
    Some((origin, model.and_then(crate::text::clean)))
}

/// The steps ComfyUI took: it wrote the picture itself only when one of them is a sampler.
pub(crate) fn from_workflow(steps: &str) -> Option<AiOrigin> {
    let any = |word: &str| strings_after(steps.as_bytes(), b"\"class_type\"").any(|step| step.contains(word));
    any("Sampler").then(|| if any("LoadImage") { AiOrigin::Edited } else { AiOrigin::Generated })
}

/// The label of GB 45438-2025: 1 stands for "made with AI", 2 and 3 for guesses.
pub(crate) fn from_aigc(label: &str) -> Option<AiOrigin> {
    let sure = strings_after(label.as_bytes(), b"\"Label\"").next() == Some("1");
    sure.then_some(AiOrigin::Generated)
}

/// The text behind every `key`, in JSON or in CBOR, the two forms these marks are written in.
fn strings_after<'a>(data: &'a [u8], key: &'a [u8]) -> impl Iterator<Item = &'a str> {
    let mut rest = data;
    std::iter::from_fn(move || {
        loop {
            let found = rest.windows(key.len()).position(|part| part == key)?;
            rest = &rest[found + key.len()..];
            if let Some(text) = cbor_text(rest).or_else(|| json_text(rest)) {
                return Some(text);
            }
        }
    })
}

/// CBOR writes the length of a text in front of it.
fn cbor_text(data: &[u8]) -> Option<&str> {
    let (length, text) = match data {
        [head @ 0x60..=0x77, text @ ..] => (usize::from(head - 0x60), text),
        [0x78, length, text @ ..] => (usize::from(*length), text),
        [0x79, high, low, text @ ..] => (usize::from(u16::from_be_bytes([*high, *low])), text),
        _ => return None,
    };
    std::str::from_utf8(text.get(..length)?).ok()
}

fn json_text(data: &[u8]) -> Option<&str> {
    let data = data.strip_prefix(b"\"").unwrap_or(data);
    let data = data.trim_ascii_start().strip_prefix(b":")?.trim_ascii_start().strip_prefix(b"\"")?;
    let end = data.iter().position(|byte| *byte == b'"')?;
    std::str::from_utf8(&data[..end]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPTC: &str = "http://cv.iptc.org/newscodes/digitalsourcetype/";

    fn cbor(links: &[&str]) -> Vec<u8> {
        links.iter().fold(Vec::new(), |mut block, link| {
            let link = format!("{IPTC}{link}");
            block.extend(b"\x71digitalSourceType\x78");
            block.push(link.len() as u8);
            block.extend(link.bytes());
            // The next key starts with a byte that is a letter as well.
            block.extend(b"\x6dsoftwareAgent");
            block
        })
    }

    #[test]
    fn tells_made_from_edited() {
        for (source_types, origin) in [
            (vec!["trainedAlgorithmicMedia"], Some(AiOrigin::Generated)),
            (vec!["trainedAlgorithmicMedia", "humanEdits"], Some(AiOrigin::Generated)),
            (vec!["compositeWithTrainedAlgorithmicMedia"], Some(AiOrigin::Edited)),
            (vec!["compositeSynthetic"], Some(AiOrigin::Edited)),
            (vec!["digitalCapture", "trainedAlgorithmicMedia"], Some(AiOrigin::Edited)),
            (vec!["digitalCapture"], None),
            (vec!["algorithmicMedia"], None),
            (vec!["composite"], None),
            (vec!["algorithmicallyEnhanced"], None),
            (vec![], None),
        ] {
            assert_eq!(from_source_types(source_types.iter().copied()), origin, "{source_types:?}");
            assert_eq!(from_c2pa(&cbor(&source_types)), origin, "{source_types:?} in CBOR");
            let json = source_types.iter().map(|word| format!(r#"{{"digitalSourceType" : "{IPTC}{word}"}}"#));
            assert_eq!(from_c2pa(json.collect::<String>().as_bytes()), origin, "{source_types:?} in JSON");
        }
    }

    #[test]
    fn survives_cut_off_credentials() {
        let block = cbor(&["trainedAlgorithmicMedia", "digitalCapture"]);
        for end in 0..block.len() {
            from_c2pa(&block[..end]);
        }
        assert_eq!(from_c2pa(b"\x71digitalSourceType"), None);
        assert_eq!(from_c2pa(b"\x71digitalSourceType\x79\xFF\xFFhttp"), None);
    }

    #[test]
    fn reads_the_settings_of_stable_diffusion() {
        let made = "a red fox\nNegative prompt: blur\nSteps: 20, Sampler: Euler a, CFG scale: 7, Seed: 1, \
                    Size: 512x512, Model hash: 6ce0161689, Model: sd_xl_base, Version: v1.10.1";
        assert_eq!(from_parameters(made), Some((AiOrigin::Generated, Some("sd_xl_base".into()))));
        let larger = format!("{made}, Denoising strength: 0.4, Hires upscale: 2");
        assert_eq!(from_parameters(&larger).map(|found| found.0), Some(AiOrigin::Generated));
        let edited = format!("{made}, Denoising strength: 0.4");
        assert_eq!(from_parameters(&edited).map(|found| found.0), Some(AiOrigin::Edited));
        assert_eq!(from_parameters("Steps: wash, dry, fold"), None);
    }

    #[test]
    fn reads_the_steps_of_comfyui() {
        let step = |kind: &str| format!(r#""1": {{"inputs": {{}}, "class_type": "{kind}"}}, "#);
        assert_eq!(from_workflow(&step("KSampler")), Some(AiOrigin::Generated));
        assert_eq!(from_workflow(&(step("LoadImage") + &step("SamplerCustomAdvanced"))), Some(AiOrigin::Edited));
        assert_eq!(from_workflow(&(step("LoadImage") + &step("ImageScale"))), None);
        assert_eq!(from_workflow("KSampler"), None);
    }

    #[test]
    fn counts_only_the_sure_chinese_label() {
        assert_eq!(from_aigc(r#"{"AIGC":{"Label":"1","ContentProducer":"x"}}"#), Some(AiOrigin::Generated));
        assert_eq!(from_aigc(r#"{"Label": "2"}"#), None);
        assert_eq!(from_aigc("AIGC"), None);
    }
}

//! XMP: what programs and people write about a picture, as XML.

use roxmltree::{Document, Node, ParsingOptions};

use crate::text;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

pub(crate) const AIGC: &str = "http://www.tc260.org.cn/ns/AIGC/1.0/";
pub(crate) const AUX: &str = "http://ns.adobe.com/exif/1.0/aux/";
pub(crate) const BASIC: &str = "http://ns.adobe.com/xap/1.0/";
pub(crate) const DC: &str = "http://purl.org/dc/elements/1.1/";
pub(crate) const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
pub(crate) const EXIF_EX: &str = "http://cipa.jp/exif/1.0/";
pub(crate) const IPTC: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
pub(crate) const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
pub(crate) const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";

/// More than any program writes, few enough to stay small in memory.
const MAX_NODES: u32 = 500_000;

/// The text of a packet; some old programs write it as UTF-16.
pub(crate) fn decode(packet: &[u8]) -> String {
    match packet {
        [0xFE, 0xFF, ..] | [0xFF, 0xFE, ..] | [0, b'<', ..] | [b'<', 0, ..] => {
            text::decode_utf16(packet, false).unwrap_or_default()
        }
        _ => String::from_utf8_lossy(packet).into_owned(),
    }
}

pub(crate) struct Xmp<'a>(Document<'a>);

impl<'a> Xmp<'a> {
    pub fn parse(packet: &'a str) -> Option<Self> {
        let packet = packet.trim_matches(|letter: char| letter.is_whitespace() || matches!(letter, '\0' | '\u{FEFF}'));
        let options = ParsingOptions { nodes_limit: MAX_NODES, ..ParsingOptions::default() };
        Document::parse_with_options(packet, options).ok().map(Self)
    }

    /// Every value of a property of the picture itself, not of the pictures it was made from.
    /// A property is written as an attribute, as an element or as an element with a list in it.
    pub fn values(&self, space: &str, name: &str) -> Vec<String> {
        let of_picture = |node: &Node| {
            node.has_tag_name((RDF, "Description"))
                && node.parent().is_some_and(|parent| parent.has_tag_name((RDF, "RDF")))
        };
        let mut values = Vec::new();
        for description in self.0.descendants().filter(of_picture) {
            values.extend(description.attribute((space, name)).and_then(text::clean));
            for property in description.children().filter(|child| child.has_tag_name((space, name))) {
                let entries = property.descendants().filter(|node| node.has_tag_name((RDF, "li")));
                let listed = values.len();
                let value =
                    |entry: Node<'_, 'a>| entry.attribute((RDF, "resource")).or(entry.text()).and_then(text::clean);
                values.extend(entries.filter_map(value));
                if values.len() == listed {
                    let value = property.attribute((RDF, "resource")).or(property.text());
                    values.extend(value.and_then(text::clean));
                }
            }
        }
        values
    }
}

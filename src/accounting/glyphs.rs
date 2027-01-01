//! What Helvetica cannot write: text shaped with the embedded Noto fonts, and the part of
//! each font that a document needs to carry.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use harfrust::font::Font;
use harfrust::{Buffer, GlyphId, ShapeOptions, ShaperFont, shape};
use lopdf::{Document, Object, ObjectId, Stream, dictionary};
use subsetter::{GlyphRemapper, Tag, subset_with_variations};

use crate::error::Error;
use crate::fonts::FONTS;

const LATIN: usize = 0;
const DEVANAGARI: usize = 1;
const CHINESE: usize = 2;
const JAPANESE: usize = 3;
const KOREAN: usize = 4;
const OTHERS: [usize; 5] = [5, 6, 7, 8, 9];

/// A position in ems, and the characters a glyph stands for.
pub struct Glyph {
    pub id: u16,
    pub advance: f32,
    pub x: f32,
    pub y: f32,
    pub text: String,
}

pub struct Run {
    pub face: Face,
    pub glyphs: Vec<Glyph>,
}

/// One of the embedded fonts at one of the two weights.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Face {
    index: usize,
    bold: bool,
}

impl Face {
    /// The name of the font in the resources of the pages.
    pub fn resource(self) -> String {
        format!("N{}{}", self.index, if self.bold { "b" } else { "r" })
    }

    fn weight(self) -> f32 {
        if self.bold { 700.0 } else { 400.0 }
    }

    fn font(self) -> Option<&'static Font> {
        static LOADED: [[OnceLock<Option<Font>>; 2]; FONTS.len()] =
            [const { [const { OnceLock::new() }; 2] }; FONTS.len()];
        LOADED
            .get(self.index)?
            .get(usize::from(self.bold))?
            .get_or_init(|| {
                let font = Font::new(*FONTS.get(self.index)?, 0)?;
                Some(
                    font.instance_builder()
                        .variations([("wght", self.weight())])
                        .build(),
                )
            })
            .as_ref()
    }

    fn has(self, c: char) -> bool {
        self.font()
            .is_some_and(|font| font.charmap().map_unicode(c).is_some())
    }
}

/// Han characters are shared by Chinese, Japanese and Korean but drawn differently.
fn order(lang: &str, text: &str) -> impl Iterator<Item = usize> {
    let kana = text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c));
    let hangul = text.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c));
    let cjk = if lang == "ja" || kana {
        [JAPANESE, CHINESE, KOREAN]
    } else if lang == "ko" || hangul {
        [KOREAN, CHINESE, JAPANESE]
    } else {
        [CHINESE, JAPANESE, KOREAN]
    };
    [LATIN, DEVANAGARI].into_iter().chain(cjk).chain(OTHERS)
}

/// The text cut where the font has to change. A character no font has becomes `?`.
fn split(text: &str, bold: bool, lang: &str) -> Vec<(Face, String)> {
    let mut parts: Vec<(Face, String)> = Vec::new();
    for c in text.chars() {
        // Spaces, digits, punctuation and joiners stay with the text around them
        let neutral =
            (c.is_ascii() && !c.is_ascii_alphabetic()) || matches!(c, '\u{200c}' | '\u{200d}');
        let current = parts
            .last()
            .map(|(face, _)| *face)
            .filter(|face| neutral && face.has(c));
        let found = current.or_else(|| {
            order(lang, text)
                .map(|index| Face { index, bold })
                .find(|face| face.has(c))
        });
        let (face, c) = match found {
            Some(face) => (face, c),
            None => (Face { index: LATIN, bold }, '?'),
        };
        match parts.last_mut() {
            Some((last, part)) if *last == face => part.push(c),
            _ => parts.push((face, c.to_string())),
        }
    }
    parts
}

fn shaped(face: Face, text: &str) -> Option<Run> {
    let font = face.font()?;
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    shape(&ShaperFont::new(font), &mut buffer, ShapeOptions::new()).ok()?;
    let em = f32::from(font.units_per_em());
    let infos = buffer.glyph_infos();
    let mut starts: Vec<usize> = infos.iter().map(|info| info.cluster as usize).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut previous = None;
    let glyphs = infos
        .iter()
        .zip(buffer.glyph_positions())
        .map(|(info, position)| {
            let from = info.cluster as usize;
            let to = starts
                .iter()
                .find(|&&start| start > from)
                .copied()
                .unwrap_or(text.len());
            // Only the first glyph of a cluster carries its characters
            let stands_for = if previous.replace(from) == Some(from) {
                ""
            } else {
                text.get(from..to).unwrap_or_default()
            };
            Glyph {
                id: u16::try_from(info.glyph_id).unwrap_or_default(),
                advance: position.x_advance as f32 / em,
                x: position.x_offset as f32 / em,
                y: position.y_offset as f32 / em,
                text: stands_for.to_string(),
            }
        })
        .collect();
    Some(Run { face, glyphs })
}

/// Left to right text only: no embedded font writes the other direction.
pub fn runs(text: &str, bold: bool, lang: &str) -> Vec<Run> {
    split(text, bold, lang)
        .into_iter()
        .filter_map(|(face, part)| shaped(face, &part))
        .collect()
}

/// The glyphs of one face used so far, renumbered in the order they appear.
#[derive(Default)]
struct Used {
    remapper: GlyphRemapper,
    /// By new number: the former one and the characters it stands for
    glyphs: BTreeMap<u16, (u16, String)>,
}

#[derive(Default)]
pub struct Embedded {
    faces: BTreeMap<Face, Used>,
}

impl Embedded {
    /// The number of the glyph in the part of the font that will be embedded.
    pub fn number(&mut self, face: Face, glyph: &Glyph) -> u16 {
        let used = self.faces.entry(face).or_default();
        let number = used.remapper.remap(glyph.id);
        let entry = used
            .glyphs
            .entry(number)
            .or_insert((glyph.id, String::new()));
        if entry.1.is_empty() {
            entry.1.clone_from(&glyph.text);
        }
        number
    }

    /// Add the fonts to the document and return them by resource name.
    pub fn write(self, document: &mut Document) -> Result<Vec<(String, ObjectId)>, Error> {
        self.faces
            .into_iter()
            .map(|(face, used)| Ok((face.resource(), embed(document, face, &used)?)))
            .collect()
    }
}

fn compressed(dictionary: lopdf::Dictionary, content: Vec<u8>) -> Result<Stream, Error> {
    let mut stream = Stream::new(dictionary, content);
    stream
        .compress()
        .map_err(|e| Error::Message(e.to_string()))?;
    Ok(stream)
}

fn embed(document: &mut Document, face: Face, used: &Used) -> Result<ObjectId, Error> {
    let missing = || Error::Message("embedded font unreadable".into());
    let font = face.font().ok_or_else(missing)?;
    let data = FONTS.get(face.index).ok_or_else(missing)?;
    let subset = subset_with_variations(
        data,
        0,
        &[(Tag::new(b"wght"), face.weight())],
        &used.remapper,
    )
    .map_err(|e| Error::Message(format!("font subset: {e}")))?;

    let em = f32::from(font.units_per_em());
    let thousandths = |value: f32| (value * 1000.0 / em).round() as i64;
    let metrics = font.metrics();
    let advances = font.glyph_metrics();
    let widths: Vec<Object> = (0..used.remapper.num_gids())
        .map(|number| {
            used.glyphs.get(&number).map_or(0, |(former, _)| {
                thousandths(advances.h_advance(GlyphId::new(u32::from(*former))))
            })
        })
        .map(Object::from)
        .collect();
    let (ascent, descent) = metrics.hhea_line.as_ref().map_or((em, 0.0), |line| {
        (line.ascender.to_f32(), line.descender.to_f32())
    });
    let bounds = &metrics.bounds;

    // Six capitals mark a part of a font
    let tag: String = (0..6)
        .map(|i| {
            let digit = (face.index * 2 + usize::from(face.bold) + i) % 26;
            char::from(b'A' + digit as u8)
        })
        .collect();
    let name = format!("{tag}+{}", face.resource());

    let length = i64::try_from(subset.len()).unwrap_or_default();
    let file = document.add_object(compressed(dictionary! { "Length1" => length }, subset)?);
    let descriptor = document.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => name.as_str(),
        "Flags" => 4,
        "FontBBox" => vec![
            thousandths(bounds.x_min.to_f32()).into(),
            thousandths(bounds.y_min.to_f32()).into(),
            thousandths(bounds.x_max.to_f32()).into(),
            thousandths(bounds.y_max.to_f32()).into(),
        ],
        "ItalicAngle" => 0,
        "Ascent" => thousandths(ascent),
        "Descent" => thousandths(descent),
        "CapHeight" => thousandths(ascent),
        "StemV" => if face.bold { 120 } else { 80 },
        "FontFile2" => file,
    });
    let descendant = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "CIDFontType2",
        "BaseFont" => name.as_str(),
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"),
            "Supplement" => 0,
        },
        "FontDescriptor" => descriptor,
        "W" => vec![0.into(), widths.into()],
        "CIDToGIDMap" => "Identity",
    });
    let unicode = document.add_object(compressed(dictionary! {}, to_unicode(used))?);
    Ok(document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => name.as_str(),
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![descendant.into()],
        "ToUnicode" => unicode,
    }))
}

/// What lets a reader search and copy the text.
fn to_unicode(used: &Used) -> Vec<u8> {
    let known: Vec<String> = used
        .glyphs
        .iter()
        .filter(|(_, (_, text))| !text.is_empty())
        .map(|(number, (_, text))| {
            let units: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            format!("<{number:04X}> <{units}>\n")
        })
        .collect();
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    for block in known.chunks(100) {
        map.push_str(&format!(
            "{} beginbfchar\n{}endbfchar\n",
            block.len(),
            block.concat()
        ));
    }
    map.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    map.into_bytes()
}

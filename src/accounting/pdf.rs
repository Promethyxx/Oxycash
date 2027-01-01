//! A4 pages written with the built-in Helvetica fonts for Western European text, and with
//! embedded Noto fonts for the rest.
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, StringFormat, dictionary};

use crate::accounting::glyphs::{self, Embedded};
use crate::error::Error;

pub const WIDTH: f32 = 595.28;
pub const HEIGHT: f32 = 841.89;
pub const MM: f32 = 72.0 / 25.4;

/// One character in the WinAnsi encoding, if it has one.
fn win_ansi(c: char) -> Option<u8> {
    match c {
        ' '..='~' | '\u{a0}'..='\u{ff}' => u8::try_from(u32::from(c)).ok(),
        '€' => Some(0x80),
        '…' => Some(0x85),
        'Š' => Some(0x8a),
        'Œ' => Some(0x8c),
        'Ž' => Some(0x8e),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '–' => Some(0x96),
        '—' => Some(0x97),
        'š' => Some(0x9a),
        'œ' => Some(0x9c),
        'ž' => Some(0x9e),
        _ => None,
    }
}

pub fn printable(text: &str) -> bool {
    text.chars().all(|c| win_ansi(c).is_some())
}

fn encode(text: &str) -> Vec<u8> {
    text.chars().map(|c| win_ansi(c).unwrap_or(b'?')).collect()
}

/// The width of a text, approximate for the words written with Helvetica.
pub fn width(text: &str, size: f32) -> f32 {
    width_of(text, size, false, "")
}

fn width_of(text: &str, size: f32, bold: bool, lang: &str) -> f32 {
    if !printable(text) {
        return glyphs::runs(text, bold, lang)
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| glyph.advance * size)
            .sum();
    }
    let units: u32 = text
        .chars()
        .map(|c| match c {
            '\'' => 191,
            ' ' | '.' | ',' | ':' | 'i' | 'l' | 'I' => 278,
            '-' | '(' | ')' | 'r' => 333,
            '+' => 584,
            'm' | 'M' | 'W' => 833,
            'A'..='Z' => 667,
            _ => 556,
        })
        .sum();
    units as f32 * size / 1000.0
}

enum Item {
    Drawn(Vec<Operation>),
    /// Written with the embedded fonts, whose glyph numbers are only known at the end
    Shaped {
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        text: String,
    },
}

#[derive(Default)]
pub struct Page {
    items: Vec<Item>,
}

impl Page {
    /// `x` and `y` count in points from the bottom left corner.
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, text: &str) {
        if !printable(text) {
            self.items.push(Item::Shaped {
                x,
                y,
                size,
                bold,
                text: text.to_string(),
            });
            return;
        }
        let font = if bold { "F2" } else { "F1" };
        self.items.push(Item::Drawn(vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec![font.into(), size.into()]),
            Operation::new("Td", vec![x.into(), y.into()]),
            Operation::new(
                "Tj",
                vec![Object::String(encode(text), StringFormat::Literal)],
            ),
            Operation::new("ET", vec![]),
        ]));
    }

    pub fn right(&mut self, x: f32, y: f32, size: f32, bold: bool, text: &str) {
        self.text(x - width_of(text, size, bold, ""), y, size, bold, text);
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.items.push(Item::Drawn(vec![
            Operation::new("w", vec![0.5.into()]),
            Operation::new("m", vec![from.0.into(), from.1.into()]),
            Operation::new("l", vec![to.0.into(), to.1.into()]),
            Operation::new("S", vec![]),
        ]));
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, black: bool) {
        let shade = if black { 0.0 } else { 1.0 };
        self.items.push(Item::Drawn(vec![
            Operation::new("g", vec![shade.into()]),
            Operation::new("re", vec![x.into(), y.into(), w.into(), h.into()]),
            Operation::new("f", vec![]),
            Operation::new("g", vec![0.0.into()]),
        ]));
    }
}

/// The operations of a text written glyph by glyph, each at the place shaping gave it.
fn written(
    embedded: &mut Embedded,
    (x, y): (f32, f32),
    size: f32,
    runs: Vec<glyphs::Run>,
) -> Vec<Operation> {
    let mut operations = vec![Operation::new("BT", vec![])];
    let mut cursor = x;
    for run in runs {
        operations.push(Operation::new(
            "Tf",
            vec![run.face.resource().as_str().into(), size.into()],
        ));
        for glyph in run.glyphs {
            let number = embedded.number(run.face, &glyph);
            operations.push(Operation::new(
                "Tm",
                vec![
                    1.into(),
                    0.into(),
                    0.into(),
                    1.into(),
                    (cursor + glyph.x * size).into(),
                    (y + glyph.y * size).into(),
                ],
            ));
            operations.push(Operation::new(
                "Tj",
                vec![Object::String(
                    number.to_be_bytes().to_vec(),
                    StringFormat::Hexadecimal,
                )],
            ));
            cursor += glyph.advance * size;
        }
    }
    operations.push(Operation::new("ET", vec![]));
    operations
}

/// `lang` picks the shapes of the characters that Chinese, Japanese and Korean share.
pub fn document(pages: Vec<Page>, lang: &str) -> Result<Vec<u8>, Error> {
    let fail = |e: lopdf::Error| Error::Message(e.to_string());
    let mut document = Document::with_version("1.5");
    let tree = document.new_object_id();
    let mut font = |name: &str| {
        document.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => name,
            "Encoding" => "WinAnsiEncoding",
        })
    };
    let (regular, bold) = (font("Helvetica"), font("Helvetica-Bold"));
    let mut embedded = Embedded::default();
    let resources = document.new_object_id();
    let mut kids = Vec::new();
    for page in pages {
        let mut operations = Vec::new();
        for item in page.items {
            match item {
                Item::Drawn(drawn) => operations.extend(drawn),
                Item::Shaped {
                    x,
                    y,
                    size,
                    bold,
                    text,
                } => {
                    let runs = glyphs::runs(&text, bold, lang);
                    operations.extend(written(&mut embedded, (x, y), size, runs));
                }
            }
        }
        let content = Content { operations };
        let stream =
            document.add_object(Stream::new(dictionary! {}, content.encode().map_err(fail)?));
        let id = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "Contents" => stream,
        });
        kids.push(Object::from(id));
    }
    let mut fonts = dictionary! { "F1" => regular, "F2" => bold };
    for (name, id) in embedded.write(&mut document)? {
        fonts.set(name, id);
    }
    document.objects.insert(
        resources,
        Object::Dictionary(dictionary! { "Font" => fonts }),
    );
    let count = i64::try_from(kids.len()).unwrap_or_default();
    document.objects.insert(
        tree,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => count,
            "Resources" => resources,
            "MediaBox" => vec![0.into(), 0.into(), WIDTH.into(), HEIGHT.into()],
        }),
    );
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    document.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPTS: [&str; 11] = [
        "Łódź ığdır Việt",
        "Київ Αθήνα",
        "हिन्दी मराठी",
        "বাংলা",
        "தமிழ்",
        "తెలుగు",
        "ภาษาไทย",
        "አማርኛ",
        "中文预算",
        "かな予算",
        "한글",
    ];

    #[test]
    fn every_script_of_the_app_is_written_with_an_embedded_font() -> Result<(), Error> {
        let mut page = Page::default();
        let mut y = HEIGHT - 60.0;
        for text in SCRIPTS {
            assert!(
                glyphs::runs(text, false, "")
                    .iter()
                    .flat_map(|run| &run.glyphs)
                    .all(|glyph| glyph.id != 0),
                "{text}"
            );
            page.text(50.0, y, 14.0, false, text);
            page.text(320.0, y, 14.0, true, text);
            y -= 26.0;
        }
        let bytes = document(vec![page], "en")?;
        if let Ok(path) = std::env::var("OXYCASH_PDF_SAMPLE") {
            std::fs::write(path, &bytes)?;
        }
        // Only the glyphs in use travel: the fonts themselves weigh tens of megabytes
        assert!(bytes.len() < 600_000, "{}", bytes.len());
        let read = lopdf::Document::load_mem(&bytes).map_err(|e| Error::Message(e.to_string()))?;
        let text = read
            .extract_text(&[1])
            .map_err(|e| Error::Message(e.to_string()))?;
        assert!(text.contains("Łódź") && text.contains("Київ"), "{text}");
        Ok(())
    }

    #[test]
    fn western_text_embeds_nothing() -> Result<(), Error> {
        let mut page = Page::default();
        page.text(50.0, 700.0, 10.0, false, "Quittance à payer : 12.50 €");
        let bytes = document(vec![page], "fr")?;
        assert!(!bytes.windows(8).any(|w| w == b"CIDFontT"));
        Ok(())
    }

    #[test]
    fn a_shaped_text_has_a_width() {
        assert!(width("中文", 10.0) > width("中", 10.0));
    }
}

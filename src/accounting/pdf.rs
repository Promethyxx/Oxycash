//! A4 pages written with the built-in Helvetica fonts, which only hold Western European text.
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, StringFormat, dictionary};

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

/// The width of a text, exact for amounts and approximate for words.
pub fn width(text: &str, size: f32) -> f32 {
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

#[derive(Default)]
pub struct Page {
    operations: Vec<Operation>,
}

impl Page {
    /// `x` and `y` count in points from the bottom left corner.
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, text: &str) {
        let font = if bold { "F2" } else { "F1" };
        self.operations.extend([
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec![font.into(), size.into()]),
            Operation::new("Td", vec![x.into(), y.into()]),
            Operation::new(
                "Tj",
                vec![Object::String(encode(text), StringFormat::Literal)],
            ),
            Operation::new("ET", vec![]),
        ]);
    }

    pub fn right(&mut self, x: f32, y: f32, size: f32, bold: bool, text: &str) {
        self.text(x - width(text, size), y, size, bold, text);
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.operations.extend([
            Operation::new("w", vec![0.5.into()]),
            Operation::new("m", vec![from.0.into(), from.1.into()]),
            Operation::new("l", vec![to.0.into(), to.1.into()]),
            Operation::new("S", vec![]),
        ]);
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, black: bool) {
        let shade = if black { 0.0 } else { 1.0 };
        self.operations.extend([
            Operation::new("g", vec![shade.into()]),
            Operation::new("re", vec![x.into(), y.into(), w.into(), h.into()]),
            Operation::new("f", vec![]),
            Operation::new("g", vec![0.0.into()]),
        ]);
    }
}

pub fn document(pages: Vec<Page>) -> Result<Vec<u8>, Error> {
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
    let resources = document.add_object(dictionary! {
        "Font" => dictionary! { "F1" => regular, "F2" => bold },
    });
    let mut kids = Vec::new();
    for page in pages {
        let content = Content {
            operations: page.operations,
        };
        let stream =
            document.add_object(Stream::new(dictionary! {}, content.encode().map_err(fail)?));
        let id = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "Contents" => stream,
        });
        kids.push(Object::from(id));
    }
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

//! Embedded Noto fonts, so that every language renders the same on every system.

use std::sync::Arc;

use slint::fontique_012::{fontique, shared_collection};

pub(crate) const FONTS: [&[u8]; 10] = [
    include_bytes!("../assets/fonts/NotoSans.ttf"),
    include_bytes!("../assets/fonts/NotoSansDevanagari.ttf"),
    include_bytes!("../assets/fonts/NotoSansSC.ttf"),
    include_bytes!("../assets/fonts/NotoSansJP.ttf"),
    include_bytes!("../assets/fonts/NotoSansKR.ttf"),
    include_bytes!("../assets/fonts/NotoSansEthiopic.ttf"),
    include_bytes!("../assets/fonts/NotoSansBengali.ttf"),
    include_bytes!("../assets/fonts/NotoSansTamil.ttf"),
    include_bytes!("../assets/fonts/NotoSansTelugu.ttf"),
    include_bytes!("../assets/fonts/NotoSansThai.ttf"),
];

fn register_into(collection: &mut fontique::Collection) {
    for data in FONTS {
        collection.register_fonts(fontique::Blob::new(Arc::new(data)), None);
    }
}

/// Han characters are shared by Chinese, Japanese and Korean but drawn differently.
fn cjk_order(lang: &str) -> [&'static str; 3] {
    match lang {
        "ja" => ["Noto Sans JP", "Noto Sans SC", "Noto Sans KR"],
        "ko" => ["Noto Sans KR", "Noto Sans SC", "Noto Sans JP"],
        _ => ["Noto Sans SC", "Noto Sans JP", "Noto Sans KR"],
    }
}

pub fn register() {
    register_into(&mut shared_collection());
}

/// Choose the embedded fonts used for the scripts that Noto Sans does not cover.
pub fn prefer(lang: &str) {
    let mut collection = shared_collection();
    let cjk = cjk_order(lang);
    for (script, families) in [
        (*b"Hani", &cjk[..]),
        (*b"Hira", &cjk[..]),
        (*b"Kana", &cjk[..]),
        (*b"Hang", &cjk[..]),
        (*b"Deva", &["Noto Sans Devanagari"][..]),
        (*b"Ethi", &["Noto Sans Ethiopic"][..]),
        (*b"Beng", &["Noto Sans Bengali"][..]),
        (*b"Taml", &["Noto Sans Tamil"][..]),
        (*b"Telu", &["Noto Sans Telugu"][..]),
        (*b"Thai", &["Noto Sans Thai"][..]),
    ] {
        let ids: Vec<_> = families
            .iter()
            .filter_map(|name| collection.family_id(name))
            .collect();
        collection.set_fallbacks(
            fontique::FallbackKey::new(fontique::Script::from_bytes(script), None),
            ids.into_iter(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_expected_family_is_embedded() {
        let mut collection = fontique::Collection::new(fontique::CollectionOptions {
            system_fonts: false,
            ..Default::default()
        });
        register_into(&mut collection);
        for name in [
            "Noto Sans",
            "Noto Sans Devanagari",
            "Noto Sans Ethiopic",
            "Noto Sans Bengali",
            "Noto Sans Tamil",
            "Noto Sans Telugu",
            "Noto Sans Thai",
        ]
        .into_iter()
        .chain(cjk_order("en"))
        {
            assert!(collection.family_id(name).is_some(), "{name}");
        }
    }
}

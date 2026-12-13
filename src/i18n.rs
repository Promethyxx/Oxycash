use std::collections::HashMap;
use std::sync::OnceLock;

/// One entry per language: add the TOML file in `i18n/` and register it here.
const SOURCES: &[(&str, &str)] = &[
    ("en", include_str!("../i18n/en.toml")),
    ("fr", include_str!("../i18n/fr.toml")),
];

type Table = HashMap<String, String>;

fn tables() -> &'static HashMap<&'static str, Table> {
    static TABLES: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        SOURCES
            .iter()
            .map(|&(lang, text)| (lang, toml::from_str(text).unwrap_or_default()))
            .collect()
    })
}

/// All strings of a language, with English filling the gaps.
pub fn get_translations(lang: &str) -> HashMap<&'static str, &'static str> {
    let mut out = HashMap::new();
    for code in ["en", lang] {
        if let Some(table) = tables().get(code) {
            out.extend(table.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        }
    }
    out
}

pub fn tr(lang: &str, key: &str) -> String {
    get_translations(lang)
        .get(key)
        .copied()
        .unwrap_or(key)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_language_has_the_same_keys() {
        let keys = |lang: &str| -> BTreeSet<&String> {
            tables()
                .get(lang)
                .map(|t| t.keys().collect())
                .unwrap_or_default()
        };
        assert!(!keys("en").is_empty());
        for (lang, _) in SOURCES {
            assert_eq!(keys(lang), keys("en"), "{lang}");
        }
    }
}

use std::collections::HashMap;
use std::sync::OnceLock;

/// One entry per language: add the TOML file in `i18n/` and register it here.
const SOURCES: &[(&str, &str)] = &[
    ("en", include_str!("../i18n/en.toml")),
    ("fr", include_str!("../i18n/fr.toml")),
    ("es", include_str!("../i18n/es.toml")),
    ("pt", include_str!("../i18n/pt.toml")),
    ("de", include_str!("../i18n/de.toml")),
    ("nl", include_str!("../i18n/nl.toml")),
    ("it", include_str!("../i18n/it.toml")),
    ("pl", include_str!("../i18n/pl.toml")),
    ("uk", include_str!("../i18n/uk.toml")),
    ("ru", include_str!("../i18n/ru.toml")),
    ("tr", include_str!("../i18n/tr.toml")),
    ("zh", include_str!("../i18n/zh.toml")),
    ("ja", include_str!("../i18n/ja.toml")),
    ("ko", include_str!("../i18n/ko.toml")),
    ("hi", include_str!("../i18n/hi.toml")),
    ("bn", include_str!("../i18n/bn.toml")),
    ("mr", include_str!("../i18n/mr.toml")),
    ("ta", include_str!("../i18n/ta.toml")),
    ("te", include_str!("../i18n/te.toml")),
    ("th", include_str!("../i18n/th.toml")),
    ("vi", include_str!("../i18n/vi.toml")),
    ("id", include_str!("../i18n/id.toml")),
    ("tl", include_str!("../i18n/tl.toml")),
    ("sw", include_str!("../i18n/sw.toml")),
    ("ha", include_str!("../i18n/ha.toml")),
    ("pcm", include_str!("../i18n/pcm.toml")),
    ("am", include_str!("../i18n/am.toml")),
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

/// Every language as `(code, native name)`, in the order of `SOURCES`.
pub fn languages() -> Vec<(&'static str, &'static str)> {
    SOURCES
        .iter()
        .map(|&(code, _)| {
            let name = get_translations(code).get("lang_name").copied();
            (code, name.unwrap_or(code))
        })
        .collect()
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

use std::collections::HashMap;
use std::sync::OnceLock;

/// One entry per language: add the TOML file in `i18n/` and register it here with its English name.
const SOURCES: &[(&str, &str, &str)] = &[
    ("en", "English", include_str!("../i18n/en.toml")),
    ("fr", "French", include_str!("../i18n/fr.toml")),
    ("es", "Spanish", include_str!("../i18n/es.toml")),
    ("pt", "Portuguese, Brazil", include_str!("../i18n/pt.toml")),
    ("de", "German", include_str!("../i18n/de.toml")),
    ("nl", "Dutch", include_str!("../i18n/nl.toml")),
    ("it", "Italian", include_str!("../i18n/it.toml")),
    ("pl", "Polish", include_str!("../i18n/pl.toml")),
    ("sl", "Slovenian", include_str!("../i18n/sl.toml")),
    ("uk", "Ukrainian", include_str!("../i18n/uk.toml")),
    ("ru", "Russian", include_str!("../i18n/ru.toml")),
    ("tr", "Turkish", include_str!("../i18n/tr.toml")),
    ("zh", "Chinese, Simplified", include_str!("../i18n/zh.toml")),
    ("ja", "Japanese", include_str!("../i18n/ja.toml")),
    ("ko", "Korean", include_str!("../i18n/ko.toml")),
    ("hi", "Hindi", include_str!("../i18n/hi.toml")),
    ("bn", "Bengali", include_str!("../i18n/bn.toml")),
    ("mr", "Marathi", include_str!("../i18n/mr.toml")),
    ("ta", "Tamil", include_str!("../i18n/ta.toml")),
    ("te", "Telugu", include_str!("../i18n/te.toml")),
    ("th", "Thai", include_str!("../i18n/th.toml")),
    ("vi", "Vietnamese", include_str!("../i18n/vi.toml")),
    ("id", "Indonesian", include_str!("../i18n/id.toml")),
    ("tl", "Tagalog", include_str!("../i18n/tl.toml")),
    ("sw", "Swahili", include_str!("../i18n/sw.toml")),
    ("ha", "Hausa", include_str!("../i18n/ha.toml")),
    ("pcm", "Nigerian Pidgin", include_str!("../i18n/pcm.toml")),
    ("am", "Amharic", include_str!("../i18n/am.toml")),
];

/// The setting that follows the system language.
pub const AUTO: &str = "auto";

/// The language to use for a setting.
pub fn resolve(setting: &str) -> &str {
    static SYSTEM: OnceLock<&'static str> = OnceLock::new();
    if setting == AUTO {
        SYSTEM.get_or_init(|| supported(sys_locale::get_locale().as_deref()))
    } else {
        setting
    }
}

/// The closest language to a system locale such as `fr-CH`, English when there is none.
fn supported(locale: Option<&str>) -> &'static str {
    let base = locale
        .and_then(|l| l.split(['-', '_', '.']).next())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let wanted = match base.as_str() {
        "fil" => "tl",
        "in" => "id",
        other => other,
    };
    SOURCES
        .iter()
        .find(|(code, _, _)| *code == wanted)
        .map_or("en", |&(code, _, _)| code)
}

type Table = HashMap<String, String>;

fn tables() -> &'static HashMap<&'static str, Table> {
    static TABLES: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        SOURCES
            .iter()
            .map(|&(lang, _, text)| (lang, toml::from_str(text).unwrap_or_default()))
            .collect()
    })
}

type Strings = HashMap<&'static str, &'static str>;

/// Each language laid over English, built once.
fn merged() -> &'static HashMap<&'static str, Strings> {
    static MERGED: OnceLock<HashMap<&'static str, Strings>> = OnceLock::new();
    MERGED.get_or_init(|| {
        let tables = tables();
        tables
            .iter()
            .map(|(&lang, table)| {
                let strings = tables
                    .get("en")
                    .into_iter()
                    .chain([table])
                    .flatten()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                (lang, strings)
            })
            .collect()
    })
}

/// All strings of a language, with English filling the gaps.
pub fn get_translations(lang: &str) -> &'static Strings {
    static EMPTY: OnceLock<Strings> = OnceLock::new();
    merged()
        .get(resolve(lang))
        .or_else(|| merged().get("en"))
        .unwrap_or_else(|| EMPTY.get_or_init(Strings::new))
}

pub fn tr(lang: &str, key: &str) -> String {
    get_translations(lang)
        .get(key)
        .copied()
        .unwrap_or(key)
        .to_string()
}

/// Every language as `(code, label)`, sorted by English name.
pub fn languages() -> Vec<(&'static str, String)> {
    let mut sources = SOURCES.to_vec();
    sources.sort_by_key(|&(_, english, _)| english);
    sources
        .into_iter()
        .map(|(code, english, _)| {
            let native = get_translations(code).get("lang_name").copied();
            (code, label(native.unwrap_or(english), english))
        })
        .collect()
}

/// The English name, followed by the native one when they differ.
fn label(native: &str, english: &str) -> String {
    if native == english {
        native.to_string()
    } else {
        format!("{english} ({native})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn languages_are_sorted_by_english_name() {
        let codes: Vec<_> = languages().into_iter().map(|(code, _)| code).collect();
        assert_eq!(codes.len(), SOURCES.len());
        assert_eq!(codes.first(), Some(&"am"));
        assert_eq!(codes.last(), Some(&"vi"));
    }

    #[test]
    fn the_system_locale_maps_to_a_language() {
        assert_eq!(supported(Some("fr-CH")), "fr");
        assert_eq!(supported(Some("fil_PH.UTF-8")), "tl");
        assert_eq!(supported(Some("xx")), "en");
        assert_eq!(supported(None), "en");
    }

    #[test]
    fn labels_add_the_english_name_only_when_it_differs() {
        assert_eq!(label("日本語", "Japanese"), "Japanese (日本語)");
        assert_eq!(label("Hausa", "Hausa"), "Hausa");
    }

    #[test]
    fn every_language_has_the_same_keys() {
        let keys = |lang: &str| -> BTreeSet<&String> {
            tables()
                .get(lang)
                .map(|t| t.keys().collect())
                .unwrap_or_default()
        };
        assert!(!keys("en").is_empty());
        for (lang, _, _) in SOURCES {
            assert_eq!(keys(lang), keys("en"), "{lang}");
        }
    }
}

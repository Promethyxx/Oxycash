// oxycash-rs - layout.rs
// A profile is a folder: one file per shared list, and one folder per year holding its months.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::config::{Config, backup_dir, base_dir, keep_unreadable};
use crate::crypt;
use crate::model::{AppData, MONTHS};
use crate::webdav::log_dav;
use crate::years::{self, BASE_YEAR, ProfileBundle};

/// The files of a document, named relative to the profile folder.
pub type Files = BTreeMap<String, String>;

pub const FOLDER: &str = "profiles";
const CONFIG: &str = "config.json";

/// File name and key in the budget. These belong to every year.
const SHARED: [(&str, &str); 5] = [
    (CONFIG, "categories"),
    ("dettes.json", "dettes"),
    ("epargne.json", "epargne"),
    ("rabais.json", "rebates"),
    ("projection.json", "viabilite"),
];

fn expenses_name(year: i16) -> String {
    format!("{year}/frais.json")
}

fn month_name(year: i16, index: usize) -> String {
    format!("{year}/{:02}.json", index + 1)
}

/// Every file a document can be made of.
pub fn names(doc: &str) -> Vec<String> {
    let (_, year) = years::split_doc(doc);
    let shared = SHARED
        .iter()
        .filter(|_| year == BASE_YEAR)
        .map(|(name, _)| name.to_string());
    shared
        .chain(std::iter::once(expenses_name(year)))
        .chain((0..MONTHS.len()).map(|i| month_name(year, i)))
        .collect()
}

pub fn split(doc: &str, json: &str) -> Option<Files> {
    let (_, year) = years::split_doc(doc);
    let data = serde_json::to_value(AppData::from_json(json).ok()?).ok()?;
    let mut files = Files::new();
    let mut add = |name: String, value: &Value| {
        files.insert(name, serde_json::to_string_pretty(value).ok()?);
        Some(())
    };
    if year == BASE_YEAR {
        for (name, key) in SHARED {
            // An empty list is written too, so that a removal reaches the other devices
            let value = data.get(key).cloned().unwrap_or_else(|| json!([]));
            if name == CONFIG {
                add(name.to_string(), &json!({ key: value }))?;
            } else {
                add(name.to_string(), &value)?;
            }
        }
    }
    if let Some(expenses) = data.get("frais") {
        add(expenses_name(year), expenses)?;
    }
    for (i, key) in MONTHS.iter().enumerate() {
        if let Some(month) = data.get("months").and_then(|months| months.get(key)) {
            add(month_name(year, i), month)?;
        }
    }
    Some(files)
}

/// `None` when there is nothing, or when a file cannot be understood.
pub fn join(doc: &str, files: &Files) -> Option<String> {
    let (_, year) = years::split_doc(doc);
    let parse = |name: &str| -> Option<Option<Value>> {
        match files.get(name) {
            Some(text) => serde_json::from_str(text).ok().map(Some),
            None => Some(None),
        }
    };
    if names(doc).iter().all(|name| !files.contains_key(name)) {
        return None;
    }
    let mut data = Map::new();
    if year == BASE_YEAR {
        for (name, key) in SHARED {
            let Some(mut value) = parse(name)? else {
                continue;
            };
            if name == CONFIG {
                value = value.get_mut(key).map(Value::take).unwrap_or(json!([]));
            }
            data.insert(key.to_string(), value);
        }
    }
    if let Some(expenses) = parse(&expenses_name(year))? {
        data.insert("frais".to_string(), expenses);
    }
    let mut months = Map::new();
    for (i, key) in MONTHS.iter().enumerate() {
        if let Some(month) = parse(&month_name(year, i))? {
            months.insert(key.to_string(), month);
        }
    }
    data.insert("months".to_string(), Value::Object(months));
    let data: AppData = serde_json::from_value(Value::Object(data)).ok()?;
    Some(data.to_json())
}

pub fn profile_dir(cfg: &Config, slug: &str) -> PathBuf {
    base_dir(cfg).join(FOLDER).join(slug)
}

fn doc_dir(cfg: &Config, doc: &str) -> PathBuf {
    profile_dir(cfg, years::split_doc(doc).0)
}

pub fn exists(cfg: &Config, doc: &str) -> bool {
    let dir = doc_dir(cfg, doc);
    names(doc).iter().any(|name| dir.join(name).is_file())
}

/// The local copy of a document. A damaged file is kept aside and left out.
pub fn read(cfg: &Config, doc: &str) -> Option<String> {
    let dir = doc_dir(cfg, doc);
    let mut files = Files::new();
    for name in names(doc) {
        let path = dir.join(&name);
        if !path.is_file() {
            continue;
        }
        let parsed = crypt::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                serde_json::from_str::<Value>(&text)
                    .map(|_| text)
                    .map_err(|e| e.to_string())
            });
        match parsed {
            Ok(text) => {
                files.insert(name, text);
            }
            Err(e) => {
                log_dav(cfg, &format!("load: '{doc}/{name}' unreadable: {e}"));
                keep_unreadable(cfg, &path);
            }
        }
    }
    join(doc, &files)
}

/// Only the files that changed are written.
pub fn write(cfg: &Config, doc: &str, json: &str) -> io::Result<()> {
    let files = split(doc, json)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a budget"))?;
    let dir = doc_dir(cfg, doc);
    for (name, text) in files {
        let path = dir.join(name);
        if crypt::read(&path).is_ok_and(|old| old == text) {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crypt::write(&path, &text)?;
    }
    Ok(())
}

pub fn remove(cfg: &Config, doc: &str) -> io::Result<()> {
    let dir = doc_dir(cfg, doc);
    for name in names(doc) {
        let path = dir.join(name);
        if path.is_file() {
            std::fs::remove_file(path)?;
        }
    }
    // Both only succeed once empty
    let _ = std::fs::remove_dir(dir.join(years::split_doc(doc).1.to_string()));
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

/// Split the single files of earlier versions. The originals are moved to the backups.
pub fn migrate(cfg: &Config) {
    for profile in &cfg.profiles {
        for year in years::all() {
            let doc = years::doc(&profile.slug, year);
            let old = base_dir(cfg).join(format!("oxycash_{doc}.json"));
            if !old.is_file() || exists(cfg, &doc) {
                continue;
            }
            let kept = backup_dir(cfg).join(format!("oxycash_{doc}_v1.json"));
            let moved = crypt::read(&old)
                .and_then(|text| write(cfg, &doc, &text))
                .and_then(|()| std::fs::create_dir_all(backup_dir(cfg)))
                .and_then(|()| std::fs::rename(&old, &kept));
            if let Err(e) = moved {
                log_dav(cfg, &format!("migrate '{doc}' failed: {e}"));
                keep_unreadable(cfg, &old);
            }
        }
    }
}

/// Write a profile as a folder, unencrypted like every export.
pub fn export(dir: &Path, bundle: &ProfileBundle) -> io::Result<()> {
    let mut base = bundle.shared.clone();
    if let Some(year) = bundle.years.get(&BASE_YEAR) {
        base.set_year_part(year.clone());
    }
    let others = bundle
        .years
        .iter()
        .filter(|(year, _)| **year != BASE_YEAR)
        .map(|(year, data)| (*year, data));
    for (year, data) in std::iter::once((BASE_YEAR, &base)).chain(others) {
        let doc = years::doc("export", year);
        let mut files = split(&doc, &data.to_json())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a budget"))?;
        // A base year that was not asked for only carries the shared lists
        if year == BASE_YEAR && !bundle.years.contains_key(&BASE_YEAR) {
            files.retain(|name, _| !name.contains('/'));
        }
        if let Some(config) = files.get_mut(CONFIG) {
            let mut value: Value = serde_json::from_str(config)?;
            value["name"] = json!(bundle.name);
            *config = serde_json::to_string_pretty(&value)?;
        }
        for (name, text) in files {
            let path = dir.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)?;
        }
    }
    Ok(())
}

/// True when the picked file is the entry point of a profile folder.
pub fn is_folder_entry(path: &Path, content: &str) -> bool {
    path.file_name().is_some_and(|name| name == CONFIG)
        && serde_json::from_str::<Value>(content)
            .is_ok_and(|v| v.get("categories").is_some() && v.get("profiles").is_none())
}

fn read_files(dir: &Path, doc: &str) -> io::Result<Files> {
    let mut files = Files::new();
    for name in names(doc) {
        let path = dir.join(&name);
        if path.is_file() {
            files.insert(name, crypt::read(&path)?);
        }
    }
    Ok(files)
}

/// Read a profile folder, as exported or as found on the server.
pub fn import(dir: &Path) -> io::Result<ProfileBundle> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "not a profile folder");
    let name = serde_json::from_str::<Value>(&crypt::read(&dir.join(CONFIG))?)?
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| Some(dir.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let mut shared = AppData::new_empty();
    let mut content = BTreeMap::new();
    for year in years::all() {
        let doc = years::doc("import", year);
        let files = read_files(dir, &doc)?;
        if files.is_empty() {
            continue;
        }
        let data = join(&doc, &files)
            .and_then(|json| AppData::from_json(&json).ok())
            .ok_or_else(invalid)?;
        if files.keys().any(|name| name.contains('/')) {
            content.insert(year, data.year_part());
        }
        if year == BASE_YEAR {
            shared = data;
            shared.set_year_part(AppData::default());
        }
    }
    Ok(ProfileBundle {
        name,
        shared,
        years: content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Line;

    fn budget() -> AppData {
        let mut data = AppData::new_empty();
        data.categories.push("home".into());
        let month = data.months.entry("FEB".into()).or_default();
        month.fixed.push(Line::new("rent"));
        data
    }

    /// The months are not written in a fixed order.
    fn value(json: Option<String>) -> Option<Value> {
        serde_json::from_str(&json?).ok()
    }

    #[test]
    fn a_document_survives_being_split() {
        for doc in ["home", "home-2027"] {
            let mut data = budget();
            if doc != "home" {
                data.categories.clear();
            }
            let files = split(doc, &data.to_json()).unwrap_or_default();
            assert!(files.keys().all(|name| names(doc).contains(name)));
            assert_eq!(value(join(doc, &files)), value(Some(data.to_json())));
        }
        assert!(names("home").contains(&"2026/02.json".to_string()));
        assert!(!names("home-2027").contains(&CONFIG.to_string()));
        assert_eq!(join("home", &Files::new()), None);
    }

    #[test]
    fn a_damaged_part_refuses_the_whole() {
        let mut files = split("home", &budget().to_json()).unwrap_or_default();
        files.insert("2026/02.json".into(), "{\"na".into());
        assert_eq!(join("home", &files), None);
    }

    #[test]
    fn an_old_file_is_split_and_kept() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            ..Config::default()
        };
        let old = budget().to_json();
        std::fs::write(dir.join("oxycash_default.json"), &old)?;
        migrate(&cfg);
        assert_eq!(value(read(&cfg, "default")), value(Some(old.clone())));
        assert_eq!(
            std::fs::read_to_string(dir.join("backup/oxycash_default_v1.json"))?,
            old
        );
        assert!(!dir.join("oxycash_default.json").exists());
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn an_exported_folder_comes_back() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = budget();
        let mut shared = data.clone();
        shared.set_year_part(AppData::default());
        let bundle = ProfileBundle {
            name: "Home".into(),
            shared,
            years: BTreeMap::from([(2027, data.year_part())]),
        };
        export(&dir, &bundle)?;
        assert!(!dir.join("2026").exists());
        let back = import(&dir)?;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(back.name, "Home");
        assert_eq!(back.shared.categories, ["home"]);
        assert_eq!(back.years.keys().collect::<Vec<_>>(), [&2027]);
        Ok(())
    }
}

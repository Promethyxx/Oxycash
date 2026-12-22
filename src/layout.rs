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
#[cfg(not(target_os = "android"))]
use crate::years::ProfileBundle;
use crate::years::{self, BASE_YEAR};

/// The files of a document, named relative to the profile folder.
pub type Files = BTreeMap<String, String>;

pub const FOLDER: &str = "profiles";
const CONFIG: &str = "config.json";
const MONTHLY: &str = "months.json";

/// File name and key in the budget. These belong to every year.
const SHARED: [(&str, &str); 4] = [
    ("dettes.json", "dettes"),
    ("epargne.json", "epargne"),
    ("holdings.json", "holdings"),
    ("membres.json", "members"),
];

/// The same for the files found in the folder of each year.
const YEARLY: [(&str, &str); 3] = [
    ("frais.json", "frais"),
    ("rabais.json", "rebates"),
    ("projection.json", "viabilite"),
];

pub fn months_name(doc: &str) -> String {
    format!("{}/{MONTHLY}", years::split_doc(doc).1)
}

/// The one file per month of earlier versions.
fn old_month_name(year: i16, index: usize) -> String {
    format!("{year}/{:02}.json", index + 1)
}

pub fn old_names(doc: &str) -> Vec<String> {
    let (_, year) = years::split_doc(doc);
    (0..MONTHS.len()).map(|i| old_month_name(year, i)).collect()
}

/// Every file a document can be made of.
pub fn names(doc: &str) -> Vec<String> {
    let (_, year) = years::split_doc(doc);
    let shared = std::iter::once(CONFIG)
        .chain(SHARED.iter().map(|(name, _)| *name))
        .filter(|_| year == BASE_YEAR)
        .map(str::to_string);
    shared
        .chain(YEARLY.iter().map(|(name, _)| format!("{year}/{name}")))
        .chain(std::iter::once(months_name(doc)))
        .collect()
}

/// The name of the profile, kept at the root of its folder.
pub fn set_name(files: &mut Files, name: &str) {
    let Some(config) = files.get_mut(CONFIG) else {
        return;
    };
    if let Ok(mut value) = serde_json::from_str::<Value>(config)
        && let Ok(text) = {
            value["name"] = json!(name);
            serde_json::to_string_pretty(&value)
        }
    {
        *config = text;
    }
}

/// The name shown for the profile a document belongs to.
pub fn profile_name<'a>(cfg: &'a Config, doc: &'a str) -> &'a str {
    let (slug, _) = years::split_doc(doc);
    cfg.profiles
        .iter()
        .find(|p| p.slug == slug)
        .map_or(slug, |p| p.name.as_str())
}

pub fn split(doc: &str, json: &str) -> Option<Files> {
    let (_, year) = years::split_doc(doc);
    let data = serde_json::to_value(AppData::from_json(json).ok()?).ok()?;
    let mut files = Files::new();
    let mut add = |name: String, value: &Value| {
        files.insert(name, serde_json::to_string_pretty(value).ok()?);
        Some(())
    };
    // An empty list is written too, so that a removal reaches the other devices
    let value = |key: &str| data.get(key).cloned().unwrap_or_else(|| json!([]));
    if year == BASE_YEAR {
        let (slug, _) = years::split_doc(doc);
        let mut config = json!({ "name": slug, "categories": value("categories") });
        for key in [
            "categories_seeded",
            "vat_rates",
            "books",
            "tabs",
            "mode",
            "tutorial",
        ] {
            if let Some(value) = data.get(key) {
                config[key] = value.clone();
            }
        }
        add(CONFIG.to_string(), &config)?;
        for (name, key) in SHARED {
            add(name.to_string(), &value(key))?;
        }
    }
    for (name, key) in YEARLY {
        add(format!("{year}/{name}"), &value(key))?;
    }
    let months: Map<String, Value> = MONTHS
        .iter()
        .filter_map(|key| Some((key.to_string(), data.get("months")?.get(key)?.clone())))
        .collect();
    add(months_name(doc), &Value::Object(months))?;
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
    let known = names(doc).into_iter().chain(old_names(doc));
    if known.into_iter().all(|name| !files.contains_key(&name)) {
        return None;
    }
    let mut data = Map::new();
    if year == BASE_YEAR {
        if let Some(mut config) = parse(CONFIG)? {
            for key in [
                "categories",
                "categories_seeded",
                "vat_rates",
                "books",
                "tabs",
                "mode",
                "tutorial",
            ] {
                if let Some(value) = config.get_mut(key).map(Value::take) {
                    data.insert(key.to_string(), value);
                }
            }
        }
        for (name, key) in SHARED {
            if let Some(value) = parse(name)? {
                data.insert(key.to_string(), value);
            }
        }
    }
    for (name, key) in YEARLY {
        if let Some(value) = parse(&format!("{year}/{name}"))? {
            data.insert(key.to_string(), value);
        }
    }
    let months = match parse(&months_name(doc))? {
        Some(months) => months,
        None => {
            let mut months = Map::new();
            for (key, name) in MONTHS.iter().zip(old_names(doc)) {
                if let Some(month) = parse(&name)? {
                    months.insert(key.to_string(), month);
                }
            }
            Value::Object(months)
        }
    };
    data.insert("months".to_string(), months);
    let data: AppData = serde_json::from_value(Value::Object(data)).ok()?;
    Some(data.to_json())
}

pub fn profile_dir(cfg: &Config, slug: &str) -> PathBuf {
    base_dir(cfg).join(FOLDER).join(slug)
}

fn doc_dir(cfg: &Config, doc: &str) -> PathBuf {
    profile_dir(cfg, years::split_doc(doc).0)
}

/// The files to read from a folder: the monthly ones only while they are not merged.
fn names_in(dir: &Path, doc: &str) -> Vec<String> {
    let mut all = names(doc);
    if !dir.join(months_name(doc)).is_file() {
        all.extend(old_names(doc));
    }
    all
}

pub fn exists(cfg: &Config, doc: &str) -> bool {
    let dir = doc_dir(cfg, doc);
    names_in(&dir, doc)
        .iter()
        .any(|name| dir.join(name).is_file())
}

/// The local copy of a document. A damaged file is kept aside and left out.
pub fn read(cfg: &Config, doc: &str) -> Option<String> {
    // Files that cannot be opened yet are not damaged ones
    if crypt::keyless(years::split_doc(doc).0) {
        return None;
    }
    let dir = doc_dir(cfg, doc);
    let mut files = Files::new();
    for name in names_in(&dir, doc) {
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
    let mut files = split(doc, json)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a budget"))?;
    set_name(&mut files, profile_name(cfg, doc));
    let dir = doc_dir(cfg, doc);
    for (name, text) in files {
        let path = dir.join(name);
        if crypt::read(&path).is_ok_and(|old| old == text) {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crypt::write(years::split_doc(doc).0, &path, &text)?;
    }
    Ok(())
}

pub fn remove(cfg: &Config, doc: &str) -> io::Result<()> {
    let dir = doc_dir(cfg, doc);
    for name in names(doc).into_iter().chain(old_names(doc)) {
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

/// Gather the monthly files of earlier versions. The originals are left in place.
fn merge_months(cfg: &Config, doc: &str) {
    let dir = doc_dir(cfg, doc);
    if dir.join(months_name(doc)).is_file() || !old_names(doc).iter().any(|n| dir.join(n).is_file())
    {
        return;
    }
    // A damaged month would be missing from the merged file
    let readable = read_files(&dir, doc).is_ok_and(|files| join(doc, &files).is_some());
    if readable
        && let Some(json) = read(cfg, doc)
        && let Err(e) = write(cfg, doc, &json)
    {
        log_dav(cfg, &format!("merge months of '{doc}' failed: {e}"));
    }
}

/// Split the single files of earlier versions. The originals are moved to the backups.
pub fn migrate(cfg: &Config) {
    for profile in cfg.profiles.iter().filter(|p| !crypt::keyless(&p.slug)) {
        for year in years::all() {
            let doc = years::doc(&profile.slug, year);
            crate::shared::adopt_base(cfg, &doc);
            merge_months(cfg, &doc);
        }
        // The rebates and the projection of earlier versions applied to every year
        let base = base_dir(cfg).join(format!("oxycash_{}.json", profile.slug));
        let base = crypt::read(&base)
            .ok()
            .or_else(|| read(cfg, &profile.slug))
            .and_then(|text| AppData::from_json(&text).ok());
        for year in years::all() {
            let doc = years::doc(&profile.slug, year);
            let old = base_dir(cfg).join(format!("oxycash_{doc}.json"));
            if !old.is_file() || exists(cfg, &doc) {
                continue;
            }
            let kept = backup_dir(cfg).join(format!("oxycash_{doc}_v1.json"));
            let moved = crypt::read(&old)
                .and_then(|mut text| {
                    if year != BASE_YEAR
                        && let Some(base) = &base
                    {
                        let mut data = AppData::from_json(&text)?;
                        data.inherit_yearly(base);
                        text = data.to_json();
                    }
                    write(cfg, &doc, &text)
                })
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
#[cfg(test)]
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
        set_name(&mut files, &bundle.name);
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
#[cfg(not(target_os = "android"))]
pub fn is_folder_entry(path: &Path, content: &str) -> bool {
    path.file_name().is_some_and(|name| name == CONFIG)
        && serde_json::from_str::<Value>(content)
            .is_ok_and(|v| v.get("name").is_some() && v.get("profiles").is_none())
}

#[cfg(not(target_os = "android"))]
pub fn is_profile_folder(dir: &Path) -> bool {
    let entry = dir.join(CONFIG);
    crypt::read(&entry).is_ok_and(|content| is_folder_entry(&entry, &content))
}

fn read_files(dir: &Path, doc: &str) -> io::Result<Files> {
    let mut files = Files::new();
    for name in names_in(dir, doc) {
        let path = dir.join(&name);
        if path.is_file() {
            files.insert(name, crypt::read(&path)?);
        }
    }
    Ok(files)
}

/// Read a profile folder, as exported or as found on the server.
#[cfg(not(target_os = "android"))]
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

/// Read the folder of one year on its own.
#[cfg(not(target_os = "android"))]
pub fn import_year_folder(dir: &Path) -> io::Result<AppData> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "not a year folder");
    let year = BASE_YEAR + 1;
    let doc = years::doc("import", year);
    let prefix = format!("{year}/");
    let mut files = Files::new();
    let mut months = false;
    let mut wanted = names(&doc);
    if !dir.join(MONTHLY).is_file() {
        wanted.extend(old_names(&doc));
    }
    for name in wanted {
        let Some(short) = name.strip_prefix(&prefix) else {
            continue;
        };
        let path = dir.join(short);
        if path.is_file() {
            months |= YEARLY.iter().all(|(yearly, _)| *yearly != short);
            files.insert(name.clone(), crypt::read(&path)?);
        }
    }
    if !months {
        return Err(invalid());
    }
    join(&doc, &files)
        .and_then(|json| AppData::from_json(&json).ok())
        .ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Line;

    fn budget() -> AppData {
        let mut data = AppData::new_empty();
        data.categories.push("home".into());
        data.holdings.push(crate::model::Holding {
            id: "h1".into(),
            asset: "XAU".into(),
            amount: 2.5,
        });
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
                data.holdings.clear();
            } else {
                data.books.fiscal_start = 8;
                data.members.push(crate::model::Member {
                    name: "Anne".into(),
                    ..Default::default()
                });
            }
            let files = split(doc, &data.to_json()).unwrap_or_default();
            assert!(files.keys().all(|name| names(doc).contains(name)));
            assert_eq!(value(join(doc, &files)), value(Some(data.to_json())));
        }
        assert!(names("home").contains(&"2026/months.json".to_string()));
        assert_eq!(names("home").len(), 9);
        assert!(names("home").contains(&"membres.json".to_string()));
        assert!(names("home").contains(&"holdings.json".to_string()));
        assert_eq!(names("home-2027").len(), 4);
        assert!(!names("home-2027").contains(&CONFIG.to_string()));
        assert!(names("home-2027").contains(&"2027/rabais.json".to_string()));
        assert_eq!(join("home", &Files::new()), None);
    }

    #[test]
    fn the_tabs_of_a_profile_survive_being_split() {
        let mut data = budget();
        data.tabs = Some(crate::model::Tabs {
            charts: false,
            ..Default::default()
        });
        data.tutorial = Some(false);
        let files = split("home", &data.to_json()).unwrap_or_default();
        let back = join("home", &files).and_then(|json| AppData::from_json(&json).ok());
        assert_eq!(back.as_ref().and_then(|d| d.tabs.clone()), data.tabs);
        assert_eq!(back.and_then(|d| d.tutorial), Some(false));
    }

    #[test]
    fn the_mode_of_a_profile_survives_being_split() {
        let mut data = budget();
        data.mode = Some(crate::model::Mode::Accounting);
        let files = split("home", &data.to_json()).unwrap_or_default();
        let back = join("home", &files).and_then(|json| AppData::from_json(&json).ok());
        assert_eq!(back.map(|d| d.mode()), Some(crate::model::Mode::Accounting));
    }

    #[test]
    fn a_damaged_part_refuses_the_whole() {
        let mut files = split("home", &budget().to_json()).unwrap_or_default();
        files.insert("2026/months.json".into(), "{\"na".into());
        assert_eq!(join("home", &files), None);
    }

    #[test]
    fn monthly_files_are_gathered_and_kept() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-months-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            ..Config::default()
        };
        let year = profile_dir(&cfg, "default").join("2026");
        std::fs::create_dir_all(&year)?;
        let month = json!(budget().months["FEB"]).to_string();
        std::fs::write(year.join("02.json"), month)?;
        merge_months(&cfg, "default");
        assert!(year.join("months.json").is_file());
        assert!(year.join("02.json").is_file());
        std::fs::remove_file(year.join("02.json"))?;
        let json = read(&cfg, "default").unwrap_or_default();
        let data = AppData::from_json(&json)?;
        assert_eq!(data.months["FEB"].fixed.len(), 1);
        std::fs::remove_dir_all(dir)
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
        assert!(is_profile_folder(&dir));
        assert!(!is_profile_folder(&dir.join("2027")));
        assert!(!dir.join("2026").exists());
        assert!(dir.join("2027/rabais.json").is_file());
        assert!(dir.join("2027/projection.json").is_file());
        let year = import_year_folder(&dir.join("2027"))?;
        assert_eq!(year.months["FEB"].fixed.len(), 1);
        assert!(import_year_folder(&dir).is_err());
        let back = import(&dir)?;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(back.name, "Home");
        assert_eq!(back.shared.categories, ["home"]);
        assert_eq!(back.years.keys().collect::<Vec<_>>(), [&2027]);
        Ok(())
    }
}

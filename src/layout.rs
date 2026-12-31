// oxycash-rs - layout.rs
// A profile is a folder: its settings, one file for the shared lists and one per year.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::cloud::webdav::log_dav;
use crate::model::{AppData, MONTHS};
use crate::security::crypt;
use crate::settings::{Config, backup_dir, base_dir, keep_unreadable};
use crate::shared::BASE_FILE;
#[cfg(not(target_os = "android"))]
use crate::years::ProfileBundle;
use crate::years::{self, BASE_YEAR};

/// The files of a document, named relative to the profile folder.
pub type Files = BTreeMap<String, String>;

pub const FOLDER: &str = "profiles";
/// Written in every file. Raise it when an older version would lose what a newer one writes.
const FORMAT: u64 = 1;
const CONFIG: &str = "config.json";
const MONTHLY: &str = "months.json";

pub const SHARED_FILE: &str = "shared.json";

/// Keys of the budget kept in the shared file, as they belong to every year.
const SHARED: [&str; 4] = ["dettes", "epargne", "holdings", "members"];

/// Earlier versions had one file for each of them.
const OLD_SHARED: [(&str, &str); 4] = [
    ("dettes.json", "dettes"),
    ("epargne.json", "epargne"),
    ("holdings.json", "holdings"),
    ("membres.json", "members"),
];

/// Keys of the budget kept in the file of each year, next to the months.
const YEARLY: [&str; 3] = ["frais", "rebates", "viabilite"];

/// Earlier versions had a folder per year, with these files next to the months.
const OLD_YEARLY: [(&str, &str); 3] = [
    ("frais.json", "frais"),
    ("rabais.json", "rebates"),
    ("projection.json", "viabilite"),
];

pub fn year_name(doc: &str) -> String {
    format!("{}.json", years::split_doc(doc).1)
}

/// Where earlier versions kept what is now in the shared file and the year file.
pub fn old_names(doc: &str) -> Vec<String> {
    let (_, year) = years::split_doc(doc);
    let months = std::iter::once(MONTHLY.to_string())
        .chain(OLD_YEARLY.iter().map(|(name, _)| name.to_string()))
        .chain((1..=MONTHS.len()).map(|month| format!("{month:02}.json")))
        .map(|name| format!("{year}/{name}"));
    OLD_SHARED
        .iter()
        .map(|(name, _)| name.to_string())
        .filter(|_| year == BASE_YEAR)
        .chain(months)
        .collect()
}

/// Every file a document can be made of.
pub fn names(doc: &str) -> Vec<String> {
    let (_, year) = years::split_doc(doc);
    [CONFIG, SHARED_FILE]
        .into_iter()
        .filter(|_| year == BASE_YEAR)
        .map(str::to_string)
        .chain(std::iter::once(year_name(doc)))
        .collect()
}

/// True when one of the files that replaced the earlier ones is not there.
pub fn incomplete(doc: &str, has: impl Fn(&str) -> bool) -> bool {
    names(doc).iter().any(|name| name != CONFIG && !has(name))
}

/// Gather the files of an earlier version into those in `missing`. What they
/// hold replaces what `files` had there. `None` when one cannot be understood.
pub fn gather(doc: &str, files: &mut Files, missing: &[String]) -> Option<()> {
    let (_, year) = years::split_doc(doc);
    if missing.iter().any(|name| name == SHARED_FILE) {
        let mut shared = object(files, SHARED_FILE)?;
        let mut found = false;
        for (name, key) in OLD_SHARED {
            if let Some(value) = part(files, name)? {
                shared.insert(key.to_string(), value);
                found = true;
            }
        }
        if found {
            let text = serde_json::to_string_pretty(&shared).ok()?;
            files.insert(SHARED_FILE.to_string(), text);
        }
    }
    let name = year_name(doc);
    if !missing.contains(&name) {
        return Some(());
    }
    let old = |file: &str| format!("{year}/{file}");
    let mut gathered = object(files, &name)?;
    let mut found = false;
    for (file, key) in OLD_YEARLY {
        if let Some(value) = part(files, &old(file))? {
            gathered.insert(key.to_string(), value);
            found = true;
        }
    }
    if let Some(months) = part(files, &old(MONTHLY))? {
        gathered.insert("months".to_string(), months);
        found = true;
    } else {
        let mut months = Map::new();
        for (index, key) in MONTHS.iter().enumerate() {
            if let Some(month) = part(files, &old(&format!("{:02}.json", index + 1)))? {
                months.insert(key.to_string(), month);
            }
        }
        if !months.is_empty() {
            gathered.insert("months".to_string(), Value::Object(months));
            found = true;
        }
    }
    if found {
        files.insert(name, serde_json::to_string_pretty(&gathered).ok()?);
    }
    Some(())
}

/// `Some(None)` when the file is not there, `None` when it cannot be understood.
fn part(files: &Files, name: &str) -> Option<Option<Value>> {
    match files.get(name) {
        Some(text) => serde_json::from_str(text).ok().map(Some),
        None => Some(None),
    }
}

/// The content of a file made of several keys, empty when it is not there.
fn object(files: &Files, name: &str) -> Option<Map<String, Value>> {
    match files.get(name) {
        Some(text) => serde_json::from_str(text).ok(),
        None => Some(Map::new()),
    }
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
        let mut config =
            json!({ "format": FORMAT, "name": slug, "categories": value("categories") });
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
        let mut shared: Map<String, Value> = SHARED
            .iter()
            .map(|key| (key.to_string(), value(key)))
            .collect();
        shared.insert("format".to_string(), json!(FORMAT));
        add(SHARED_FILE.to_string(), &Value::Object(shared))?;
    }
    let months: Map<String, Value> = MONTHS
        .iter()
        .filter_map(|key| Some((key.to_string(), data.get("months")?.get(key)?.clone())))
        .collect();
    let mut yearly = Map::new();
    yearly.insert("format".to_string(), json!(FORMAT));
    yearly.insert("months".to_string(), Value::Object(months));
    for key in YEARLY {
        yearly.insert(key.to_string(), value(key));
    }
    add(year_name(doc), &Value::Object(yearly))?;
    Some(files)
}

/// True when a later version wrote the file, in a way this one would damage.
pub fn is_newer(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| value.get("format")?.as_u64())
        .is_some_and(|format| format > FORMAT)
}

/// `None` when there is nothing, or when a file cannot be understood.
pub fn join(doc: &str, files: &Files) -> Option<String> {
    let (_, year) = years::split_doc(doc);
    let known = names(doc).into_iter().chain(old_names(doc));
    if known.into_iter().all(|name| !files.contains_key(&name))
        || files.values().any(|text| is_newer(text))
    {
        return None;
    }
    let mut complete = files.clone();
    let missing: Vec<String> = names(doc)
        .into_iter()
        .filter(|name| !files.contains_key(name))
        .collect();
    gather(doc, &mut complete, &missing)?;
    let mut data = Map::new();
    if year == BASE_YEAR {
        if let Some(mut config) = part(&complete, CONFIG)? {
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
        let mut shared = object(&complete, SHARED_FILE)?;
        for key in SHARED {
            if let Some(value) = shared.remove(key) {
                data.insert(key.to_string(), value);
            }
        }
    }
    let mut yearly = object(&complete, &year_name(doc))?;
    for key in YEARLY {
        if let Some(value) = yearly.remove(key) {
            data.insert(key.to_string(), value);
        }
    }
    let months = yearly.remove("months").unwrap_or_else(|| json!({}));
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

/// The files to read from a folder: the old ones only while a new one is missing.
fn names_in(dir: &Path, doc: &str) -> Vec<String> {
    let mut all = names(doc);
    if incomplete(doc, |name| dir.join(name).is_file()) {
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

/// The local copy of a document. `None` when there is none or when one of its files
/// cannot be understood, which is then copied aside.
pub fn read(cfg: &Config, doc: &str) -> Option<String> {
    // Files that cannot be opened yet are not damaged ones
    if crypt::keyless(years::split_doc(doc).0) {
        return None;
    }
    match load(cfg, doc) {
        Ok(json) => json,
        Err((path, e)) => {
            log_dav(cfg, &format!("load: '{}' unreadable: {e}", path.display()));
            if path.is_file() && !made_by_newer(&path) {
                keep_unreadable(cfg, &path);
            }
            None
        }
    }
}

/// The file that keeps a document from being read, if any.
pub fn damaged(cfg: &Config, doc: &str) -> Option<PathBuf> {
    if crypt::keyless(years::split_doc(doc).0) {
        return None;
    }
    load(cfg, doc).err().map(|(path, _)| path)
}

pub fn made_by_newer(path: &Path) -> bool {
    crypt::read(path).is_ok_and(|text| is_newer(&text))
}

/// The first file gone from a document that had been written.
pub fn missing(cfg: &Config, doc: &str) -> Option<PathBuf> {
    let dir = doc_dir(cfg, doc);
    let there = |name: &String| dir.join(name).is_file();
    if old_names(doc).iter().any(there) {
        return None;
    }
    let gone = names(doc).into_iter().find(|name| !there(name))?;
    // A year that was never written misses its only file, unless it was synchronised
    let written =
        names(doc).iter().any(there) || crate::shared::sync_dir(cfg, doc).join(BASE_FILE).is_file();
    written.then(|| dir.join(gone))
}

/// A document is read whole or not at all: a part left out would pass for a removal.
fn load(cfg: &Config, doc: &str) -> Result<Option<String>, (PathBuf, String)> {
    let dir = doc_dir(cfg, doc);
    let mut files = Files::new();
    for name in names_in(&dir, doc) {
        let path = dir.join(&name);
        if !path.is_file() {
            continue;
        }
        let text = crypt::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| match serde_json::from_str::<Value>(&text) {
                Ok(_) if is_newer(&text) => Err("made by a newer version".into()),
                Ok(value) if name == CONFIG && !value.is_object() => Err("not an object".into()),
                Ok(_) => Ok(text),
                Err(e) => Err(e.to_string()),
            })
            .map_err(|e| (path.clone(), e))?;
        files.insert(name, text);
    }
    if files.is_empty() {
        return Ok(None);
    }
    // With a server, the missing part comes back from it
    if cfg.targets(years::split_doc(doc).0).is_empty()
        && let Some(path) = missing(cfg, doc)
    {
        return Err((path, "missing".to_string()));
    }
    match join(doc, &files) {
        Some(json) => Ok(Some(json)),
        None => Err((
            dir.join(culprit(doc, &files)),
            "unexpected content".to_string(),
        )),
    }
}

/// The first file that cannot be understood on its own.
fn culprit(doc: &str, files: &Files) -> String {
    files
        .iter()
        .find(|(name, text)| {
            let alone = Files::from([((*name).clone(), (*text).clone())]);
            join(doc, &alone).is_none()
        })
        .map_or_else(|| year_name(doc), |(name, _)| name.clone())
}

/// Only the files that changed are written.
pub fn write(cfg: &Config, doc: &str, json: &str) -> io::Result<()> {
    let mut files = split(doc, json)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a budget"))?;
    set_name(&mut files, profile_name(cfg, doc));
    if let Some(path) = damaged(cfg, doc) {
        let text = format!("{} is unreadable and is left as it is", path.display());
        return Err(io::Error::new(io::ErrorKind::InvalidData, text));
    }
    store(cfg, doc, files)
}

/// Put a backup in place of a damaged document, keeping a copy of what was there.
pub fn restore(cfg: &Config, doc: &str, json: &str) -> io::Result<()> {
    let mut files = split(doc, json)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a budget"))?;
    set_name(&mut files, profile_name(cfg, doc));
    let dir = doc_dir(cfg, doc);
    for path in names(doc).iter().map(|name| dir.join(name)) {
        if path.is_file() {
            keep_unreadable(cfg, &path);
        }
    }
    store(cfg, doc, files)
}

fn store(cfg: &Config, doc: &str, files: Files) -> io::Result<()> {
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

/// Write the files of this version from those of an earlier one, left in place.
fn upgrade(cfg: &Config, doc: &str) {
    let dir = doc_dir(cfg, doc);
    if !incomplete(doc, |name| dir.join(name).is_file())
        || !old_names(doc).iter().any(|n| dir.join(n).is_file())
    {
        return;
    }
    // A damaged part would be missing from the new file
    let readable = read_files(&dir, doc).is_ok_and(|files| join(doc, &files).is_some());
    if readable
        && let Some(json) = read(cfg, doc)
        && let Err(e) = write(cfg, doc, &json)
    {
        log_dav(cfg, &format!("upgrade of '{doc}' failed: {e}"));
    }
}

/// Split the single files of earlier versions. The originals are moved to the backups.
pub fn migrate(cfg: &Config) {
    // Moving the sync files does not need the key of a protected profile
    for profile in &cfg.profiles {
        for year in years::all() {
            crate::shared::adopt_base(cfg, &years::doc(&profile.slug, year));
        }
    }
    for profile in cfg.profiles.iter().filter(|p| !crypt::keyless(&p.slug)) {
        for year in years::all() {
            let doc = years::doc(&profile.slug, year);
            upgrade(cfg, &doc);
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
            files.remove(&year_name(&doc));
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
        let old = old_names(&doc);
        if files
            .keys()
            .any(|name| *name == year_name(&doc) || name.contains('/') && old.contains(name))
        {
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
    let merged = dir.join(MONTHLY).is_file();
    for name in old_names(&doc) {
        let Some(short) = name.strip_prefix(&prefix) else {
            continue;
        };
        let yearly = OLD_YEARLY.iter().any(|(file, _)| *file == short);
        if merged && !yearly && short != MONTHLY {
            continue;
        }
        let path = dir.join(short);
        if path.is_file() {
            months |= !yearly;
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
        assert!(names("home").contains(&"2026.json".to_string()));
        assert_eq!(names("home"), ["config.json", "shared.json", "2026.json"]);
        assert_eq!(names("home-2027"), ["2027.json"]);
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
        files.insert("2026.json".into(), "{\"na".into());
        assert_eq!(join("home", &files), None);
    }

    #[test]
    fn a_year_folder_is_gathered_and_kept() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-months-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            ..Config::default()
        };
        let profile = profile_dir(&cfg, "default");
        let year = profile.join("2026");
        std::fs::create_dir_all(&year)?;
        let month = json!(budget().months["FEB"]).to_string();
        std::fs::write(year.join("02.json"), month)?;
        let rebates = r#"[]"#;
        std::fs::write(year.join("rabais.json"), rebates)?;
        upgrade(&cfg, "default");
        assert!(profile.join("2026.json").is_file());
        assert!(year.join("02.json").is_file());
        std::fs::remove_file(year.join("02.json"))?;
        let json = read(&cfg, "default").unwrap_or_default();
        let data = AppData::from_json(&json)?;
        assert_eq!(data.months["FEB"].fixed.len(), 1);
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn the_four_files_of_a_year_become_one() {
        let month = json!(budget().months["FEB"]);
        let months = json!({ "FEB": month }).to_string();
        let mut files = Files::from([
            ("2027/months.json".to_string(), months),
            ("2027/rabais.json".to_string(), "[]".to_string()),
        ]);
        assert_eq!(
            gather("home-2027", &mut files, &names("home-2027")),
            Some(())
        );
        assert!(files.contains_key("2027.json"));
        let data = join("home-2027", &files).and_then(|json| AppData::from_json(&json).ok());
        assert_eq!(data.map(|d| d.months["FEB"].fixed.len()), Some(1));
        files.remove("2027.json");
        files.insert("2027/months.json".into(), "{\"na".into());
        assert_eq!(join("home-2027", &files), None);
    }

    #[test]
    fn the_folder_of_the_previous_version_is_converted() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-previous-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            ..Config::default()
        };
        let data = budget();
        let new = split("default", &data.to_json()).unwrap_or_default();
        let profile = profile_dir(&cfg, "default");
        let year = profile.join("2026");
        std::fs::create_dir_all(&year)?;
        let shared = object(&new, SHARED_FILE).unwrap_or_default();
        for (name, key) in OLD_SHARED {
            std::fs::write(profile.join(name), json!(shared[key]).to_string())?;
        }
        let yearly = object(&new, "2026.json").unwrap_or_default();
        for (name, key) in OLD_YEARLY {
            std::fs::write(year.join(name), json!(yearly[key]).to_string())?;
        }
        std::fs::write(year.join(MONTHLY), json!(yearly["months"]).to_string())?;
        std::fs::write(profile.join(CONFIG), &new[CONFIG])?;
        std::fs::write(year.join("last_sync.json"), "1\n{}")?;
        std::fs::write(year.join("seen_abc.json"), "{}")?;
        migrate(&cfg);
        assert!(profile.join(SHARED_FILE).is_file());
        assert!(profile.join("2026.json").is_file());
        assert!(dir.join("sync/default/2026/last_sync.json").is_file());
        assert!(!year.join("last_sync.json").exists());
        assert!(!year.join("seen_abc.json").exists());
        // The old files can be removed by hand
        for (name, _) in OLD_SHARED {
            std::fs::remove_file(profile.join(name))?;
        }
        std::fs::remove_dir_all(&year)?;
        let back = read(&cfg, "default");
        std::fs::remove_dir_all(dir)?;
        assert_eq!(value(back), value(Some(data.to_json())));
        Ok(())
    }

    #[test]
    fn the_four_shared_files_become_one() {
        let data = budget();
        let mut files = split("home", &data.to_json()).unwrap_or_default();
        let shared = object(&files, SHARED_FILE).unwrap_or_default();
        files.remove(SHARED_FILE);
        for (name, key) in OLD_SHARED {
            files.insert(name.to_string(), json!(shared[key]).to_string());
        }
        assert_eq!(value(join("home", &files)), value(Some(data.to_json())));
        files.insert("dettes.json".into(), "{\"na".into());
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
        assert!(is_profile_folder(&dir));
        assert!(!is_profile_folder(&dir.join("2027")));
        assert!(!dir.join("2026.json").exists());
        assert!(dir.join("2027.json").is_file());
        let folder = dir.join("2027");
        std::fs::create_dir_all(&folder)?;
        let months = json!({ "FEB": data.months["FEB"] }).to_string();
        std::fs::write(folder.join(MONTHLY), months)?;
        let year = import_year_folder(&folder)?;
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

// oxycash-rs - layout.rs
// A profile is a folder: its settings, one file for the shared lists and one per year.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::model::{AppData, MONTHS};
use crate::security::crypt;
use crate::settings::log_dav;
use crate::settings::{Config, backup_dir, base_dir, keep_unreadable};
use crate::years::{self, BASE_YEAR};

#[cfg(any(test, not(target_os = "android")))]
mod copy;
mod import;
mod reference;
pub use copy::copy_data_files;
#[cfg(test)]
pub use import::export;
#[cfg(not(target_os = "android"))]
pub use import::import;
#[cfg(not(target_os = "android"))]
pub use import::import_year_folder;
#[cfg(not(target_os = "android"))]
pub use import::is_folder_entry;
#[cfg(not(target_os = "android"))]
pub use import::is_profile_folder;
pub use reference::{
    BASE_FILE, SEEN_FILE, adopt_base, base_file, forget_seen, move_file, sync_dir, sync_root,
};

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
    let written = names(doc).iter().any(there) || sync_dir(cfg, doc).join(BASE_FILE).is_file();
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
            adopt_base(cfg, &years::doc(&profile.slug, year));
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

#[cfg(test)]
mod tests;

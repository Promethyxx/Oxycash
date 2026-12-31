use super::{CONFIG, Files, MONTHLY, OLD_YEARLY, join, old_names, read_files, year_name};
#[cfg(test)]
use super::{set_name, split};
use crate::model::AppData;
use crate::security::crypt;
#[cfg(not(target_os = "android"))]
use crate::years::ProfileBundle;
use crate::years::{self, BASE_YEAR};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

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

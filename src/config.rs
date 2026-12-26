// oxycash-rs - config.rs
// Profile & Config structs, file-system paths, config I/O, local backup, slugify.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::crypt;
use crate::model::Tabs;
use crate::profiles::ProfileEntry;
use crate::remote::Target;
use crate::secrets;

// ── Profile ───────────────────────────────────────────────────────────────────
// A profile is just a named data slot. DAV credentials are global (in Config).

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub slug: String,
    #[serde(default)]
    pub updated: u64,
}

impl Profile {
    pub fn default_profile() -> Self {
        Self {
            name: "Default".into(),
            slug: "default".into(),
            updated: 0,
        }
    }
}

// ── Config ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub removed: Vec<ProfileEntry>,
    #[serde(default = "default_slug")]
    pub active: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default)]
    pub font_scale: i32,
    // Year shown, each one having its own months
    #[serde(default = "default_year")]
    pub year: i16,
    #[serde(default = "default_currency")]
    pub currency: String,
    /// Day of the calendar month on which a budget month opens
    #[serde(default = "default_month_start")]
    pub month_start: u8,
    /// The columns chosen for the statements of each bank
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub import_columns: std::collections::BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub data_dir: String,
    #[serde(default = "default_true")]
    pub backup_local: bool,
    #[serde(default = "default_true")]
    pub backup_webdav: bool,
    // WebDAV1 — global, shared by all profiles
    #[serde(default)]
    pub dav_url: String,
    #[serde(default)]
    pub dav_user: String,
    #[serde(default)]
    pub dav_pass: String,
    // WebDAV2 — optional secondary, global
    #[serde(default)]
    pub dav2_url: String,
    #[serde(default)]
    pub dav2_user: String,
    #[serde(default)]
    pub dav2_pass: String,
    #[serde(default)]
    pub dav2_enabled: bool,
    // Replaces WebDAV1 as the main service when set
    #[serde(default)]
    pub dropbox_token: String,
    // Replaces WebDAV1 as the main service when set, unless Dropbox is
    #[serde(default)]
    pub onedrive_token: String,
    // Replaces WebDAV1 as the main service when set, unless Dropbox or OneDrive is
    #[serde(default)]
    pub google_token: String,
    // Where the main service keeps `oxycash`, empty for its root
    #[serde(default)]
    pub folder: String,
    #[serde(default = "default_true")]
    pub show_debts: bool,
    #[serde(default = "default_true")]
    pub show_savings: bool,
    #[serde(default = "default_true")]
    pub show_expenses: bool,
    #[serde(default = "default_true", rename = "show_viability")]
    pub show_projection: bool,
    #[serde(default = "default_true")]
    pub show_rebates: bool,
    #[serde(default = "default_true")]
    pub show_categories: bool,
    #[serde(default = "default_true")]
    pub show_charts: bool,
    // How long before its due date a payment is announced
    #[serde(default = "default_reminder_days")]
    pub reminder_days: u32,
    #[serde(default = "default_true")]
    pub notify_enabled: bool,
    // Hour of the day the reminder is shown at
    #[serde(default = "default_reminder_hour")]
    pub reminder_hour: u32,
    /// The password of each protected profile, by slug. Kept on this device only.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub locks: std::collections::BTreeMap<String, ProfileLock>,
    // The password of the whole application in earlier versions, handed to every profile
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub master_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub master_key: String,
    /// Passphrase of each profile whose cloud files are encrypted
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sync_phrases: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileLock {
    /// PHC string of the password
    #[serde(default)]
    pub hash: String,
    /// Key of the encrypted files, wrapped by the password. Empty before the first unlock
    /// of a password set before the files were encrypted.
    #[serde(default)]
    pub key: String,
}

pub const DAV_FOLDER: &str = "oxycash";
/// The name used before 3.0.0, renamed on first use.
const OLD_DAV_FOLDER: &str = "oxycash_config";

/// A relative path without empty, `.` or `..` parts.
pub fn clean_folder(input: &str) -> String {
    input
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .collect::<Vec<_>>()
        .join("/")
}

/// The folders a WebDAV address already points into, inside the account.
fn url_folders(url: &str) -> Vec<String> {
    let url = url.trim();
    let url = if url.contains("://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    let Ok(url) = url::Url::parse(&url) else {
        return Vec::new();
    };
    let mut parts: Vec<String> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .map(|part| {
            let pair = format!("k={}", part.replace('+', "%2B").replace('&', "%26"));
            url::form_urlencoded::parse(pair.as_bytes())
                .next()
                .map_or_else(String::new, |(_, value)| value.into_owned())
        })
        .collect();
    // Nextcloud: what precedes the account is not a folder of the user
    if let Some(at) = parts.windows(2).position(|p| p == ["dav", "files"]) {
        parts.drain(..parts.len().min(at + 3));
    }
    parts
}

/// The chosen folder, left empty when the address already leads there.
pub fn folder_within(url: &str, chosen: &str) -> String {
    let folder = clean_folder(chosen);
    let mut parts: Vec<&str> = folder.split('/').collect();
    if matches!(parts.last(), Some(&DAV_FOLDER | &OLD_DAV_FOLDER)) {
        parts.pop();
    }
    let base = url_folders(url);
    let repeated = !parts.is_empty()
        && base.len() >= parts.len()
        && base[base.len() - parts.len()..] == parts[..];
    if repeated { String::new() } else { folder }
}

/// Where the data goes, as shown in the settings. A folder `in_use` is shown as
/// it is, any other as saving it would leave it.
pub fn cloud_path(url: &str, folder: &str, in_use: bool) -> String {
    let folder = if in_use {
        folder.to_string()
    } else {
        folder_within(url, folder)
    };
    let mut parts = url_folders(url);
    parts.push(data_folder(&folder));
    parts.join("/")
}

/// `oxycash` inside the chosen folder.
fn data_folder(chosen: &str) -> String {
    let folder = clean_folder(chosen);
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    if matches!(parts.last(), Some(&DAV_FOLDER | &OLD_DAV_FOLDER)) {
        parts.pop();
    }
    parts.push(DAV_FOLDER);
    parts.join("/")
}

/// Where a data folder was before 3.0.0.
pub fn old_folder(folder: &str) -> String {
    folder.strip_suffix(DAV_FOLDER).map_or_else(
        || folder.to_string(),
        |parent| format!("{parent}{OLD_DAV_FOLDER}"),
    )
}

fn default_slug() -> String {
    "default".into()
}
fn default_lang() -> String {
    crate::i18n::AUTO.into()
}
fn default_year() -> i16 {
    crate::years::BASE_YEAR
}
fn default_month_start() -> u8 {
    25
}

fn default_currency() -> String {
    "CHF".into()
}
fn default_true() -> bool {
    true
}
fn default_reminder_days() -> u32 {
    7
}
fn default_reminder_hour() -> u32 {
    9
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profiles: vec![Profile::default_profile()],
            removed: Vec::new(),
            active: "default".into(),
            lang: default_lang(),
            font_scale: 0,
            year: default_year(),
            currency: "CHF".into(),
            month_start: default_month_start(),
            import_columns: Default::default(),
            data_dir: String::new(),
            backup_local: true,
            backup_webdav: true,
            dav_url: String::new(),
            dav_user: String::new(),
            dav_pass: String::new(),
            dav2_url: String::new(),
            dav2_user: String::new(),
            dav2_pass: String::new(),
            dav2_enabled: false,
            dropbox_token: String::new(),
            onedrive_token: String::new(),
            google_token: String::new(),
            folder: String::new(),
            show_debts: true,
            show_savings: true,
            show_expenses: true,
            show_projection: true,
            show_rebates: true,
            show_categories: true,
            show_charts: true,
            reminder_days: default_reminder_days(),
            notify_enabled: true,
            reminder_hour: default_reminder_hour(),
            locks: Default::default(),
            master_hash: String::new(),
            master_key: String::new(),
            sync_phrases: Default::default(),
        }
    }
}

impl Config {
    /// Whether the profile asks for a password.
    pub fn has_password(&self, slug: &str) -> bool {
        self.locks.contains_key(slug)
    }

    /// Give every profile the password that used to protect the whole application.
    fn share_master_password(&mut self) {
        let lock = ProfileLock {
            hash: std::mem::take(&mut self.master_hash),
            key: std::mem::take(&mut self.master_key),
        };
        if lock == ProfileLock::default() {
            return;
        }
        for profile in &self.profiles {
            self.locks
                .entry(profile.slug.clone())
                .or_insert_with(|| lock.clone());
        }
    }

    /// The tabs shown before they became a setting of each profile.
    pub fn legacy_tabs(&self) -> Tabs {
        Tabs {
            debts: self.show_debts,
            savings: self.show_savings,
            expenses: self.show_expenses,
            projection: self.show_projection,
            rebates: self.show_rebates,
            rates: true,
            categories: self.show_categories,
            charts: self.show_charts,
            exercise: true,
            invoices: false,
            journal: false,
        }
    }

    pub fn has_dav(&self) -> bool {
        !self.dav_url.trim().is_empty()
            && !self.dav_user.trim().is_empty()
            && !self.dav_pass.trim().is_empty()
    }

    pub fn has_dav2(&self) -> bool {
        self.dav2_enabled
            && !self.dav2_url.trim().is_empty()
            && !self.dav2_user.trim().is_empty()
            && !self.dav2_pass.trim().is_empty()
    }

    pub fn has_dropbox(&self) -> bool {
        !self.dropbox_token.is_empty()
    }

    pub fn has_onedrive(&self) -> bool {
        !self.onedrive_token.is_empty()
    }

    pub fn has_google(&self) -> bool {
        !self.google_token.is_empty()
    }

    /// Where a profile is synchronised: the main service first, then WebDAV 2.
    pub fn targets(&self, slug: &str) -> Vec<Target> {
        let mut targets = Vec::new();
        if self.has_dropbox() {
            targets.push(Target::Dropbox {
                token: self.dropbox_token.clone(),
                slug: slug.to_string(),
                folder: data_folder(&self.folder),
            });
        } else if self.has_onedrive() {
            targets.push(Target::OneDrive {
                token: self.onedrive_token.clone(),
                slug: slug.to_string(),
                folder: data_folder(&self.folder),
            });
        } else if self.has_google() {
            targets.push(Target::Google {
                token: self.google_token.clone(),
                slug: slug.to_string(),
                folder: data_folder(&self.folder),
            });
        } else if self.has_dav() {
            targets.push(Target::Dav(self.dav_profile(slug)));
        }
        if self.has_dav2() {
            targets.push(Target::Dav(self.dav2_profile(slug)));
        }
        targets
    }

    /// Build a Profile-shaped struct for dav functions that expect credentials + slug.
    pub fn dav_profile(&self, slug: &str) -> DavProfile {
        DavProfile {
            slug: slug.to_string(),
            folder: data_folder(&self.folder),
            dav_url: self.dav_url.clone(),
            dav_user: self.dav_user.clone(),
            dav_pass: self.dav_pass.clone(),
        }
    }

    pub fn dav2_profile(&self, slug: &str) -> DavProfile {
        DavProfile {
            slug: slug.to_string(),
            folder: DAV_FOLDER.into(),
            dav_url: self.dav2_url.clone(),
            dav_user: self.dav2_user.clone(),
            dav_pass: self.dav2_pass.clone(),
        }
    }
}

/// Lightweight credential+slug bundle used by webdav functions.
/// Replaces the old per-profile DAV fields.
#[derive(Debug, Clone)]
pub struct DavProfile {
    pub slug: String,
    pub folder: String,
    pub dav_url: String,
    pub dav_user: String,
    pub dav_pass: String,
}

impl DavProfile {
    #[allow(dead_code)]
    pub fn has_dav(&self) -> bool {
        !self.dav_url.trim().is_empty()
            && !self.dav_user.trim().is_empty()
            && !self.dav_pass.trim().is_empty()
    }
}

// ── Android data-dir override ─────────────────────────────────────────────────

#[cfg(target_os = "android")]
static ANDROID_DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn set_android_data_dir(path: PathBuf) {
    let _ = ANDROID_DATA_DIR.set(path);
}

#[cfg(target_os = "android")]
pub fn app_dir() -> PathBuf {
    ANDROID_DATA_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."))
}

// ── Paths ─────────────────────────────────────────────────────────────────────

const CONFIG_FILE: &str = "settings.json";
/// The name of the settings in earlier versions.
const OLD_CONFIG_FILE: &str = "config.json";

#[cfg(not(target_os = "android"))]
fn has_config(dir: &std::path::Path) -> bool {
    dir.join(CONFIG_FILE).exists() || dir.join(OLD_CONFIG_FILE).exists()
}

/// The settings of `dir`, renamed if they still have their old name.
fn adopt_config(dir: &std::path::Path) -> PathBuf {
    let (old, new) = (dir.join(OLD_CONFIG_FILE), dir.join(CONFIG_FILE));
    if !new.exists() && old.exists() && std::fs::rename(&old, &new).is_err() {
        old
    } else {
        new
    }
}

/// `Documents/oxycash` on Windows and Linux, or where earlier versions kept the
/// data when there is no usable documents folder.
/// macOS: `oxycash` next to the executable when it is writable, otherwise the
/// user's data directory.
#[cfg(not(target_os = "android"))]
pub fn app_dir() -> PathBuf {
    #[cfg(test)]
    {
        let dir = std::env::temp_dir().join(format!(
            "oxycash_test_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }
    #[cfg(not(test))]
    app_dir_once()
}

#[cfg(all(not(target_os = "android"), not(test)))]
fn app_dir_once() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if cfg!(feature = "screenshots") {
            let dir = std::env::temp_dir().join("oxycash_screenshots");
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            return dir;
        }
        let portable = std::env::current_exe()
            .ok()
            .filter(|exe| !in_app_bundle(exe))
            .and_then(|exe| {
                let parent = exe.parent()?;
                Some(renamed_folder(
                    parent.join(OLD_DAV_FOLDER),
                    parent.join(DAV_FOLDER),
                ))
            });
        let local = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("oxycash");
        if cfg!(target_os = "macos") {
            return portable.filter(|dir| is_writable(dir)).unwrap_or(local);
        }
        let old = portable.filter(|dir| has_config(dir)).unwrap_or(local);
        match dirs::document_dir() {
            Some(documents) => {
                // The Store package used a capital; only the case changes, which
                // the Windows file system accepts
                if cfg!(windows) {
                    let _ = std::fs::rename(documents.join("Oxycash"), documents.join(DAV_FOLDER));
                }
                move_to_documents(&old, documents.join(DAV_FOLDER))
            }
            None => old,
        }
    })
    .clone()
}

/// Give a data folder its new name, and stay in the old one if that cannot be done.
#[cfg(not(target_os = "android"))]
fn renamed_folder(old: PathBuf, new: PathBuf) -> PathBuf {
    let pending = has_config(&old) && !has_config(&new);
    if pending && std::fs::rename(&old, &new).is_err() {
        old
    } else {
        new
    }
}

/// Copy once what earlier versions kept in `old`, and stay there if that cannot be done.
#[cfg(not(target_os = "android"))]
fn move_to_documents(old: &std::path::Path, new: PathBuf) -> PathBuf {
    let moved = has_config(&new)
        || (is_writable(&new) && (!has_config(old) || copy_folder(old, &new).is_ok()));
    if moved { new } else { old.to_path_buf() }
}

/// The configuration goes last: its presence marks a complete copy.
#[cfg(not(target_os = "android"))]
fn copy_folder(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if entry.file_name() != CONFIG_FILE && entry.file_name() != OLD_CONFIG_FILE {
            std::fs::copy(entry.path(), target)?;
        }
    }
    for name in [OLD_CONFIG_FILE, CONFIG_FILE] {
        let config = from.join(name);
        if config.exists() {
            std::fs::copy(config, to.join(name))?;
        }
    }
    Ok(())
}

/// A macOS bundle is replaced by each update and removed with the app.
#[cfg(not(target_os = "android"))]
fn in_app_bundle(exe: &std::path::Path) -> bool {
    exe.ancestors()
        .any(|p| p.extension().is_some_and(|e| e == "app"))
}

#[cfg(not(target_os = "android"))]
fn is_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".write_test");
    let ok = std::fs::create_dir_all(dir).is_ok() && std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

pub fn base_dir(cfg: &Config) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let _ = cfg;
        app_dir()
    }
    #[cfg(not(target_os = "android"))]
    {
        if !cfg.data_dir.trim().is_empty() {
            return PathBuf::from(cfg.data_dir.trim());
        }
        app_dir()
    }
}

pub fn backup_dir(cfg: &Config) -> PathBuf {
    base_dir(cfg).join("backup")
}

pub fn default_conf_file() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        ANDROID_DATA_DIR
            .get()
            .map_or_else(|| PathBuf::from(CONFIG_FILE), |dir| adopt_config(dir))
    }
    #[cfg(not(target_os = "android"))]
    {
        adopt_config(&app_dir())
    }
}

pub fn dav_filename(slug: &str) -> String {
    format!("oxycash_{}.json", slug)
}
pub fn dav_marker_filename(slug: &str) -> String {
    format!("oxycash_{}.sync.json", slug)
}

// ── Config I/O ────────────────────────────────────────────────────────────────

/// Copy a file that can no longer be parsed, so that it is never silently overwritten.
pub fn keep_unreadable(cfg: &Config, path: &std::path::Path) {
    if already_kept(path) {
        return;
    }
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".corrupt-{}", ts_filename()));
    if let Err(e) = std::fs::copy(path, &name) {
        crate::webdav::log_dav(cfg, &format!("keep {:?} failed: {}", path, e));
    }
}

/// Whether a copy with the same content is already next to the file.
fn already_kept(path: &std::path::Path) -> bool {
    let (Some(dir), Some(name), Ok(content)) =
        (path.parent(), path.file_name(), std::fs::read(path))
    else {
        return false;
    };
    let prefix = format!("{}.corrupt-", name.to_string_lossy());
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix)
                && std::fs::read(entry.path()).is_ok_and(|kept| kept == content)
        })
    })
}

/// Read passwords from the vault, and move any still written in the config file into it.
fn unlock_passwords(cfg: &mut Config) {
    let legacy = !cfg.dav_pass.is_empty()
        || !cfg.dav2_pass.is_empty()
        || !cfg.dropbox_token.is_empty()
        || !cfg.onedrive_token.is_empty()
        || !cfg.google_token.is_empty();
    let log = cfg.clone();
    for (account, password) in [
        (secrets::DAV, &mut cfg.dav_pass),
        (secrets::DAV2, &mut cfg.dav2_pass),
        (secrets::DROPBOX, &mut cfg.dropbox_token),
        (secrets::ONEDRIVE, &mut cfg.onedrive_token),
        (secrets::GOOGLE, &mut cfg.google_token),
    ] {
        if !password.is_empty() {
            continue;
        }
        match secrets::load(account) {
            Ok(found) => *password = found.unwrap_or_default(),
            Err(e) => crate::webdav::log_dav(&log, &format!("vault: read {account} failed: {e}")),
        }
    }
    for profile in &cfg.profiles {
        let account = secrets::sync_account(&profile.slug);
        if !cfg.sync_phrases.contains_key(&profile.slug) {
            match secrets::load(&account) {
                Ok(Some(phrase)) => {
                    cfg.sync_phrases.insert(profile.slug.clone(), phrase);
                }
                Ok(None) => {}
                Err(e) => {
                    crate::webdav::log_dav(&log, &format!("vault: read {account} failed: {e}"))
                }
            }
        }
    }
    for (slug, phrase) in &cfg.sync_phrases {
        crate::seal::set(slug, Some(phrase));
    }
    if legacy {
        save_config(cfg);
    }
}

static VAULT_REFUSED: AtomicBool = AtomicBool::new(false);

/// True when the last save had to leave a password unencrypted in the config file.
pub fn vault_refused() -> bool {
    VAULT_REFUSED.load(Ordering::Relaxed)
}

/// The config as written to disk. A password stays in it only if the vault refused it.
fn lock_passwords(cfg: &Config) -> Config {
    let mut stored = cfg.clone();
    // OneDrive replaces its token as it is used: the latest one is the one to keep
    stored.onedrive_token = crate::oauth::latest(&stored.onedrive_token);
    let mut refused = false;
    for (account, password) in [
        (secrets::DAV, &mut stored.dav_pass),
        (secrets::DAV2, &mut stored.dav2_pass),
        (secrets::DROPBOX, &mut stored.dropbox_token),
        (secrets::ONEDRIVE, &mut stored.onedrive_token),
        (secrets::GOOGLE, &mut stored.google_token),
    ] {
        if password.is_empty() {
            continue;
        }
        match secrets::save(account, password) {
            Ok(()) => password.clear(),
            Err(e) => {
                crate::webdav::log_dav(cfg, &format!("vault: save {account} failed: {e}"));
                refused = true;
            }
        }
    }
    stored.sync_phrases.retain(|slug, phrase| {
        let account = secrets::sync_account(slug);
        secrets::save(&account, phrase)
            .inspect_err(|e| {
                crate::webdav::log_dav(cfg, &format!("vault: save {account} failed: {e}"));
                refused = true;
            })
            .is_err()
    });
    VAULT_REFUSED.store(refused, Ordering::Relaxed);
    stored
}

fn read_config(path: &std::path::Path) -> Config {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Config::default();
    };
    match serde_json::from_str::<Config>(&text) {
        Ok(mut cfg) => {
            if cfg.profiles.is_empty() {
                cfg.profiles.push(Profile::default_profile());
                cfg.active = "default".into();
            }
            cfg.share_master_password();
            unlock_passwords(&mut cfg);
            cfg
        }
        Err(e) => {
            let cfg = Config::default();
            crate::webdav::log_dav(&cfg, &format!("config unreadable: {e}"));
            keep_unreadable(&cfg, path);
            cfg
        }
    }
}

pub fn load_config() -> Config {
    read_config(&default_conf_file())
}

/// Copy the profile files that the new folder does not have yet.
pub fn copy_data_files(
    slugs: &[String],
    from: &std::path::Path,
    to: &std::path::Path,
) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for slug in slugs {
        let folder = std::path::Path::new(crate::layout::FOLDER).join(slug);
        let source = from.join(&folder);
        if source.is_dir() {
            copy_missing(&source, &to.join(folder))?;
        }
    }
    Ok(())
}

fn copy_missing(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_missing(&entry.path(), &target)?;
        // A reference copy only holds for the folder it was made in
        } else if !target.exists() && entry.file_name() != crate::shared::BASE_FILE {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn create_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn save_config(cfg: &Config) {
    if let Err(e) = write_config(&default_conf_file(), cfg) {
        crate::webdav::log_dav(cfg, &format!("config not saved: {e}"));
    }
}

fn write_config(path: &std::path::Path, cfg: &Config) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let json = serde_json::to_string_pretty(&lock_passwords(cfg))?;
    crypt::replace(path, &json)
}

/// Set or remove the password of a profile. Nothing changes unless the config is written,
/// as files must never be encrypted with a key that is not on disk.
pub fn save_lock(cfg: &mut Config, slug: &str, lock: Option<ProfileLock>) -> std::io::Result<()> {
    write_lock(&default_conf_file(), cfg, slug, lock)
}

fn write_lock(
    path: &std::path::Path,
    cfg: &mut Config,
    slug: &str,
    lock: Option<ProfileLock>,
) -> std::io::Result<()> {
    let before = match lock {
        Some(lock) => cfg.locks.insert(slug.to_string(), lock),
        None => cfg.locks.remove(slug),
    };
    write_config(path, cfg).inspect_err(|_| {
        match before {
            Some(lock) => cfg.locks.insert(slug.to_string(), lock),
            None => cfg.locks.remove(slug),
        };
    })
}

pub fn slugify(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    s.trim_matches('_').to_string()
}

// ── Local backup ──────────────────────────────────────────────────────────────

fn ts_filename() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d_%H%M%S")
        .to_string()
}

const BACKUPS_KEPT: usize = 30;

fn is_backup_of(name: &str, doc: &str) -> bool {
    name.strip_prefix("oxycash_")
        .and_then(|rest| rest.strip_prefix(doc))
        .and_then(|rest| rest.strip_prefix('_'))
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|stamp| {
            stamp.len() == 17
                && stamp.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    10 => b == b'_',
                    _ => b.is_ascii_digit(),
                })
        })
}

pub fn excess_backups(mut names: Vec<String>, doc: &str) -> Vec<String> {
    names.retain(|name| is_backup_of(name, doc));
    names.sort();
    names.truncate(names.len().saturating_sub(BACKUPS_KEPT));
    names
}

fn prune_backups(cfg: &Config, dir: &std::path::Path, doc: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let names = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    for name in excess_backups(names, doc) {
        if let Err(e) = std::fs::remove_file(dir.join(&name)) {
            crate::webdav::log_dav(cfg, &format!("backup {name} not removed: {e}"));
        }
    }
}

/// The local backups of a document, newest first, each with the time it was made.
pub fn local_backups(cfg: &Config, doc: &str) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(backup_dir(cfg)) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            if !is_backup_of(&name, doc) {
                return None;
            }
            let stamp = name.strip_suffix(".json")?;
            let stamp = stamp.get(stamp.len() - 17..)?;
            let (day, time) = stamp.split_once('_')?;
            let when = format!("{day} {}:{}", time.get(..2)?, time.get(2..4)?);
            Some((backup_dir(cfg).join(name), when))
        })
        .collect();
    found.sort();
    found.reverse();
    found
}

pub fn backup_local(cfg: &Config, slug: &str, json: &str) {
    if !cfg.backup_local {
        return;
    }
    let dir = backup_dir(cfg);
    let _ = std::fs::create_dir_all(&dir);
    let fname = format!("oxycash_{}_{}.json", slug, ts_filename());
    let profile = crate::years::split_doc(slug).0;
    if let Err(e) = crypt::write(profile, &dir.join(&fname), json) {
        crate::webdav::log_dav(cfg, &format!("backup {fname} failed: {e}"));
    }
    prune_backups(cfg, &dir, slug);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_former_master_password_goes_to_every_profile() {
        let mut cfg = Config::default();
        cfg.profiles.push(Profile {
            name: "Ann".into(),
            slug: "ann".into(),
            updated: 0,
        });
        cfg.share_master_password();
        assert!(cfg.locks.is_empty());
        cfg.master_hash = "hash".into();
        cfg.master_key = "key".into();
        cfg.share_master_password();
        assert!(cfg.has_password("default") && cfg.has_password("ann"));
        assert_eq!(cfg.locks["ann"].key, "key");
        assert!(cfg.master_hash.is_empty() && cfg.master_key.is_empty());
    }

    #[test]
    fn only_the_thirty_newest_backups_of_a_document_are_kept() {
        let name = |doc: &str, day: u32| format!("oxycash_{doc}_2026-01-{day:02}_120000.json");
        let mut names: Vec<String> = (1..=31).rev().map(|day| name("peter", day)).collect();
        names.push(name("peter-2027", 1));
        names.push(name("peter_x", 1));
        names.push("oxycash_peter_v1.json".into());
        assert_eq!(excess_backups(names, "peter"), [name("peter", 1)]);
    }

    #[test]
    fn data_is_never_kept_inside_a_macos_bundle() {
        let inside = "/Applications/Oxycash.app/Contents/MacOS/Oxycash";
        assert!(in_app_bundle(inside.as_ref()));
        assert!(!in_app_bundle("/opt/oxycash/Oxycash".as_ref()));
        assert!(!in_app_bundle("C:/Apps/Oxycash.exe".as_ref()));
    }

    #[test]
    fn earlier_data_is_copied_once_to_the_new_folder() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("oxycash_move_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("backup"))?;
        std::fs::write(old.join(CONFIG_FILE), "config")?;
        std::fs::write(old.join("backup").join("a.json"), "a")?;

        assert_eq!(move_to_documents(&old, new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join(CONFIG_FILE))?, "config");
        assert_eq!(
            std::fs::read_to_string(new.join("backup").join("a.json"))?,
            "a"
        );

        std::fs::write(old.join(CONFIG_FILE), "stale")?;
        assert_eq!(move_to_documents(&old, new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join(CONFIG_FILE))?, "config");
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn the_old_settings_are_renamed() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash_settings_{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("config.json"), "kept")?;
        let path = adopt_config(&dir);
        assert_eq!(path, dir.join("settings.json"));
        assert_eq!(std::fs::read_to_string(path)?, "kept");
        assert!(!dir.join("config.json").exists());
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn passwords_are_not_written_to_the_config() {
        let cfg = Config {
            dav_pass: "s3cret".into(),
            ..Config::default()
        };
        let mut stored = lock_passwords(&cfg);
        assert!(stored.dav_pass.is_empty());
        unlock_passwords(&mut stored);
        assert_eq!(stored.dav_pass, "s3cret");
    }

    #[cfg(unix)]
    #[test]
    fn config_directories_are_private() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("oxycash-config-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("nested");
        create_private_dir(&nested)?;
        assert_eq!(
            std::fs::metadata(&nested)?.permissions().mode() & 0o777,
            0o700
        );
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o755))?;
        create_private_dir(&nested)?;
        assert_eq!(
            std::fs::metadata(&nested)?.permissions().mode() & 0o777,
            0o700
        );
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn data_files_follow_the_folder_without_overwriting() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("oxycash_dir_{}", std::process::id()));
        let (from, to) = (root.join("from"), root.join("to"));
        let (a, b) = ("profiles/a/2026/01.json", "profiles/b/config.json");
        std::fs::create_dir_all(from.join("profiles/a/2026"))?;
        std::fs::create_dir_all(from.join("profiles/b"))?;
        std::fs::create_dir_all(to.join("profiles/b"))?;
        std::fs::write(from.join(a), "old a")?;
        std::fs::write(from.join(b), "old b")?;
        std::fs::write(to.join(b), "kept")?;
        copy_data_files(&["a".into(), "b".into()], &from, &to)?;
        assert_eq!(std::fs::read_to_string(to.join(a))?, "old a");
        assert_eq!(std::fs::read_to_string(to.join(b))?, "kept");
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn folder_is_cleaned_and_only_moves_the_main_service() {
        assert_eq!(clean_folder(" /Apps\\ Budget/../x/ "), "Apps/Budget/x");
        let cfg = Config {
            folder: "Budget".into(),
            ..Config::default()
        };
        assert_eq!(cfg.dav_profile("a").folder, "Budget/oxycash");
        assert_eq!(data_folder("x/oxycash_config/"), "x/oxycash");
        assert_eq!(old_folder("x/oxycash"), "x/oxycash_config");
        assert_eq!(cfg.dav2_profile("a").folder, DAV_FOLDER);
        assert_eq!(Config::default().dav_profile("a").folder, DAV_FOLDER);
    }

    #[test]
    fn the_old_data_folder_is_renamed_once() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash_name_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (old, new) = (dir.join("oxycash_config"), dir.join("oxycash"));
        std::fs::create_dir_all(&old)?;
        std::fs::write(old.join("config.json"), "old")?;
        assert_eq!(renamed_folder(old.clone(), new.clone()), new);
        assert!(!old.exists());
        std::fs::create_dir_all(&old)?;
        std::fs::write(old.join("config.json"), "stale")?;
        assert_eq!(renamed_folder(old.clone(), new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join("config.json"))?, "old");
        assert!(old.exists());
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn a_folder_of_the_address_is_not_repeated() {
        let url = "https://x/remote.php/dav/files/me/My%20Money";
        assert_eq!(folder_within(url, "My Money"), "");
        assert_eq!(folder_within(url, "My Money/oxycash_config"), "");
        assert_eq!(folder_within(url, "Other"), "Other");
        assert_eq!(
            folder_within("https://x/remote.php/dav/files/me", "me"),
            "me"
        );
        assert_eq!(cloud_path(url, "My Money", false), "My Money/oxycash");
        assert_eq!(
            cloud_path(url, "My Money", true),
            "My Money/My Money/oxycash"
        );
        assert_eq!(cloud_path("", "", false), "oxycash");
    }

    #[test]
    fn keeps_a_copy_of_an_unreadable_config() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash_cfg_{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("config.json");
        std::fs::write(&path, "{broken")?;
        assert_eq!(read_config(&path).profiles.len(), 1);
        let kept = std::fs::read_dir(&dir)?
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(kept, 1);
        Ok(())
    }

    #[test]
    fn a_password_that_cannot_be_saved_is_not_set() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let blocker = dir.join("file");
        std::fs::write(&blocker, "")?;
        let lock = ProfileLock {
            hash: "hash".into(),
            key: "key".into(),
        };
        let mut cfg = Config::default();
        let unwritable = blocker.join("config.json");
        assert!(write_lock(&unwritable, &mut cfg, "default", Some(lock.clone())).is_err());
        assert!(cfg.locks.is_empty());
        write_lock(
            &dir.join("config.json"),
            &mut cfg,
            "default",
            Some(lock.clone()),
        )?;
        assert!(write_lock(&unwritable, &mut cfg, "default", None).is_err());
        assert_eq!(cfg.locks.get("default"), Some(&lock));
        Ok(())
    }
}

// oxycash-rs - storage.rs
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;

use crate::cloud::merge::Conflict;
use crate::cloud::sync;
use crate::cloud::webdav::{log_dav, make_client, now_ts};
use crate::layout;
use crate::model::{AppData, apply_recurring};
use crate::profiles::{ProfileEntry, ProfileSync, index_json, is_empty_data, merge, same_entries};
use crate::security::crypt;
use crate::security::secrets;
use crate::settings::copy_data_files;
use crate::settings::{
    Config, Profile, backup_dir, backup_local, base_dir, load_config, save_config, slugify,
};
use crate::settings::{clean_folder, folder_within};
use crate::shared::{self, SyncError, Synced};
use crate::years::{self, BASE_YEAR, ProfileBundle};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncStatus {
    Dav,
    DavError,
    Local,
    /// The last change is only in memory
    SaveFailed,
}

type Hook = Box<dyn Fn() + Send + Sync>;
static WRITE_FAILED: OnceLock<Hook> = OnceLock::new();

/// Called each time a change cannot be written to the disk.
pub fn on_write_failure(hook: impl Fn() + Send + Sync + 'static) {
    let _ = WRITE_FAILED.set(Box::new(hook));
}

fn write_failed() {
    if let Some(hook) = WRITE_FAILED.get() {
        hook();
    }
}

pub struct Storage {
    pub cfg: Config,
    pub data: AppData,
    pub dav_ok: bool,
    pub syncing: bool,
    pub load_seq: u64,
    pub sync_error: Option<SyncError>,
    /// Found by the last exchange of each document, waiting for a choice
    pub conflicts: std::collections::BTreeMap<String, Vec<Conflict>>,
    /// The unreadable file of the shown profile: nothing of it is written or synchronised
    pub damaged: Option<PathBuf>,
    /// What each save changed, as the budget before and after it
    pub history: Vec<(String, String)>,
}

pub enum Remote {
    Synced(Vec<Synced>),
    Failed(SyncError),
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProfileChange {
    None,
    List,
    Active,
}

/// Backup all profiles on exit — synchronous.
/// Shown documents use in-memory data; the others are read from their local file.
fn backup_on_exit(cfg: &Config, shown: &[(String, String)]) {
    let client = make_client().ok();

    // A protected profile that was not opened cannot be read
    for prof in cfg
        .profiles
        .iter()
        .filter(|p| !crypt::keyless(&p.slug) && damaged_file(cfg, &p.slug).is_none())
    {
        for doc in years::docs(cfg, &prof.slug) {
            // The shown documents come from memory, the others from their local file
            let json = match shown.iter().find(|(name, _)| *name == doc) {
                Some((_, json)) => json.clone(),
                None => match layout::read(cfg, &doc) {
                    Some(s) => s,
                    None => {
                        log_dav(cfg, &format!("backup_on_exit: read '{doc}' failed"));
                        continue;
                    }
                },
            };

            // Local backup
            backup_local(cfg, &doc, &json);

            // Remote backup
            if cfg.backup_webdav
                && let Some(c) = &client
            {
                for target in cfg.targets(&doc) {
                    if target.adopt(c, cfg).is_ok() {
                        target.backup(c, &json, cfg);
                    }
                }
            }
        }
    }
}

/// Merge the local profile list with the one on each server and publish the result.
pub fn sync_profiles(client: &reqwest::blocking::Client, cfg: &Config) -> Option<ProfileSync> {
    let servers: Vec<_> = cfg
        .targets(&cfg.active)
        .into_iter()
        .filter(|target| target.adopt(client, cfg).is_ok())
        .filter_map(|target| {
            target
                .read_index(client, cfg)
                .ok()
                .map(|index| (target, index))
        })
        .collect();
    if servers.is_empty() {
        return None;
    }

    let remote = servers
        .iter()
        .filter_map(|(_, index)| index.as_deref())
        .fold(Vec::new(), |acc, index| merge(&acc, index));

    // A default profile that cannot be read is not an unused one
    let unused = !crypt::keyless("default")
        && damaged_file(cfg, "default").is_none()
        && is_empty_data(&layout::read(cfg, "default").unwrap_or_default());
    let sync = ProfileSync::new(&cfg.entries(), &remote, unused);

    for (target, index) in &servers {
        if !index
            .as_deref()
            .is_some_and(|i| same_entries(i, &sync.entries))
        {
            target.write_index(client, &index_json(&sync.entries), cfg);
        }
    }
    Some(sync)
}

impl Storage {
    pub fn new() -> Self {
        let cfg = load_config();
        for slug in cfg.locks.keys() {
            crypt::protect(slug);
        }
        Self {
            cfg,
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        }
    }

    // ── Profile accessors ─────────────────────────────────────────────────────

    /// Load the local copy. The server version is fetched afterwards by `sync::refresh`.
    pub fn load(&mut self) {
        let slug = self.cfg.active.clone();
        self.load_seq += 1;
        self.dav_ok = false;
        self.damaged = None;
        self.history.clear();
        // Nothing is read, written or synchronised before the password is typed
        if crypt::locked(&slug) {
            self.syncing = false;
            self.data = AppData::new_empty();
            return;
        }
        layout::migrate(&self.cfg);
        self.forget_gutted(&slug);
        // Starting over, or without a part, would erase what cannot be read
        self.damaged = damaged_file(&self.cfg, &slug);
        if self.damaged.is_some() {
            self.syncing = false;
            self.data = AppData::new_empty();
            return;
        }
        self.syncing = !self.cfg.targets(&slug).is_empty();

        self.data = match self.read_doc(&slug) {
            Some(data) => data,
            None => self.create_profile_file(&slug),
        };
        let year = self.cfg.year;
        if year != BASE_YEAR {
            let content = self
                .read_doc(&years::doc(&slug, year))
                .unwrap_or_else(|| self.start_year(&slug, year));
            self.data.set_year_part(content);
        }
        if self.data.tabs.is_none() {
            self.data.tabs = Some(self.cfg.legacy_tabs());
        }
        let lang = self.cfg.lang.clone();
        self.data
            .prepare_categories(|key| crate::i18n::tr(&lang, key));
        apply_recurring(&mut self.data);
        self.refresh_paid_elsewhere();
        self.daily_backup(&slug);
    }

    /// The local copy of a document.
    fn read_doc(&self, doc: &str) -> Option<AppData> {
        let text = layout::read(&self.cfg, doc)?;
        AppData::from_json(&text)
            .map_err(|e| log_dav(&self.cfg, &format!("load: local '{doc}' unreadable: {e}")))
            .ok()
    }

    fn write_doc(&self, doc: &str, json: &str) -> bool {
        let written = layout::write(&self.cfg, doc, json);
        if let Err(e) = &written {
            log_dav(&self.cfg, &format!("save: write '{doc}' failed: {e}"));
            write_failed();
        }
        written.is_ok()
    }

    fn create_profile_file(&self, slug: &str) -> AppData {
        log_dav(
            &self.cfg,
            &format!("load: no data for '{}', starting empty", slug),
        );
        let mut data = AppData::new_empty();
        data.tabs = Some(Default::default());
        apply_recurring(&mut data);
        let dir = base_dir(&self.cfg);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log_dav(&self.cfg, &format!("load: create_dir failed: {}", e));
        }
        self.write_doc(slug, &data.to_json());
        data
    }

    /// The first opening of a year, started from the latest year before it.
    fn start_year(&self, slug: &str, year: i16) -> AppData {
        let previous = (BASE_YEAR..year)
            .rev()
            .find_map(|y| Some((y, self.read_doc(&years::doc(slug, y))?)));
        let Some((from, mut data)) = previous else {
            return AppData::new_empty();
        };
        apply_recurring(&mut data);
        let next = data.next_year(year - from);
        // An empty year is not written, so that it can still be started later
        if !is_empty_data(&next.to_json()) {
            self.write_doc(&years::doc(slug, year), &next.to_json());
        }
        next
    }

    /// The years of the active profile other than the shown one.
    pub fn other_years(&self) -> Vec<AppData> {
        self.other_numbered_years()
            .into_iter()
            .map(|(_, data)| data)
            .collect()
    }

    fn other_numbered_years(&self) -> Vec<(i16, AppData)> {
        let slug = &self.cfg.active;
        let shown = years::doc(slug, self.cfg.year);
        years::docs(&self.cfg, slug)
            .iter()
            .filter(|doc| **doc != shown)
            .filter_map(|doc| Some((years::split_doc(doc).1, self.read_doc(doc)?)))
            .collect()
    }

    fn refresh_paid_elsewhere(&mut self) {
        let mut total = std::collections::HashMap::new();
        let mut months = std::collections::BTreeMap::new();
        for (number, year) in self.other_numbered_years() {
            for (id, paid) in years::debt_payments(&year) {
                *total.entry(id).or_default() += paid;
            }
            months.insert(number, year.months);
        }
        self.data.paid_elsewhere = total;
        self.data.other_months = months;
    }

    pub fn switch_year(&mut self, year: i16) {
        self.cfg.year = year;
        save_config(&self.cfg);
        self.load();
    }

    /// The documents holding what is shown: the profile file, and the year file if any.
    pub fn documents(&self) -> Vec<(String, String)> {
        let slug = self.cfg.active.clone();
        if self.cfg.year == BASE_YEAR {
            return vec![(slug, self.data.to_json())];
        }
        let mut documents = Vec::new();
        // An unreadable profile file is left alone rather than replaced
        if let Some(first) = self.read_doc(&slug) {
            let mut base = self.data.with_year(&first);
            base.apply_rebates();
            documents.push((slug.clone(), base.to_json()));
        }
        documents.push((
            years::doc(&slug, self.cfg.year),
            self.data.year_part().to_json(),
        ));
        documents
    }

    /// The same documents as they are on disk.
    pub fn local_documents(&self) -> Vec<(String, String)> {
        self.documents()
            .into_iter()
            .map(|(doc, json)| {
                let json = layout::read(&self.cfg, &doc).unwrap_or(json);
                (doc, json)
            })
            .collect()
    }

    pub fn save(&mut self) -> SyncStatus {
        if crypt::locked(&self.cfg.active) || self.damaged.is_some() {
            return self.status();
        }
        let slug = self.cfg.active.clone();
        self.data.assign_ids();
        self.data.apply_rebates();
        self.keep_closed_months();
        let before = self.stamp_changes();
        if let Some(before) = before {
            self.remember(&before);
        }

        let dir = base_dir(&self.cfg);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log_dav(&self.cfg, &format!("save: create_dir failed: {}", e));
        }
        let synchronised = !self.cfg.targets(&slug).is_empty();
        let mut written = true;
        for (doc, json) in self.documents() {
            written &= self.write_doc(&doc, &json);
            if synchronised {
                sync::queue_save(self.cfg.clone(), doc, json, now_ts());
            }
        }

        self.dav_ok = synchronised;
        if !written {
            SyncStatus::SaveFailed
        } else if synchronised {
            SyncStatus::Dav
        } else {
            SyncStatus::Local
        }
    }

    /// The months of a closed financial year stay as they were written.
    fn keep_closed_months(&mut self) {
        if self.data.books.closed.is_empty() {
            return;
        }
        let year = self.cfg.year;
        let Some(disk) = self.read_doc(&years::doc(&self.cfg.active, year)) else {
            return;
        };
        for (index, key) in crate::model::MONTHS.iter().enumerate() {
            if !self.data.books.is_closed(year, index) {
                continue;
            }
            match disk.months.get(*key) {
                Some(month) => self.data.months.insert((*key).to_string(), month.clone()),
                None => self.data.months.remove(*key),
            };
        }
    }

    /// Date what changed, and return the budget as it was on disk.
    fn stamp_changes(&mut self) -> Option<AppData> {
        let slug = self.cfg.active.clone();
        let mut before = self.read_doc(&slug)?;
        let year = self.cfg.year;
        if year != BASE_YEAR {
            let content = self.read_doc(&years::doc(&slug, year))?;
            before.set_year_part(content);
        }
        self.data.stamp(&before, now_ts());
        Some(before)
    }

    // ── Exit backup ───────────────────────────────────────────────────────────

    /// Take what the exit backup needs, so that it can run away from the UI thread.
    pub fn exit_backup(&self) -> impl FnOnce() + Send + 'static {
        let shown = if crypt::locked(&self.cfg.active) || self.damaged.is_some() {
            Vec::new()
        } else {
            self.documents()
        };
        let cfg = self.cfg.clone();
        move || backup_on_exit(&cfg, &shown)
    }

    // ── Encryption ────────────────────────────────────────────────────────────

    /// Set or remove the cloud passphrase of the shown profile, then rewrite what was sent.
    pub fn set_sync_phrase(&mut self, phrase: Option<&str>) {
        let slug = self.cfg.active.clone();
        crate::security::seal::set(&slug, phrase);
        match phrase {
            Some(phrase) => {
                let phrase = phrase.to_string();
                self.cfg.sync_phrases.insert(slug.clone(), phrase);
            }
            None => {
                self.cfg.sync_phrases.remove(&slug);
                profiles::forget_password(&self.cfg, &secrets::sync_account(&slug));
            }
        }
        save_config(&self.cfg);
        if self.cfg.targets(&slug).is_empty() {
            return;
        }
        for doc in years::docs(&self.cfg, &slug) {
            if let Some(json) = layout::read(&self.cfg, &doc) {
                sync::queue_save(self.cfg.clone(), doc, json, now_ts());
            }
        }
    }

    /// Encrypt or decrypt the data files of a profile and their backups.
    pub fn convert_files(
        &self,
        slug: &str,
        key: &crypt::Key,
        encrypt: bool,
    ) -> std::io::Result<()> {
        sync::flush();
        let owned = |name: &str| owner(&self.cfg, name).as_deref() == Some(slug);
        crypt::convert(&base_dir(&self.cfg), &owned, key, encrypt, false)?;
        // Another profile may have left backups behind under a name alike
        crypt::convert(&backup_dir(&self.cfg), &owned, key, encrypt, true)?;
        crypt::convert_tree(&layout::profile_dir(&self.cfg, slug), key, encrypt)?;
        crypt::convert_tree(&shared::sync_root(&self.cfg, slug), key, encrypt)
    }

    // ── Status ────────────────────────────────────────────────────────────────

    pub fn status(&self) -> SyncStatus {
        if self.dav_ok {
            return SyncStatus::Dav;
        }
        if !self.cfg.targets(&self.cfg.active).is_empty() {
            return SyncStatus::DavError;
        }
        SyncStatus::Local
    }

    // ── Import / Export / Reset ───────────────────────────────────────────────
}

/// The unreadable file of any year of a profile.
fn damaged_file(cfg: &Config, slug: &str) -> Option<PathBuf> {
    years::docs(cfg, slug)
        .iter()
        .find_map(|doc| layout::damaged(cfg, doc))
}

/// The profile a data file of the base or backup folder belongs to, under its present name.
/// The longest name wins: "ann_2" is not a file of "ann".
fn owner(cfg: &Config, file: &str) -> Option<String> {
    let rest = file.strip_prefix('.').unwrap_or(file);
    let rest = rest.strip_prefix("oxycash_")?;
    let found = cfg
        .profiles
        .iter()
        .map(|p| p.slug.as_str())
        .chain(cfg.removed.iter().map(|e| e.slug.as_str()))
        .filter(|slug| {
            rest.strip_prefix(*slug)
                .is_some_and(|after| after.starts_with(['.', '_', '-']))
        })
        .max_by_key(|slug| slug.len())?;
    Some(profiles::rename_target(cfg, found).unwrap_or_else(|| found.to_string()))
}

mod cloud;
mod incoming;
mod prefs;
mod profiles;
mod safety;
#[cfg(test)]
mod tests;
mod transfer;

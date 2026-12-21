// oxycash-rs - storage.rs
use std::collections::HashSet;

use crate::config::copy_data_files;
use crate::config::{
    Config, Profile, backup_dir, backup_local, base_dir, load_config, save_config, slugify,
};
use crate::config::{clean_folder, folder_within};
use crate::crypt;
use crate::layout;
use crate::merge::Conflict;
use crate::model::{AppData, apply_recurring};
use crate::profiles::{ProfileEntry, ProfileSync, index_json, is_empty_data, merge, same_entries};
use crate::secrets;
use crate::shared::{self, SyncError, Synced};
use crate::sync;
use crate::webdav::{log_dav, make_client, now_ts};
use crate::years::{self, BASE_YEAR, ProfileBundle};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncStatus {
    Dav,
    DavError,
    Local,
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

    for prof in &cfg.profiles {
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
    if crypt::remote_locked() {
        return None;
    }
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

    let default_data = layout::read(cfg, "default").unwrap_or_default();
    let sync = ProfileSync::new(&cfg.entries(), &remote, is_empty_data(&default_data));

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

/// The live profile that a removed one was renamed into, if any.
fn rename_target(cfg: &Config, slug: &str) -> Option<String> {
    let mut current = slug;
    for _ in 0..=cfg.removed.len() {
        let next = cfg
            .removed
            .iter()
            .find(|e| e.slug == current)?
            .renamed_to
            .as_deref()?;
        if cfg.profiles.iter().any(|p| p.slug == next) {
            return Some(next.to_string());
        }
        current = next;
    }
    None
}

/// Move the files of a local document. False when the destination is taken or it cannot be done.
fn move_doc(cfg: &Config, from: &str, to: &str) -> bool {
    if layout::exists(cfg, to) {
        return false;
    }
    let Some(json) = layout::read(cfg, from) else {
        return false;
    };
    if let Err(e) = layout::write(cfg, to, &json).and_then(|()| layout::remove(cfg, from)) {
        log_dav(cfg, &format!("profiles: move '{from}' failed: {e}"));
        return false;
    }
    true
}

/// Move a local document, and its reference copy, to the renamed profile.
fn follow_rename(cfg: &Config, doc: &str, new_slug: &str) -> bool {
    let new_doc = years::doc(new_slug, years::split_doc(doc).1);
    if !move_doc(cfg, doc, &new_doc) {
        return false;
    }
    shared::move_base(cfg, doc, &new_doc);
    true
}

fn forget_password(cfg: &Config, account: &str) {
    if let Err(e) = secrets::delete(account) {
        log_dav(cfg, &format!("vault: delete {account} failed: {e}"));
    }
}

impl Storage {
    pub fn new() -> Self {
        let cfg = load_config();
        crypt::start(!cfg.master_key.is_empty());
        crypt::start_remote(!cfg.master_key.is_empty());
        Self {
            cfg,
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
        }
    }

    // ── Profile accessors ─────────────────────────────────────────────────────

    pub fn active_profile(&self) -> Profile {
        let slug = &self.cfg.active;
        self.cfg
            .profiles
            .iter()
            .find(|p| &p.slug == slug)
            .or_else(|| self.cfg.profiles.first())
            .cloned()
            .unwrap_or_else(Profile::default_profile)
    }

    pub fn add_profile(&mut self, name: &str) -> String {
        let base = slugify(name);
        let existing: HashSet<_> = self.cfg.profiles.iter().map(|p| p.slug.clone()).collect();
        let mut slug = base.clone();
        let mut n = 2;
        while existing.contains(&slug) {
            slug = format!("{}_{}", base, n);
            n += 1;
        }
        self.cfg.removed.retain(|e| e.slug != slug);
        self.cfg.profiles.push(Profile {
            name: name.to_string(),
            slug: slug.clone(),
            updated: now_ts(),
        });
        save_config(&self.cfg);
        slug
    }

    pub fn delete_profile(&mut self, slug: &str) {
        if self.cfg.profiles.len() <= 1 {
            return;
        }
        self.cfg.profiles.retain(|p| p.slug != slug);
        self.cfg.removed.retain(|e| e.slug != slug);
        self.cfg
            .removed
            .push(ProfileEntry::tombstone(slug, now_ts(), None));
        for doc in years::docs(&self.cfg, slug) {
            shared::forget_base(&self.cfg, &doc);
            if let Err(e) = layout::remove(&self.cfg, &doc) {
                log_dav(
                    &self.cfg,
                    &format!("delete_profile: remove '{doc}' failed: {e}"),
                );
            }
        }
        if self.cfg.active == slug
            && let Some(first) = self.cfg.profiles.first()
        {
            self.cfg.active = first.slug.clone();
        }
        save_config(&self.cfg);
    }

    /// Rename a profile: updates name + slug, migrates local file and DAV files.
    /// Returns the new slug.
    pub fn rename_profile(&mut self, old_slug: &str, new_name: &str) -> String {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return old_slug.to_string();
        }

        let base = slugify(new_name);
        let existing: HashSet<_> = self
            .cfg
            .profiles
            .iter()
            .filter(|p| p.slug != old_slug)
            .map(|p| p.slug.clone())
            .collect();
        let mut new_slug = base.clone();
        let mut n = 2;
        while existing.contains(&new_slug) {
            new_slug = format!("{}_{}", base, n);
            n += 1;
        }

        // Only display name changed
        if new_slug == old_slug {
            if let Some(p) = self.cfg.profiles.iter_mut().find(|p| p.slug == old_slug) {
                p.name = new_name.to_string();
                p.updated = now_ts();
            }
            save_config(&self.cfg);
            return new_slug;
        }

        // Local file rename
        let local: Vec<i16> = years::docs(&self.cfg, old_slug)
            .iter()
            .map(|doc| years::split_doc(doc).1)
            .collect();
        for old_doc in years::docs(&self.cfg, old_slug) {
            shared::forget_base(&self.cfg, &old_doc);
            let (_, year) = years::split_doc(&old_doc);
            move_doc(&self.cfg, &old_doc, &years::doc(&new_slug, year));
        }

        // Remote rename (data file + marker file)
        sync::flush();
        match make_client() {
            Ok(client) => {
                for target in self.cfg.targets(old_slug) {
                    target.rename_folder(&client, &new_slug, &self.cfg);
                }
                for &year in &local {
                    let new_doc = years::doc(&new_slug, year);
                    for target in self.cfg.targets(&years::doc(old_slug, year)) {
                        target.rename(&client, &new_doc, &self.cfg);
                    }
                }
                // Years this device never opened may exist on the server: move them aside
                let cfg = self.cfg.clone();
                let (old_slug, new_slug) = (old_slug.to_string(), new_slug.clone());
                std::thread::spawn(move || {
                    for year in years::all().filter(|y| !local.contains(y)) {
                        let new_doc = years::doc(&new_slug, year);
                        for target in cfg.targets(&years::doc(&old_slug, year)) {
                            target.rename(&client, &new_doc, &cfg);
                        }
                    }
                });
            }
            Err(e) => log_dav(&self.cfg, &format!("rename_profile: {e}")),
        }

        // Update config
        if let Some(p) = self.cfg.profiles.iter_mut().find(|p| p.slug == old_slug) {
            p.name = new_name.to_string();
            p.slug = new_slug.clone();
            p.updated = now_ts();
        }
        self.cfg
            .removed
            .retain(|e| e.slug != old_slug && e.slug != new_slug);
        self.cfg.removed.push(ProfileEntry::tombstone(
            old_slug,
            now_ts(),
            Some(new_slug.clone()),
        ));
        if self.cfg.active == old_slug {
            self.cfg.active = new_slug.clone();
        }
        save_config(&self.cfg);
        log_dav(
            &self.cfg,
            &format!(
                "rename_profile: '{}' → '{}' ('{}')",
                old_slug, new_slug, new_name
            ),
        );
        new_slug
    }

    pub fn switch_profile(&mut self, slug: &str) {
        self.cfg.active = slug.to_string();
        save_config(&self.cfg);
        self.load();
    }

    /// Apply the merged profile list. Local data of vanished profiles is moved to the backup folder.
    pub fn apply_profiles(&mut self, sync: &ProfileSync) -> ProfileChange {
        let before = self.cfg.clone();
        sync.apply(&mut self.cfg);
        if self.cfg.entries() == before.entries() && self.cfg.active == before.active {
            return ProfileChange::None;
        }

        for gone in before
            .profiles
            .iter()
            .filter(|p| self.cfg.profiles.iter().all(|n| n.slug != p.slug))
        {
            let renamed_to = rename_target(&self.cfg, &gone.slug);
            for doc in years::docs(&self.cfg, &gone.slug) {
                let Some(json) = layout::read(&self.cfg, &doc) else {
                    continue;
                };
                if let Some(new_slug) = &renamed_to
                    && follow_rename(&self.cfg, &doc, new_slug)
                {
                    continue;
                }
                let dir = backup_dir(&self.cfg);
                let target = dir.join(format!("oxycash_{}_removed_{}.json", doc, now_ts()));
                let moved = std::fs::create_dir_all(&dir)
                    .and_then(|()| crypt::write(&target, &json))
                    .and_then(|()| layout::remove(&self.cfg, &doc));
                if let Err(e) = moved {
                    log_dav(&self.cfg, &format!("profiles: move '{doc}' failed: {e}"));
                }
            }
        }
        save_config(&self.cfg);

        if self.cfg.active == before.active {
            ProfileChange::List
        } else {
            ProfileChange::Active
        }
    }

    // ── DAV config ────────────────────────────────────────────────────────────

    pub fn save_dav_config(&mut self, url: &str, user: &str, pw: &str) {
        self.cfg.dav_url = url.to_string();
        self.cfg.dav_user = user.to_string();
        self.cfg.dav_pass = pw.to_string();
        if pw.is_empty() {
            forget_password(&self.cfg, secrets::DAV);
        }
        self.drop_repeated_folder();
        save_config(&self.cfg);
    }

    /// Dropbox, OneDrive and Google Drive do not use the address, so their folder is left alone.
    pub fn drop_repeated_folder(&mut self) {
        if !self.cfg.has_dropbox() && !self.cfg.has_onedrive() && !self.cfg.has_google() {
            self.cfg.folder = folder_within(&self.cfg.dav_url, &self.cfg.folder);
            save_config(&self.cfg);
        }
    }

    pub fn save_dav2_config(&mut self, url: &str, user: &str, pw: &str, enabled: bool) {
        self.cfg.dav2_url = url.to_string();
        self.cfg.dav2_user = user.to_string();
        self.cfg.dav2_pass = pw.to_string();
        if pw.is_empty() {
            forget_password(&self.cfg, secrets::DAV2);
        }
        self.cfg.dav2_enabled = enabled;
        save_config(&self.cfg);
    }

    pub fn save_folder(&mut self, folder: &str) {
        self.cfg.folder = clean_folder(folder);
        save_config(&self.cfg);
    }

    /// An empty token signs out of Dropbox.
    pub fn save_dropbox_token(&mut self, token: &str) {
        self.cfg.dropbox_token = token.to_string();
        if token.is_empty() {
            forget_password(&self.cfg, secrets::DROPBOX);
        }
        save_config(&self.cfg);
    }

    /// An empty token signs out of OneDrive.
    pub fn save_onedrive_token(&mut self, token: &str) {
        self.cfg.onedrive_token = token.to_string();
        if token.is_empty() {
            forget_password(&self.cfg, secrets::ONEDRIVE);
        }
        save_config(&self.cfg);
    }

    /// An empty token signs out of Google Drive.
    pub fn save_google_token(&mut self, token: &str) {
        self.cfg.google_token = token.to_string();
        if token.is_empty() {
            forget_password(&self.cfg, secrets::GOOGLE);
        }
        save_config(&self.cfg);
    }

    // ── Load ──────────────────────────────────────────────────────────────────

    /// Load the local copy. The server version is fetched afterwards by `sync::refresh`.
    pub fn load(&mut self) {
        let slug = self.cfg.active.clone();
        self.load_seq += 1;
        self.dav_ok = false;
        // Nothing is read, written or synchronised before the password is typed
        if crypt::locked() {
            self.syncing = false;
            self.data = AppData::new_empty();
            return;
        }
        self.syncing = !self.cfg.targets(&slug).is_empty();
        layout::migrate(&self.cfg);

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
    }

    /// The local copy of a document.
    fn read_doc(&self, doc: &str) -> Option<AppData> {
        let text = layout::read(&self.cfg, doc)?;
        AppData::from_json(&text)
            .map_err(|e| log_dav(&self.cfg, &format!("load: local '{doc}' unreadable: {e}")))
            .ok()
    }

    fn write_doc(&self, doc: &str, json: &str) {
        if let Err(e) = layout::write(&self.cfg, doc, json) {
            log_dav(&self.cfg, &format!("save: write '{doc}' failed: {e}"));
        }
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
        let slug = &self.cfg.active;
        let shown = years::doc(slug, self.cfg.year);
        years::docs(&self.cfg, slug)
            .iter()
            .filter(|doc| **doc != shown)
            .filter_map(|doc| self.read_doc(doc))
            .collect()
    }

    fn refresh_paid_elsewhere(&mut self) {
        let mut total = std::collections::HashMap::new();
        for year in self.other_years() {
            for (id, paid) in years::debt_payments(&year) {
                *total.entry(id).or_default() += paid;
            }
        }
        self.data.paid_elsewhere = total;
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

    pub fn apply_remote(&mut self, remote: Remote) -> bool {
        self.syncing = false;
        self.dav_ok = !matches!(remote, Remote::Failed(_));
        if let Remote::Synced(documents) = remote {
            for synced in &documents {
                self.apply_synced(synced);
            }
        }
        self.dav_ok
    }

    /// Bring into the local copy what the others changed. True when the shown data changed.
    pub fn apply_synced(&mut self, synced: &Synced) -> bool {
        let doc = synced.slug.as_str();
        let (slug, year) = years::split_doc(doc);
        // The profile or the server may have changed while the exchange was running
        if self.cfg.profiles.iter().all(|p| p.slug != slug)
            || shared::target_key(&self.cfg, doc) != Some(synced.target)
        {
            return false;
        }
        let active = self.cfg.active == slug;
        let is_profile_file = year == BASE_YEAR;
        let current = self.current_doc(doc, || synced.sent.clone());

        let mut changed = false;
        if !shared::same(&synced.merged, &synced.sent) {
            let Some(mut app) = shared::combine(&synced.sent, &current, &synced.merged)
                .and_then(|json| AppData::from_json(&json).ok())
            else {
                log_dav(&self.cfg, "sync: could not merge the server copy");
                return false;
            };
            if is_profile_file {
                apply_recurring(&mut app);
            } else {
                // The discounts apply to the months of their own year
                let first = if active {
                    self.data.clone()
                } else {
                    self.read_doc(slug).unwrap_or_default()
                };
                let mut whole = first.with_year(&app);
                apply_recurring(&mut whole);
                app = whole.year_part();
            }
            if !shared::same(&app.to_json(), &current) {
                let Some(shown) = self.put_doc(doc, app) else {
                    return false;
                };
                changed = shown;
            }
        }
        if let Some(base) = &synced.base {
            shared::write_base(&self.cfg, doc, synced.target, base);
        }
        self.conflicts
            .insert(doc.to_string(), synced.conflicts.clone());
        changed
    }

    /// The conflicts of what is shown.
    pub fn pending_conflicts(&self) -> Vec<(String, Conflict)> {
        let slug = &self.cfg.active;
        [slug.clone(), years::doc(slug, self.cfg.year)]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .flat_map(|doc| {
                let list = self.conflicts.get(&doc).cloned().unwrap_or_default();
                list.into_iter().map(move |c| (doc.clone(), c))
            })
            .collect()
    }

    /// Keep what this device holds, or take what the server holds.
    pub fn settle(&mut self, picked: &[(String, Conflict)], from_server: bool) {
        let mut docs: std::collections::BTreeMap<&str, Vec<Conflict>> = Default::default();
        for (doc, conflict) in picked {
            docs.entry(doc).or_default().push(conflict.clone());
        }
        for (doc, conflicts) in docs {
            shared::settle_base(&self.cfg, doc, &conflicts);
            if from_server {
                self.take_server(doc, &conflicts);
            }
            if let Some(list) = self.conflicts.get_mut(doc) {
                list.retain(|c| !conflicts.contains(c));
            }
        }
        self.save();
    }

    fn take_server(&mut self, doc: &str, conflicts: &[Conflict]) {
        let current = self.current_doc(doc, String::new);
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&current) else {
            return;
        };
        for conflict in conflicts {
            crate::merge::patch(&mut value, &conflict.path, conflict.remote.as_ref());
        }
        match AppData::from_json(&value.to_string()) {
            Ok(app) => {
                self.put_doc(doc, app);
            }
            Err(e) => log_dav(
                &self.cfg,
                &format!("sync: could not take the server value: {e}"),
            ),
        }
    }

    /// A document as it stands, part of it in memory when it is shown.
    fn current_doc(&self, doc: &str, missing: impl Fn() -> String) -> String {
        let (slug, year) = years::split_doc(doc);
        let active = self.cfg.active == slug;
        let shown_year = active && self.cfg.year == year;
        let stored = || layout::read(&self.cfg, doc).unwrap_or_else(&missing);
        match (shown_year, year == BASE_YEAR) {
            (true, true) => self.data.to_json(),
            (true, false) => self.data.year_part().to_json(),
            // The shared entries are in memory, the months of the profile file are not
            (false, true) if active => match AppData::from_json(&stored()) {
                Ok(first) => self.data.with_year(&first).to_json(),
                Err(_) => stored(),
            },
            _ => stored(),
        }
    }

    /// Store a changed document. `None` when it could not be written, else whether it is shown.
    fn put_doc(&mut self, doc: &str, app: AppData) -> Option<bool> {
        let (slug, year) = years::split_doc(doc);
        if let Err(e) = layout::write(&self.cfg, doc, &app.to_json()) {
            log_dav(&self.cfg, &format!("sync: write local failed: {e}"));
            return None;
        }
        if self.cfg.active != slug {
            return Some(false);
        }
        match (self.cfg.year == year, year == BASE_YEAR) {
            (true, true) => self.data = app,
            (true, false) => self.data.set_year_part(app),
            (false, true) => self.data = app.with_year(&self.data),
            (false, false) => {}
        }
        self.refresh_paid_elsewhere();
        Some(true)
    }

    // ── Save ──────────────────────────────────────────────────────────────────

    pub fn save(&mut self) -> SyncStatus {
        if crypt::locked() {
            return self.status();
        }
        let slug = self.cfg.active.clone();
        self.data.assign_ids();
        self.data.apply_rebates();
        self.stamp_changes();

        let dir = base_dir(&self.cfg);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log_dav(&self.cfg, &format!("save: create_dir failed: {}", e));
        }
        let synchronised = !self.cfg.targets(&slug).is_empty();
        for (doc, json) in self.documents() {
            self.write_doc(&doc, &json);
            if synchronised {
                sync::queue_save(self.cfg.clone(), doc, json, now_ts());
            }
        }

        self.dav_ok = synchronised;
        if synchronised {
            SyncStatus::Dav
        } else {
            SyncStatus::Local
        }
    }

    fn stamp_changes(&mut self) {
        let slug = self.cfg.active.clone();
        let Some(mut before) = self.read_doc(&slug) else {
            return;
        };
        let year = self.cfg.year;
        if year != BASE_YEAR {
            let Some(content) = self.read_doc(&years::doc(&slug, year)) else {
                return;
            };
            before.set_year_part(content);
        }
        self.data.stamp(&before, now_ts());
    }

    // ── Exit backup ───────────────────────────────────────────────────────────

    /// Take what the exit backup needs, so that it can run away from the UI thread.
    pub fn exit_backup(&self) -> impl FnOnce() + Send + 'static {
        let locked = crypt::locked();
        let shown = if locked { Vec::new() } else { self.documents() };
        let cfg = self.cfg.clone();
        move || {
            if !locked {
                backup_on_exit(&cfg, &shown);
            }
        }
    }

    // ── Encryption ────────────────────────────────────────────────────────────

    /// Encrypt or decrypt the data files and their backups.
    pub fn convert_files(&self, key: &crypt::Key, encrypt: bool) -> std::io::Result<()> {
        sync::flush();
        let folders = [base_dir(&self.cfg), backup_dir(&self.cfg)];
        crypt::convert(&folders, key, encrypt)?;
        crypt::convert_tree(&base_dir(&self.cfg).join(layout::FOLDER), key, encrypt)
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

    /// A year of a profile with its shared entries, `None` when it has no data here.
    pub fn export_json(&self, slug: &str, year: i16) -> Option<String> {
        let active = self.cfg.active == slug;
        if active && self.cfg.year == year {
            return Some(self.data.to_json());
        }
        let first = self.read_doc(slug)?;
        let mut data = if active {
            self.data.with_year(&first)
        } else {
            first
        };
        if year != BASE_YEAR {
            let content = self.read_doc(&years::doc(slug, year))?;
            data.set_year_part(content);
        }
        apply_recurring(&mut data);
        Some(data.to_json())
    }

    /// Every year of a profile present on this device, in one file.
    pub fn export_profile(&self, slug: &str) -> Option<String> {
        let name = self
            .cfg
            .profiles
            .iter()
            .find(|p| p.slug == slug)?
            .name
            .clone();
        let active = self.cfg.active == slug;
        let mut shared = if active {
            self.data.clone()
        } else {
            self.read_doc(slug)?
        };
        shared.set_year_part(AppData::default());

        let mut content = std::collections::BTreeMap::new();
        for doc in years::docs(&self.cfg, slug) {
            let (_, year) = years::split_doc(&doc);
            let data = if active && self.cfg.year == year {
                self.data.year_part()
            } else {
                // A year that cannot be read fails the export rather than being left out
                self.read_doc(&doc)?.year_part()
            };
            content.insert(year, data);
        }
        let bundle = ProfileBundle {
            name,
            shared,
            years: content,
        };
        serde_json::to_string_pretty(&bundle).ok()
    }

    /// Create a profile out of an exported one and return its slug.
    pub fn import_profile(&mut self, mut bundle: ProfileBundle) -> String {
        let wanted = match bundle.name.trim() {
            "" => "Import",
            name => name,
        };
        let mut name = wanted.to_string();
        let mut n = 2;
        while self.cfg.profiles.iter().any(|p| p.name == name) {
            name = format!("{wanted} {n}");
            n += 1;
        }
        let slug = self.add_profile(&name);

        // Earlier exports keep the rebates and the projection with the shared lists
        let old = bundle.shared.clone();
        let mut first = bundle.shared;
        let mut base = bundle
            .years
            .remove(&BASE_YEAR)
            .unwrap_or_else(AppData::new_empty);
        base.inherit_yearly(&old);
        first.set_year_part(base);
        self.store(&slug, first);
        for year in years::all() {
            if let Some(mut data) = bundle.years.remove(&year) {
                data.inherit_yearly(&old);
                self.store(&years::doc(&slug, year), data);
            }
        }
        slug
    }

    /// Replace one year of a profile. Its shared lists only take what they were missing.
    pub fn import_year(&mut self, slug: &str, year: i16, incoming: &AppData) -> bool {
        if incoming.months.is_empty() || self.cfg.profiles.iter().all(|p| p.slug != slug) {
            log_dav(&self.cfg, "import: nothing to import");
            return false;
        }
        let active = self.cfg.active == slug;
        let shown = active && self.cfg.year == year;
        let doc = years::doc(slug, year);
        // A file without rebates or projection takes those of the base year
        let mut incoming = incoming.clone();
        if year != BASE_YEAR
            && let Some(base) = self.read_doc(slug)
        {
            incoming.inherit_yearly(&base);
        }
        let incoming = &incoming;

        if active {
            self.data.fill_missing_shared(incoming);
            if shown {
                self.data.set_year_part(incoming.year_part());
            }
        }
        // The profile file holds the shared lists and the base year
        if !active || (!shown && year == BASE_YEAR) {
            let mut first = match self.read_doc(slug) {
                Some(data) => data,
                None if !layout::exists(&self.cfg, slug) => AppData::new_empty(),
                None => return false,
            };
            if !active {
                first.fill_missing_shared(incoming);
            }
            if year == BASE_YEAR {
                first.set_year_part(incoming.year_part());
            }
            self.store(slug, first);
        }
        if !shown && year != BASE_YEAR {
            self.store(&doc, incoming.year_part());
        }
        if active {
            self.refresh_paid_elsewhere();
            self.save();
        }
        true
    }

    /// Write a document that is not necessarily shown, and synchronise it.
    fn store(&self, doc: &str, mut data: AppData) {
        data.assign_ids();
        let json = data.to_json();
        if let Err(e) = std::fs::create_dir_all(base_dir(&self.cfg)) {
            log_dav(&self.cfg, &format!("import: create_dir failed: {e}"));
        }
        self.write_doc(doc, &json);
        let (slug, _) = years::split_doc(doc);
        if !self.cfg.targets(slug).is_empty() {
            sync::queue_save(self.cfg.clone(), doc.to_string(), json, now_ts());
        }
    }

    /// Empty every year and shared list of the active profile. A copy of the whole profile
    /// goes to the backups first, and nothing is erased without it.
    pub fn reset(&mut self) -> bool {
        if crypt::locked() {
            return false;
        }
        let slug = self.cfg.active.clone();
        if !self.keep_copy("reset") {
            return false;
        }
        for doc in years::docs(&self.cfg, &slug) {
            let empty = AppData::new_empty();
            let data = if years::split_doc(&doc).1 == BASE_YEAR {
                empty
            } else {
                empty.year_part()
            };
            self.store(&doc, data);
        }
        self.data = AppData::new_empty();
        self.refresh_paid_elsewhere();
        true
    }

    /// A copy of the whole active profile in the backups, named after what is about to happen
    fn keep_copy(&self, reason: &str) -> bool {
        let slug = &self.cfg.active;
        let dir = backup_dir(&self.cfg);
        let copy = dir.join(format!("oxycash_{slug}_{reason}_{}.json", now_ts()));
        let kept = self.export_profile(slug).is_some_and(|bundle| {
            std::fs::create_dir_all(&dir)
                .and_then(|()| crypt::write(&copy, &bundle))
                .is_ok()
        });
        if !kept {
            log_dav(
                &self.cfg,
                &format!("{reason}: no copy of '{slug}', nothing erased"),
            );
        }
        kept
    }

    /// Put the data read from a workbook in place of the year shown and of the shared lists,
    /// once a copy of the profile is kept.
    #[cfg(not(target_os = "android"))]
    pub fn restore(&mut self, incoming: &AppData) -> bool {
        if crypt::locked() || !self.keep_copy("restore") {
            return false;
        }
        self.data.set_year_part(incoming.year_part());
        self.data.debts.clone_from(&incoming.debts);
        self.data.savings.clone_from(&incoming.savings);
        self.data.categories.clone_from(&incoming.categories);
        self.data.vat_rates.clone_from(&incoming.vat_rates);
        self.refresh_paid_elsewhere();
        self.save();
        true
    }

    // ── Config setters ────────────────────────────────────────────────────────

    pub fn set_currency(&mut self, cur: &str) {
        self.cfg.currency = if cur.trim().is_empty() {
            "CHF".into()
        } else {
            cur.trim().into()
        };
        save_config(&self.cfg);
    }

    /// Anything else than a day of a month is ignored.
    pub fn set_month_start(&mut self, text: &str) {
        if let Ok(day @ 1..=31) = text.trim().parse::<u8>() {
            self.cfg.month_start = day;
            save_config(&self.cfg);
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn remember_columns(&mut self, bank: String, columns: serde_json::Value) {
        self.cfg.import_columns.insert(bank, columns);
        save_config(&self.cfg);
    }

    pub fn set_lang(&mut self, lang: &str) {
        self.cfg.lang = lang.to_string();
        save_config(&self.cfg);
    }

    pub fn set_data_dir(&mut self, path: &str) {
        let from = base_dir(&self.cfg);
        let mut next = self.cfg.clone();
        next.data_dir = path.trim().to_string();
        let slugs: Vec<String> = next.profiles.iter().map(|p| p.slug.clone()).collect();
        if let Err(e) = copy_data_files(&slugs, &from, &base_dir(&next)) {
            log_dav(&self.cfg, &format!("data folder: {e}"));
            return;
        }
        self.cfg = next;
        save_config(&self.cfg);
        self.load();
    }

    pub fn set_backup_local(&mut self, val: bool) {
        self.cfg.backup_local = val;
        save_config(&self.cfg);
    }
    pub fn set_backup_webdav(&mut self, val: bool) {
        self.cfg.backup_webdav = val;
        save_config(&self.cfg);
    }

    pub fn data_dir_display(&self) -> String {
        if self.cfg.data_dir.trim().is_empty() {
            base_dir(&self.cfg).to_string_lossy().to_string()
        } else {
            self.cfg.data_dir.clone()
        }
    }

    pub fn backup_dir_display(&self) -> String {
        backup_dir(&self.cfg).to_string_lossy().to_string()
    }
}

#[cfg(test)]
mod year_tests {
    use super::*;
    use crate::model::{Debt, Line, Payment};
    use crate::money::Money;

    #[test]
    fn each_year_keeps_its_months_and_shares_the_rest() {
        let has_category =
            |data: &AppData, name: &str| data.categories.iter().any(|c| c.name == name);
        let dir = std::env::temp_dir().join(format!("oxycash-years-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
        };
        let fixed = |data: &AppData| -> Vec<(String, Money)> {
            data.months
                .get("JAN")
                .map(|m| m.fixed.iter().map(|l| (l.name.clone(), l.paid())).collect())
                .unwrap_or_default()
        };

        storage.load();
        let month = storage.data.months.entry("JAN".into()).or_default();
        month.fixed.push(Line {
            bank: 100.0.into(),
            debt_id: None,
            payments: vec![Payment {
                date: "2026-01-02".into(),
                amount: 100.0.into(),
                quick: false,
                bank_id: String::new(),
            }],
            ..Line::new("rent")
        });
        month.variables.push(Line {
            bank: 40.0.into(),
            debt_id: Some("d1".into()),
            payments: vec![Payment {
                date: "2026-01-03".into(),
                amount: 40.0.into(),
                quick: false,
                bank_id: String::new(),
            }],
            ..Line::new("loan")
        });
        storage.data.debts.push(Debt {
            id: "d1".into(),
            ..Debt::default()
        });
        storage.save();

        storage.cfg.year = 2027;
        storage.load();
        assert_eq!(fixed(&storage.data), [("rent".to_string(), Money::ZERO)]);
        assert_eq!(storage.data.debts.len(), 1);
        assert_eq!(storage.data.paid_elsewhere.get("d1"), Some(&40.0.into()));

        storage.data.categories.push("home".into());
        let month = storage.data.months.entry("JAN".into()).or_default();
        month.fixed.push(Line::new("new in 2027"));
        storage.save();

        storage.cfg.year = BASE_YEAR;
        storage.load();
        assert_eq!(fixed(&storage.data), [("rent".to_string(), 100.0.into())]);
        assert!(has_category(&storage.data, "home"));

        let exported = storage
            .export_json("default", 2027)
            .and_then(|json| AppData::from_json(&json).ok())
            .unwrap_or_default();
        assert_eq!(fixed(&exported).len(), 2);
        assert!(has_category(&exported, "home"));
        assert!(storage.export_json("default", 2030).is_none());

        // A whole profile becomes a new one
        let bundle = storage
            .export_profile("default")
            .and_then(|json| serde_json::from_str::<ProfileBundle>(&json).ok());
        assert!(bundle.is_some());
        let slug = bundle
            .map(|b| storage.import_profile(b))
            .unwrap_or_default();
        assert_eq!(slug, "default_2");
        let copy = storage
            .export_json(&slug, 2027)
            .and_then(|json| AppData::from_json(&json).ok())
            .unwrap_or_default();
        assert_eq!(fixed(&copy).len(), 2);
        assert!(has_category(&copy, "home"));

        // A single year goes into another profile without replacing its lists
        let club = storage.add_profile("club");
        storage.store(
            &club,
            AppData {
                categories: vec!["club".into()],
                ..AppData::new_empty()
            },
        );
        assert!(storage.import_year(&club, 2015, &exported));
        let imported = storage
            .export_json(&club, 2015)
            .and_then(|json| AppData::from_json(&json).ok())
            .unwrap_or_default();
        assert_eq!(fixed(&imported).len(), 2);
        assert!(has_category(&imported, "club"));
        assert_eq!(imported.debts.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    #[test]
    fn a_reset_empties_every_year_and_keeps_a_copy() {
        let dir = std::env::temp_dir().join(format!("oxycash-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
        };
        storage.load();
        storage.data.categories.push("home".into());
        storage.save();
        let mut later = AppData::new_empty();
        later
            .months
            .entry("JAN".into())
            .or_default()
            .fixed
            .push(crate::model::Line::new("rent"));
        storage.store("default-2027", later);

        assert!(storage.reset());
        let categories = storage.read_doc("default").map(|d| d.categories);
        let fixed = storage
            .read_doc("default-2027")
            .and_then(|d| d.months.get("JAN").map(|m| m.fixed.len()));
        let copies = std::fs::read_dir(backup_dir(&storage.cfg)).map(|d| d.count());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(categories, Some(Vec::new()));
        assert_eq!(fixed, Some(0));
        assert_eq!(copies.ok(), Some(1));
    }
}

#[cfg(test)]
mod corruption_tests {
    use super::*;

    #[test]
    fn a_corrupted_file_is_kept_aside() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("oxycash_default.json"), "{\"months\":")?;
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
        };
        storage.load();

        let mut kept = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.to_string_lossy().contains(".json.corrupt-") {
                kept.push(std::fs::read_to_string(path)?);
            }
        }
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(kept, ["{\"months\":"]);
        Ok(())
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    #[test]
    fn local_edits_follow_a_remote_rename() {
        let dir = std::env::temp_dir().join(format!("oxycash-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let profile = |slug: &str, name: &str| Profile {
            slug: slug.into(),
            name: name.into(),
            updated: 0,
        };
        let storage_cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            profiles: vec![profile("old", "Old")],
            active: "old".into(),
            ..Config::default()
        };
        let mut storage = Storage {
            cfg: storage_cfg,
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
        };
        storage.store(
            "old",
            AppData {
                categories: vec!["offline edit".into()],
                ..AppData::new_empty()
            },
        );

        let remote = [
            ProfileEntry::tombstone("old", 10, Some("new".into())),
            ProfileEntry {
                slug: "new".into(),
                name: "New".into(),
                updated: 10,
                deleted: false,
                renamed_to: None,
            },
        ];
        let sync = ProfileSync::new(&storage.cfg.entries(), &remote, false);
        assert_eq!(storage.apply_profiles(&sync), ProfileChange::Active);
        assert_eq!(storage.cfg.active, "new");

        let kept = storage
            .read_doc("new")
            .map(|data| data.categories)
            .unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept, ["offline edit"]);
    }
}

// oxycash-rs - storage.rs
use std::collections::HashSet;

use crate::config::clean_folder;
use crate::config::{
    Config, Profile, backup_dir, backup_local, base_dir, load_config, local_data_file, save_config,
    slugify,
};
use crate::config::{copy_data_files, keep_unreadable};
use crate::crypt;
use crate::model::{AppData, apply_recurring};
use crate::profiles::{ProfileEntry, ProfileSync, index_json, is_empty_data, merge, same_entries};
use crate::secrets;
use crate::shared::{self, SyncError, Synced};
use crate::sync;
use crate::webdav::{log_dav, make_client, now_ts};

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
}

pub enum Remote {
    Synced(Synced),
    Failed(SyncError),
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProfileChange {
    None,
    List,
    Active,
}

/// Merge the local profile list with the one on each server and publish the result.
pub fn sync_profiles(client: &reqwest::blocking::Client, cfg: &Config) -> Option<ProfileSync> {
    let servers: Vec<_> = cfg
        .targets(&cfg.active)
        .into_iter()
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

    let default_data = crypt::read(&local_data_file(cfg, "default")).unwrap_or_default();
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

fn forget_password(cfg: &Config, account: &str) {
    if let Err(e) = secrets::delete(account) {
        log_dav(cfg, &format!("vault: delete {account} failed: {e}"));
    }
}

impl Storage {
    pub fn new() -> Self {
        let cfg = load_config();
        crypt::start(!cfg.master_key.is_empty());
        Self {
            cfg,
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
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
        shared::forget_base(&self.cfg, slug);
        let lf = local_data_file(&self.cfg, slug);
        if let Err(e) = std::fs::remove_file(&lf) {
            log_dav(
                &self.cfg,
                &format!("delete_profile: remove {:?} failed: {}", lf, e),
            );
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

        shared::forget_base(&self.cfg, old_slug);

        // Local file rename
        let old_lf = local_data_file(&self.cfg, old_slug);
        let new_lf = local_data_file(&self.cfg, &new_slug);
        if old_lf.exists()
            && let Err(e) = std::fs::rename(&old_lf, &new_lf)
        {
            log_dav(
                &self.cfg,
                &format!(
                    "rename_profile: rename {:?}→{:?} failed: {}",
                    old_lf, new_lf, e
                ),
            );
            if let Ok(data) = std::fs::read_to_string(&old_lf)
                && std::fs::write(&new_lf, &data).is_ok()
            {
                let _ = std::fs::remove_file(&old_lf);
            }
        }

        // Remote rename (data file + marker file)
        sync::flush();
        match make_client() {
            Ok(client) => {
                for target in self.cfg.targets(old_slug) {
                    target.rename(&client, &new_slug, &self.cfg);
                }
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
            let file = local_data_file(&self.cfg, &gone.slug);
            if !file.exists() {
                continue;
            }
            let dir = backup_dir(&self.cfg);
            let _ = std::fs::create_dir_all(&dir);
            let target = dir.join(format!("oxycash_{}_removed_{}.json", gone.slug, now_ts()));
            if let Err(e) = std::fs::rename(&file, &target) {
                log_dav(
                    &self.cfg,
                    &format!("profiles: move {:?} failed: {}", file, e),
                );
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
        save_config(&self.cfg);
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

        let lf = local_data_file(&self.cfg, &slug);
        if lf.exists() {
            match crypt::read(&lf) {
                Ok(text) => match AppData::from_json(&text) {
                    Ok(mut app) => {
                        apply_recurring(&mut app);
                        self.data = app;
                        return;
                    }
                    Err(e) => {
                        log_dav(&self.cfg, &format!("load: parse local failed: {}", e));
                        keep_unreadable(&self.cfg, &lf);
                    }
                },
                Err(e) => {
                    log_dav(&self.cfg, &format!("load: read local failed: {}", e));
                    keep_unreadable(&self.cfg, &lf);
                }
            }
        }

        log_dav(
            &self.cfg,
            &format!("load: no data for '{}', starting empty", slug),
        );
        self.data = AppData::new_empty();
        apply_recurring(&mut self.data);
        let dir = base_dir(&self.cfg);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log_dav(&self.cfg, &format!("load: create_dir failed: {}", e));
        }
        if let Err(e) = crypt::write(&local_data_file(&self.cfg, &slug), &self.data.to_json()) {
            log_dav(&self.cfg, &format!("load: write initial failed: {}", e));
        }
    }

    pub fn local_json(&self) -> String {
        crypt::read(&local_data_file(&self.cfg, &self.cfg.active))
            .unwrap_or_else(|_| self.data.to_json())
    }

    pub fn apply_remote(&mut self, remote: Remote) -> bool {
        self.syncing = false;
        self.dav_ok = !matches!(remote, Remote::Failed(_));
        if let Remote::Synced(synced) = remote {
            self.apply_synced(&synced);
        }
        self.dav_ok
    }

    /// Bring into the local copy what the others changed. True when the shown data changed.
    pub fn apply_synced(&mut self, synced: &Synced) -> bool {
        let slug = synced.slug.as_str();
        // The profile or the server may have changed while the exchange was running
        if self.cfg.profiles.iter().all(|p| p.slug != slug)
            || shared::target_key(&self.cfg, slug) != Some(synced.target)
        {
            return false;
        }
        let active = self.cfg.active == slug;
        let file = local_data_file(&self.cfg, slug);
        let current = if active {
            self.data.to_json()
        } else {
            crypt::read(&file).unwrap_or_else(|_| synced.sent.clone())
        };

        let mut changed = false;
        if !shared::same(&synced.merged, &synced.sent) {
            let Some(mut app) = shared::combine(&synced.sent, &current, &synced.merged)
                .and_then(|json| AppData::from_json(&json).ok())
            else {
                log_dav(&self.cfg, "sync: could not merge the server copy");
                return false;
            };
            apply_recurring(&mut app);
            let json = app.to_json();
            if !shared::same(&json, &current) {
                if let Err(e) = crypt::write(&file, &json) {
                    log_dav(&self.cfg, &format!("sync: write local failed: {e}"));
                    return false;
                }
                if active {
                    self.data = app;
                    changed = true;
                }
            }
        }
        shared::write_base(&self.cfg, slug, synced.target, &synced.merged);
        changed
    }

    // ── Save ──────────────────────────────────────────────────────────────────

    pub fn save(&mut self) -> SyncStatus {
        if crypt::locked() {
            return self.status();
        }
        let slug = self.cfg.active.clone();
        self.data.assign_ids();
        self.data.apply_rebates();
        let json = self.data.to_json();

        let dir = base_dir(&self.cfg);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log_dav(&self.cfg, &format!("save: create_dir failed: {}", e));
        }
        if let Err(e) = crypt::write(&local_data_file(&self.cfg, &slug), &json) {
            log_dav(&self.cfg, &format!("save: write local failed: {}", e));
        }

        if !self.cfg.targets(&slug).is_empty() {
            sync::queue_save(self.cfg.clone(), slug, json, now_ts());
            self.dav_ok = true;
            return SyncStatus::Dav;
        }

        self.dav_ok = false;
        SyncStatus::Local
    }

    // ── Exit backup ───────────────────────────────────────────────────────────

    /// Backup all profiles on exit — synchronous.
    /// Active profile uses in-memory data; other profiles read from their local file.
    pub fn backup_on_exit(&self) {
        if crypt::locked() {
            return;
        }
        let active_slug = self.cfg.active.clone();
        let active_json = self.data.to_json();
        let client = make_client().ok();

        for prof in &self.cfg.profiles {
            let slug = &prof.slug;

            // Get the JSON for this profile
            let json: String = if *slug == active_slug {
                active_json.clone()
            } else {
                let lf = local_data_file(&self.cfg, slug);
                match crypt::read(&lf) {
                    Ok(s) => s,
                    Err(e) => {
                        log_dav(
                            &self.cfg,
                            &format!("backup_on_exit: read '{}' failed: {}", slug, e),
                        );
                        continue;
                    }
                }
            };

            // Local backup
            backup_local(&self.cfg, slug, &json);

            // Remote backup
            if self.cfg.backup_webdav
                && let Some(c) = &client
            {
                for target in self.cfg.targets(slug) {
                    target.backup(c, &json, &self.cfg);
                }
            }
        }
    }

    // ── Encryption ────────────────────────────────────────────────────────────

    /// Encrypt or decrypt the data files and their backups.
    pub fn convert_files(&self, key: &crypt::Key, encrypt: bool) -> std::io::Result<()> {
        sync::flush();
        let folders = [base_dir(&self.cfg), backup_dir(&self.cfg)];
        crypt::convert(&folders, key, encrypt)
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

    pub fn export_json(&self) -> String {
        self.data.to_json()
    }

    pub fn import_json(&mut self, raw: &str) -> bool {
        match AppData::from_json(raw) {
            Ok(app) if !app.months.is_empty() => {
                self.data = app;
                self.save();
                true
            }
            Ok(_) => {
                log_dav(&self.cfg, "import_json: empty months, rejected");
                false
            }
            Err(e) => {
                log_dav(&self.cfg, &format!("import_json: parse failed: {}", e));
                false
            }
        }
    }

    pub fn reset(&mut self) {
        log_dav(
            &self.cfg,
            &format!("reset: clearing data for '{}'", self.cfg.active),
        );
        self.data = AppData::new_empty();
        self.save();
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

// oxycash-rs - remote.rs
// The places a profile is synchronised to: the main service (WebDAV, Dropbox, OneDrive or Google Drive) and WebDAV 2.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use reqwest::blocking::Client;

use crate::config::{
    Config, DavProfile, dav_filename, dav_marker_filename, excess_backups, old_folder,
};
use crate::crypt;
use crate::dropbox::{self, Found, Mode};
use crate::google;
use crate::layout;
use crate::onedrive;
use crate::profiles::{ProfileEntry, parse_index};
use crate::webdav::{
    dav_adopt_folder, dav_backup_upload, dav_list, dav_move_folder, dav_read, dav_rename,
    dav_write, dav_write_index, dav_write_marker, log_dav,
};
use crate::years;

const INDEX: &str = "oxycash_profiles.json";

const PARALLEL_READS: usize = 7;

pub enum Expect {
    Any,
    Absent,
    Version(String),
}

/// The version and the content of each file of a document, as last seen on a server.
pub type Tags = BTreeMap<String, Found>;

pub fn needs_conversion(tags: &Tags, encrypt: bool) -> bool {
    tags.values()
        .any(|(text, _)| crypt::is_encrypted(text) != encrypt)
}

/// A document as a server holds it.
pub struct Snapshot {
    pub json: String,
    pub tags: Tags,
    /// Still in the format of an earlier version
    pub legacy: bool,
}

/// Spares reading every file again while the marker does not change.
static SEEN: Mutex<BTreeMap<(String, String), (String, Tags)>> = Mutex::new(BTreeMap::new());

fn forget(key: &(String, String)) {
    if let Ok(mut seen) = SEEN.lock() {
        seen.remove(key);
    }
}

/// The servers whose data folder is known to have its current name.
static ADOPTED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

#[derive(Debug, PartialEq)]
pub enum Written {
    Done,
    Conflict,
    Failed,
}

pub enum Target {
    Dav(DavProfile),
    Dropbox {
        token: String,
        slug: String,
        folder: String,
    },
    OneDrive {
        token: String,
        slug: String,
        folder: String,
    },
    Google {
        token: String,
        slug: String,
        folder: String,
    },
}

fn put(client: &Client, token: &str, name: &str, body: &str, cfg: &Config) -> bool {
    let api = dropbox::Api::default();
    match dropbox::upload(&api, client, token, name, body) {
        Ok(()) => true,
        Err(e) => {
            log_dav(cfg, &format!("dropbox: upload {name} failed: {e}"));
            false
        }
    }
}

fn prune_dropbox(client: &Client, token: &str, folder: &str, doc: &str, cfg: &Config) {
    let api = dropbox::Api::default();
    let names = match dropbox::list(&api, client, token, folder) {
        Ok(names) => names,
        Err(e) => {
            log_dav(cfg, &format!("dropbox: list {folder} failed: {e}"));
            return;
        }
    };
    for name in excess_backups(names, doc) {
        if let Err(e) = dropbox::delete(&api, client, token, &format!("{folder}/{name}")) {
            log_dav(cfg, &format!("dropbox: delete {name} failed: {e}"));
        }
    }
}

fn get(client: &Client, token: &str, name: &str) -> Result<Option<String>, String> {
    let found = dropbox::download(&dropbox::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

fn onedrive_put(client: &Client, token: &str, name: &str, body: &str, cfg: &Config) -> bool {
    let api = onedrive::Api::default();
    match onedrive::upload(&api, client, token, name, body) {
        Ok(()) => true,
        Err(e) => {
            log_dav(cfg, &format!("onedrive: upload {name} failed: {e}"));
            false
        }
    }
}

fn prune_onedrive(client: &Client, token: &str, folder: &str, doc: &str, cfg: &Config) {
    let api = onedrive::Api::default();
    let names = match onedrive::list(&api, client, token, folder) {
        Ok(names) => names,
        Err(e) => {
            log_dav(cfg, &format!("onedrive: list {folder} failed: {e}"));
            return;
        }
    };
    for name in excess_backups(names, doc) {
        if let Err(e) = onedrive::delete(&api, client, token, &format!("{folder}/{name}")) {
            log_dav(cfg, &format!("onedrive: delete {name} failed: {e}"));
        }
    }
}

fn onedrive_get(client: &Client, token: &str, name: &str) -> Result<Option<String>, String> {
    let found = onedrive::download(&onedrive::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

fn google_put(client: &Client, token: &str, name: &str, body: &str, cfg: &Config) -> bool {
    let api = google::Api::default();
    match google::upload(&api, client, token, name, body) {
        Ok(()) => true,
        Err(e) => {
            log_dav(cfg, &format!("google: upload {name} failed: {e}"));
            false
        }
    }
}

fn prune_google(client: &Client, token: &str, folder: &str, doc: &str, cfg: &Config) {
    let api = google::Api::default();
    let names = match google::list(&api, client, token, folder) {
        Ok(names) => names,
        Err(e) => {
            log_dav(cfg, &format!("google: list {folder} failed: {e}"));
            return;
        }
    };
    for name in excess_backups(names, doc) {
        if let Err(e) = google::delete(&api, client, token, &format!("{folder}/{name}")) {
            log_dav(cfg, &format!("google: delete {name} failed: {e}"));
        }
    }
}

fn google_get(client: &Client, token: &str, name: &str) -> Result<Option<String>, String> {
    let found = google::download(&google::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

fn inside(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

fn missing(error: &str) -> bool {
    error.contains("404")
        || error.contains("409")
        || error.contains("not_found")
        || error.contains("NotFound")
}

/// Never twice the same, so that a new write is always noticed.
fn marker_body(slug: &str, ts: u64) -> String {
    let id = jiff::Timestamp::now().as_nanosecond().to_string();
    serde_json::json!({ "ts": ts, "id": id, "app": "Oxycash", "profile": slug }).to_string()
}

fn file_path(doc: &str, name: &str) -> String {
    let (slug, _) = years::split_doc(doc);
    format!("{}/{slug}/{name}", layout::FOLDER)
}

impl Target {
    /// Tells apart the places a reference copy can come from.
    pub fn key(&self) -> String {
        match self {
            Target::Dav(dp) => format!("{} {} {}", dp.dav_url, dp.dav_user, old_folder(&dp.folder)),
            Target::Dropbox { token, folder, .. }
            | Target::OneDrive { token, folder, .. }
            | Target::Google { token, folder, .. } => {
                format!("{token} {}", old_folder(folder))
            }
        }
    }

    /// Rename the folder of an earlier version. Nothing may be written there before.
    pub fn adopt(&self, client: &Client, cfg: &Config) -> Result<(), String> {
        let key = self.key();
        if ADOPTED.lock().is_ok_and(|adopted| adopted.contains(&key)) {
            return Ok(());
        }
        match self {
            Target::Dav(dp) => dav_adopt_folder(client, dp, &old_folder(&dp.folder), cfg)?,
            Target::Dropbox { token, folder, .. } => dropbox::adopt(
                &dropbox::Api::default(),
                client,
                token,
                &old_folder(folder),
                folder,
            )
            .map_err(|e| format!("dropbox: {e}"))?,
            // OneDrive and Google Drive were added after the folder was renamed
            Target::OneDrive { .. } | Target::Google { .. } => {}
        }
        if let Ok(mut adopted) = ADOPTED.lock() {
            adopted.insert(key);
        }
        Ok(())
    }

    fn doc(&self) -> &str {
        match self {
            Target::Dav(dp) => &dp.slug,
            Target::Dropbox { slug, .. }
            | Target::OneDrive { slug, .. }
            | Target::Google { slug, .. } => slug,
        }
    }

    fn get_file(&self, client: &Client, path: &str) -> Result<Option<Found>, String> {
        match self {
            Target::Dav(dp) => dav_read(client, dp, path),
            Target::Dropbox { token, folder, .. } => dropbox::download(
                &dropbox::Api::default(),
                client,
                token,
                &inside(folder, path),
            )
            .map_err(|e| format!("dropbox: {e}")),
            Target::OneDrive { token, folder, .. } => onedrive::download(
                &onedrive::Api::default(),
                client,
                token,
                &inside(folder, path),
            )
            .map_err(|e| format!("onedrive: {e}")),
            Target::Google { token, folder, .. } => google::download(
                &google::Api::default(),
                client,
                token,
                &inside(folder, path),
            )
            .map_err(|e| format!("google: {e}")),
        }
    }

    fn put_file(
        &self,
        client: &Client,
        path: &str,
        body: &str,
        expect: &Expect,
        cfg: &Config,
    ) -> Written {
        match self {
            Target::Dav(dp) => dav_write(client, dp, path, body, expect, cfg),
            Target::Dropbox { token, folder, .. } => {
                let mode = match expect {
                    Expect::Any => Mode::Overwrite,
                    Expect::Absent => Mode::Add,
                    Expect::Version(rev) => Mode::Update(rev),
                };
                let name = inside(folder, path);
                let api = dropbox::Api::default();
                match dropbox::replace(&api, client, token, &name, body, mode) {
                    Ok(true) => Written::Done,
                    Ok(false) => Written::Conflict,
                    Err(e) => {
                        log_dav(cfg, &format!("dropbox: upload {name} failed: {e}"));
                        Written::Failed
                    }
                }
            }
            Target::OneDrive { token, folder, .. } => {
                let mode = match expect {
                    Expect::Any => Mode::Overwrite,
                    Expect::Absent => Mode::Add,
                    Expect::Version(revision) => Mode::Update(revision),
                };
                let name = inside(folder, path);
                let api = onedrive::Api::default();
                match onedrive::replace(&api, client, token, &name, body, mode) {
                    Ok(true) => Written::Done,
                    Ok(false) => Written::Conflict,
                    Err(e) => {
                        log_dav(cfg, &format!("onedrive: upload {name} failed: {e}"));
                        Written::Failed
                    }
                }
            }
            Target::Google { token, folder, .. } => {
                let mode = match expect {
                    Expect::Any => Mode::Overwrite,
                    Expect::Absent => Mode::Add,
                    Expect::Version(revision) => Mode::Update(revision),
                };
                let name = inside(folder, path);
                let api = google::Api::default();
                match google::replace(&api, client, token, &name, body, mode) {
                    Ok(true) => Written::Done,
                    Ok(false) => Written::Conflict,
                    Err(e) => {
                        log_dav(cfg, &format!("google: upload {name} failed: {e}"));
                        Written::Failed
                    }
                }
            }
        }
    }

    fn list_at(&self, client: &Client, path: &str, cfg: &Config) -> Result<Vec<String>, String> {
        let result = match self {
            Target::Dav(dp) => dav_list(client, dp, path, cfg),
            Target::Dropbox { token, folder, .. } => dropbox::list(
                &dropbox::Api::default(),
                client,
                token,
                &inside(folder, path),
            ),
            Target::OneDrive { token, folder, .. } => onedrive::list(
                &onedrive::Api::default(),
                client,
                token,
                &inside(folder, path),
            ),
            Target::Google { token, folder, .. } => google::list(
                &google::Api::default(),
                client,
                token,
                &inside(folder, path),
            ),
        };
        match result {
            Ok(names) => Ok(names),
            Err(e) if missing(&e) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn document_files(&self, client: &Client, cfg: &Config) -> Result<Tags, String> {
        let doc = self.doc();
        let (slug, year) = years::split_doc(doc);
        let root = format!("{}/{slug}", layout::FOLDER);
        let mut tags = Tags::new();
        for name in self.list_at(client, &root, cfg)? {
            if name.ends_with(".json") {
                let path = format!("{root}/{name}");
                if let Some(found) = self.get_file(client, &path)? {
                    tags.insert(name, found);
                }
            }
        }
        let folder = format!("{root}/{year}");
        for name in self.list_at(client, &folder, cfg)? {
            if name.ends_with(".json") {
                let path = format!("{folder}/{name}");
                if let Some(found) = self.get_file(client, &path)? {
                    tags.insert(format!("{year}/{name}"), found);
                }
            }
        }
        Ok(tags)
    }

    fn convert_found(
        &self,
        client: &Client,
        path: &str,
        found: Found,
        key: &crypt::Key,
        encrypt: bool,
        cfg: &Config,
    ) -> Result<bool, String> {
        let (body, version) = found;
        let converted = crypt::convert_with_key(key, body.clone(), encrypt)
            .map_err(|e| format!("convert {path}: {e}"))?;
        if converted == body {
            return Ok(false);
        }
        let expect = version.map_or(Expect::Any, Expect::Version);
        match self.put_file(client, path, &converted, &expect, cfg) {
            Written::Done => Ok(true),
            Written::Conflict => Err(format!("conversion conflict: {path}")),
            Written::Failed => Err(format!("conversion write failed: {path}")),
        }
    }

    fn convert_file(
        &self,
        client: &Client,
        path: &str,
        key: &crypt::Key,
        encrypt: bool,
        cfg: &Config,
    ) -> Result<bool, String> {
        match self
            .get_file(client, path)
            .map_err(|e| format!("read {path}: {e}"))?
        {
            Some(found) => self.convert_found(client, path, found, key, encrypt, cfg),
            None => Ok(false),
        }
    }

    fn convert_document(
        &self,
        client: &Client,
        key: &crypt::Key,
        encrypt: bool,
        cfg: &Config,
    ) -> Result<(), String> {
        self.adopt(client, cfg).map_err(|e| format!("adopt: {e}"))?;
        let doc = self.doc().to_string();
        let mut changed = false;
        for (name, found) in self.document_files(client, cfg)? {
            changed |=
                self.convert_found(client, &file_path(&doc, &name), found, key, encrypt, cfg)?;
        }
        changed |= self.convert_file(client, &dav_filename(&doc), key, encrypt, cfg)?;
        forget(&(self.key(), doc.clone()));
        if changed && !self.write_marker(client, crate::webdav::now_ts(), cfg) {
            return Err(format!("marker update failed: {doc}"));
        }
        Ok(())
    }

    fn convert_index(
        &self,
        client: &Client,
        key: &crypt::Key,
        encrypt: bool,
        cfg: &Config,
    ) -> Result<(), String> {
        self.adopt(client, cfg).map_err(|e| format!("adopt: {e}"))?;
        self.convert_file(client, INDEX, key, encrypt, cfg)
            .map(|_| ())
    }

    fn backup_names(&self, client: &Client, cfg: &Config) -> Result<Vec<String>, String> {
        self.list_at(client, "backup", cfg)
    }

    fn convert_backups(
        &self,
        client: &Client,
        key: &crypt::Key,
        encrypt: bool,
        cfg: &Config,
    ) -> Result<(), String> {
        self.adopt(client, cfg).map_err(|e| format!("adopt: {e}"))?;
        for name in self.backup_names(client, cfg)? {
            if name.ends_with(".json") {
                self.convert_file(client, &format!("backup/{name}"), key, encrypt, cfg)?;
            }
        }
        Ok(())
    }

    fn files(&self, client: &Client) -> Result<Tags, String> {
        let doc = self.doc();
        let key = (self.key(), doc.to_string());
        let marker = self
            .get_file(client, &dav_marker_filename(doc))?
            .map(|(body, _)| body);
        if let Some(marker) = &marker
            && let Ok(seen) = SEEN.lock()
            && let Some((known, tags)) = seen.get(&key)
            && known == marker
        {
            return Ok(tags.clone());
        }
        let mut tags = self.fetch(client, &layout::names(doc))?;
        if !tags.contains_key(&layout::months_name(doc)) {
            tags.extend(self.fetch(client, &layout::old_names(doc))?);
        }
        if let Some(marker) = marker
            && let Ok(mut seen) = SEEN.lock()
        {
            seen.insert(key, (marker, tags.clone()));
        }
        Ok(tags)
    }

    fn fetch(&self, client: &Client, names: &[String]) -> Result<Tags, String> {
        let doc = self.doc();
        let mut tags = Tags::new();
        for batch in names.chunks(PARALLEL_READS) {
            let found: Vec<_> = std::thread::scope(|scope| {
                let reads: Vec<_> = batch
                    .iter()
                    .map(|name| scope.spawn(move || self.get_file(client, &file_path(doc, name))))
                    .collect();
                reads
                    .into_iter()
                    .map(|read| {
                        read.join()
                            .unwrap_or_else(|_| Err("read thread failed".to_string()))
                    })
                    .collect()
            });
            for (name, found) in batch.iter().zip(found) {
                if let Some(found) = found? {
                    tags.insert(name.clone(), found);
                }
            }
        }
        Ok(tags)
    }

    /// The document, `Ok(None)` when it is not there yet. A file the server does not
    /// have is taken from `fallback`, so that it never reads as a removal.
    pub fn read(&self, client: &Client, fallback: &str) -> Result<Option<Snapshot>, String> {
        let doc = self.doc();
        let tags = self.files(client)?;
        if tags.is_empty() {
            let old = self.get_file(client, &dav_filename(doc))?;
            return match old {
                Some((json, _)) => {
                    let json =
                        crypt::open_remote(json).map_err(|e| format!("decrypt {doc}: {e}"))?;
                    Ok(Some(Snapshot {
                        json,
                        tags,
                        legacy: true,
                    }))
                }
                None => Ok(None),
            };
        }
        let mut files = layout::split(doc, fallback).unwrap_or_default();
        let months = layout::months_name(doc);
        let legacy = !tags.contains_key(&months);
        // The monthly files of the server come before the fallback
        if legacy && layout::old_names(doc).iter().any(|n| tags.contains_key(n)) {
            files.remove(&months);
        }
        for (name, (text, _)) in &tags {
            let text = crypt::open_remote(text.clone())
                .map_err(|e| format!("decrypt {doc}/{name}: {e}"))?;
            files.insert(name.clone(), text);
        }
        Ok(Some(Snapshot {
            // An empty text is refused as unreadable by the merge
            json: layout::join(doc, &files).unwrap_or_default(),
            tags,
            legacy,
        }))
    }

    /// Write the files that changed. With `known`, only over what was seen there.
    pub fn write(
        &self,
        client: &Client,
        json: &str,
        known: Option<&Tags>,
        cfg: &Config,
    ) -> Written {
        let doc = self.doc();
        forget(&(self.key(), doc.to_string()));
        let Some(mut files) = layout::split(doc, json) else {
            return Written::Failed;
        };
        layout::set_name(&mut files, layout::profile_name(cfg, doc));
        for (name, body) in files {
            let expect = match known.map(|tags| tags.get(&name)) {
                None => Expect::Any,
                Some(None) => Expect::Absent,
                Some(Some((text, version))) => {
                    let decrypted = match crypt::open_remote(text.clone()) {
                        Ok(decrypted) => decrypted,
                        Err(e) => {
                            log_dav(cfg, &format!("decrypt {doc}/{name} failed: {e}"));
                            return Written::Failed;
                        }
                    };
                    if decrypted == body && crypt::is_encrypted(text) == crypt::remote_encrypt() {
                        continue;
                    }
                    version.clone().map_or(Expect::Any, Expect::Version)
                }
            };
            let body = match crypt::seal_remote(&body) {
                Ok(body) => body,
                Err(e) => {
                    log_dav(cfg, &format!("encrypt {doc}/{name} failed: {e}"));
                    return Written::Failed;
                }
            };
            match self.put_file(client, &file_path(doc, &name), &body, &expect, cfg) {
                Written::Done => {}
                other => return other,
            }
        }
        Written::Done
    }

    pub fn write_marker(&self, client: &Client, ts: u64, cfg: &Config) -> bool {
        match self {
            Target::Dav(dp) => dav_write_marker(client, dp, &marker_body(&dp.slug, ts)),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => put(
                client,
                token,
                &inside(folder, &dav_marker_filename(slug)),
                &marker_body(slug, ts),
                cfg,
            ),
            Target::OneDrive {
                token,
                slug,
                folder,
            } => onedrive_put(
                client,
                token,
                &inside(folder, &dav_marker_filename(slug)),
                &marker_body(slug, ts),
                cfg,
            ),
            Target::Google {
                token,
                slug,
                folder,
            } => google_put(
                client,
                token,
                &inside(folder, &dav_marker_filename(slug)),
                &marker_body(slug, ts),
                cfg,
            ),
        }
    }

    pub fn backup(&self, client: &Client, json: &str, cfg: &Config) {
        let json = match crypt::seal_remote(json) {
            Ok(json) => json,
            Err(e) => {
                log_dav(cfg, &format!("backup encryption failed: {e}"));
                return;
            }
        };
        let json = json.as_str();
        match self {
            Target::Dav(dp) => dav_backup_upload(client, dp, json, cfg),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => {
                let ts = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
                let name = format!("backup/oxycash_{slug}_{ts}.json");
                put(client, token, &inside(folder, &name), json, cfg);
                prune_dropbox(client, token, &inside(folder, "backup"), slug, cfg);
            }
            Target::OneDrive {
                token,
                slug,
                folder,
            } => {
                let ts = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
                let name = format!("backup/oxycash_{slug}_{ts}.json");
                onedrive_put(client, token, &inside(folder, &name), json, cfg);
                prune_onedrive(client, token, &inside(folder, "backup"), slug, cfg);
            }
            Target::Google {
                token,
                slug,
                folder,
            } => {
                let ts = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
                let name = format!("backup/oxycash_{slug}_{ts}.json");
                google_put(client, token, &inside(folder, &name), json, cfg);
                prune_google(client, token, &inside(folder, "backup"), slug, cfg);
            }
        }
    }

    /// `Ok(None)` when there is no index yet, `Err` when it cannot be read safely.
    pub fn read_index(
        &self,
        client: &Client,
        cfg: &Config,
    ) -> Result<Option<Vec<ProfileEntry>>, ()> {
        let found = self.get_file(client, INDEX).map_err(|e| {
            log_dav(cfg, &format!("profiles: read {INDEX} failed: {e}"));
        })?;
        match found {
            Some((text, _)) => {
                let text = crypt::open_remote(text).map_err(|e| {
                    log_dav(cfg, &format!("profiles: decrypt {INDEX} failed: {e}"));
                })?;
                parse_index(&text)
                    .map(Some)
                    .ok_or_else(|| log_dav(cfg, "profiles: parse err"))
            }
            None => Ok(None),
        }
    }

    pub fn write_index(&self, client: &Client, json: &str, cfg: &Config) {
        let json = match crypt::seal_remote(json) {
            Ok(json) => json,
            Err(e) => {
                log_dav(cfg, &format!("profiles: encrypt {INDEX} failed: {e}"));
                return;
            }
        };
        let json = json.as_str();
        match self {
            Target::Dav(dp) => {
                dav_write_index(client, dp, json, cfg);
            }
            Target::Dropbox { token, folder, .. } => {
                put(client, token, &inside(folder, INDEX), json, cfg);
            }
            Target::OneDrive { token, folder, .. } => {
                onedrive_put(client, token, &inside(folder, INDEX), json, cfg);
            }
            Target::Google { token, folder, .. } => {
                google_put(client, token, &inside(folder, INDEX), json, cfg);
            }
        }
    }

    /// Move the folder of a renamed profile.
    pub fn rename_folder(&self, client: &Client, new_slug: &str, cfg: &Config) {
        let (from, to) = (
            format!("{}/{}", layout::FOLDER, self.doc()),
            format!("{}/{new_slug}", layout::FOLDER),
        );
        match self {
            Target::Dav(dp) => dav_move_folder(client, dp, &from, &to, cfg),
            Target::Dropbox { token, folder, .. } => {
                let api = dropbox::Api::default();
                let (from, to) = (inside(folder, &from), inside(folder, &to));
                if let Err(e) = dropbox::rename(&api, client, token, &from, &to) {
                    log_dav(cfg, &format!("dropbox: move {from} failed: {e}"));
                }
            }
            Target::OneDrive { token, folder, .. } => {
                let api = onedrive::Api::default();
                let (from, to) = (inside(folder, &from), inside(folder, &to));
                if let Err(e) = onedrive::rename(&api, client, token, &from, &to) {
                    log_dav(cfg, &format!("onedrive: move {from} failed: {e}"));
                }
            }
            Target::Google { token, folder, .. } => {
                let api = google::Api::default();
                let (from, to) = (inside(folder, &from), inside(folder, &to));
                if let Err(e) = google::rename(&api, client, token, &from, &to) {
                    log_dav(cfg, &format!("google: move {from} failed: {e}"));
                }
            }
        }
    }

    /// Move the marker and the single file of earlier versions of a renamed profile.
    pub fn rename(&self, client: &Client, new_slug: &str, cfg: &Config) {
        match self {
            Target::Dav(dp) => dav_rename(dp, new_slug, cfg),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => {
                let api = dropbox::Api::default();
                for (from, to) in [
                    (dav_filename(slug), dav_filename(new_slug)),
                    (dav_marker_filename(slug), dav_marker_filename(new_slug)),
                ] {
                    let (from, to) = (inside(folder, &from), inside(folder, &to));
                    let moved = get(client, token, &from).and_then(|found| match found {
                        Some(text) => {
                            dropbox::upload(&api, client, token, &to, &text)?;
                            dropbox::delete(&api, client, token, &from)
                        }
                        None => Ok(()),
                    });
                    if let Err(e) = moved {
                        log_dav(cfg, &format!("dropbox: move {from} failed: {e}"));
                    }
                }
            }
            Target::OneDrive {
                token,
                slug,
                folder,
            } => {
                let api = onedrive::Api::default();
                for (from, to) in [
                    (dav_filename(slug), dav_filename(new_slug)),
                    (dav_marker_filename(slug), dav_marker_filename(new_slug)),
                ] {
                    let (from, to) = (inside(folder, &from), inside(folder, &to));
                    let moved = onedrive_get(client, token, &from).and_then(|found| match found {
                        Some(text) => {
                            onedrive::upload(&api, client, token, &to, &text)?;
                            onedrive::delete(&api, client, token, &from)
                        }
                        None => Ok(()),
                    });
                    if let Err(e) = moved {
                        log_dav(cfg, &format!("onedrive: move {from} failed: {e}"));
                    }
                }
            }
            Target::Google {
                token,
                slug,
                folder,
            } => {
                let api = google::Api::default();
                for (from, to) in [
                    (dav_filename(slug), dav_filename(new_slug)),
                    (dav_marker_filename(slug), dav_marker_filename(new_slug)),
                ] {
                    let (from, to) = (inside(folder, &from), inside(folder, &to));
                    let moved = google_get(client, token, &from).and_then(|found| match found {
                        Some(text) => {
                            google::upload(&api, client, token, &to, &text)?;
                            google::delete(&api, client, token, &from)
                        }
                        None => Ok(()),
                    });
                    if let Err(e) = moved {
                        log_dav(cfg, &format!("google: move {from} failed: {e}"));
                    }
                }
            }
        }
    }
}

pub fn convert_encryption(
    client: &Client,
    cfg: &Config,
    key: &crypt::Key,
    encrypt: bool,
) -> Result<(), String> {
    let mut docs = BTreeSet::new();
    let mut slugs = BTreeSet::new();
    for entry in cfg.entries() {
        slugs.insert(entry.slug.clone());
    }
    for target in cfg.targets(&cfg.active) {
        for slug in target.list_at(client, layout::FOLDER, cfg)? {
            if !slug.is_empty() && !slug.contains('/') && !slug.ends_with(".json") {
                slugs.insert(slug);
            }
        }
    }
    for slug in &slugs {
        for year in years::all() {
            docs.insert(years::doc(slug, year));
        }
    }
    for doc in docs {
        for target in cfg.targets(&doc) {
            target.convert_document(client, key, encrypt, cfg)?;
        }
    }
    for target in cfg.targets(&cfg.active) {
        target.convert_index(client, key, encrypt, cfg)?;
    }
    for slug in slugs {
        for target in cfg.targets(&slug) {
            target.convert_backups(client, key, encrypt, cfg)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropbox_replaces_the_main_webdav_but_not_the_second() {
        let mut cfg = Config {
            dav_url: "https://a".into(),
            dav_user: "u".into(),
            dav_pass: "p".into(),
            dav2_url: "https://b".into(),
            dav2_user: "u".into(),
            dav2_pass: "p".into(),
            dav2_enabled: true,
            ..Config::default()
        };
        assert!(matches!(
            cfg.targets("x")[..],
            [Target::Dav(_), Target::Dav(_)]
        ));
        cfg.dropbox_token = "t".into();
        assert!(matches!(
            cfg.targets("x")[..],
            [Target::Dropbox { .. }, Target::Dav(_)]
        ));
        assert!(Config::default().targets("x").is_empty());
    }

    #[test]
    fn onedrive_replaces_the_main_webdav_unless_dropbox_is_set() {
        let mut cfg = Config {
            dav_url: "https://a".into(),
            dav_user: "u".into(),
            dav_pass: "p".into(),
            onedrive_token: "t".into(),
            ..Config::default()
        };
        assert!(matches!(cfg.targets("x")[..], [Target::OneDrive { .. }]));
        cfg.dropbox_token = "t".into();
        assert!(matches!(cfg.targets("x")[..], [Target::Dropbox { .. }]));
    }

    #[test]
    fn google_comes_after_onedrive_and_replaces_the_main_webdav() {
        let mut cfg = Config {
            dav_url: "https://a".into(),
            dav_user: "u".into(),
            dav_pass: "p".into(),
            google_token: "t".into(),
            ..Config::default()
        };
        assert!(matches!(cfg.targets("x")[..], [Target::Google { .. }]));
        cfg.onedrive_token = "t".into();
        assert!(matches!(cfg.targets("x")[..], [Target::OneDrive { .. }]));
    }

    #[test]
    fn format_conversion_is_detected_without_rewriting_current_files() {
        let key = [19; 32];
        let encrypted = crypt::seal_with_key(&key, "secret").unwrap();
        let mut tags = Tags::new();
        tags.insert("encrypted".into(), (encrypted, None));
        assert!(!needs_conversion(&tags, true));
        assert!(needs_conversion(&tags, false));
        tags.insert("plain".into(), ("{}".into(), None));
        assert!(needs_conversion(&tags, true));
        assert!(needs_conversion(&tags, false));
    }

    #[test]
    fn conversion_encrypts_and_restores_remote_files() -> Result<(), Box<dyn std::error::Error>> {
        let server = crate::test_dav::Server::start()?;
        let cfg = crate::sync_tests::config(&server, "remote-conversion");
        let client = crate::webdav::make_client()?;
        let key = [17; 32];
        let json = r#"{"months":{},"categories":["private"]}"#;
        let mut original = std::collections::BTreeMap::new();
        {
            let mut store = server.store();
            for (name, body) in layout::split("default", json).unwrap_or_default() {
                let path = format!("/oxycash/profiles/default/{name}");
                store.put(&path, &body);
                original.insert(path, body);
            }
            for path in [
                "/oxycash/oxycash_default.json".to_string(),
                "/oxycash/oxycash_profiles.json".to_string(),
                "/oxycash/backup/oxycash_default_2026-01-01_000000.json".to_string(),
            ] {
                let body = if path.ends_with("profiles.json") {
                    crate::profiles::index_json(&cfg.entries())
                } else {
                    json.to_string()
                };
                store.put(&path, &body);
                original.insert(path, body);
            }
        }

        convert_encryption(&client, &cfg, &key, true).map_err(|e| format!("encrypt: {e}"))?;
        let encrypted: std::collections::BTreeMap<String, String> = server
            .store()
            .files
            .iter()
            .filter(|(path, _)| !path.ends_with(".sync.json"))
            .map(|(path, (body, _))| (path.clone(), body.clone()))
            .collect();
        assert_eq!(encrypted.len(), original.len());
        assert!(
            server
                .paths()
                .iter()
                .any(|path| path.ends_with(".sync.json"))
        );
        for (path, body) in &encrypted {
            assert!(crypt::is_encrypted(body), "{path}");
            assert!(!body.contains("private"), "{path}");
        }

        assert!(convert_encryption(&client, &cfg, &[18; 32], true).is_err());
        assert!(convert_encryption(&client, &cfg, &[18; 32], false).is_err());
        let after_wrong_key: std::collections::BTreeMap<String, String> = server
            .store()
            .files
            .iter()
            .filter(|(path, _)| !path.ends_with(".sync.json"))
            .map(|(path, (body, _))| (path.clone(), body.clone()))
            .collect();
        assert_eq!(after_wrong_key, encrypted);

        convert_encryption(&client, &cfg, &key, false).map_err(|e| format!("decrypt: {e}"))?;
        let restored: std::collections::BTreeMap<String, String> = server
            .store()
            .files
            .iter()
            .filter(|(path, _)| !path.ends_with(".sync.json"))
            .map(|(path, (body, _))| (path.clone(), body.clone()))
            .collect();
        assert_eq!(restored, original);
        Ok(())
    }
}

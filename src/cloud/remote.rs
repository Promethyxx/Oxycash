// oxycash-rs - remote.rs
// The places a profile is synchronised to: the main service (WebDAV, Dropbox, OneDrive or Google Drive) and WebDAV 2.
use crate::error::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::cloud::dropbox::{self, Found, Mode};
use crate::cloud::google;
use crate::cloud::onedrive;
use crate::cloud::webdav::{
    dav_adopt_folder, dav_backup_upload, dav_move_folder, dav_read, dav_read_index, dav_rename,
    dav_versions, dav_write, dav_write_index, dav_write_marker, log_dav,
};
use crate::layout;
use crate::profiles::{ProfileEntry, parse_index};
use crate::security::crypt;
use crate::security::seal;
use crate::settings::{
    Config, DavProfile, dav_filename, dav_marker_filename, excess_backups, old_folder,
};
use crate::shared;
use crate::years;

const INDEX: &str = "oxycash_profiles.json";

const PARALLEL_READS: usize = 7;

pub enum Expect {
    Any,
    Absent,
    Version(String),
}

/// Name of the files holding what was last read from a server, before the server's mark.
pub const SEEN_FILE: &str = "seen_";

impl Cache {
    fn tags(&self) -> Tags {
        self.files
            .iter()
            .map(|(name, known)| (name.clone(), known.found.clone()))
            .collect()
    }
}

/// The version and the content of each file of a document, as last seen on a server.
pub type Tags = BTreeMap<String, Found>;

/// A document as a server holds it.
pub struct Snapshot {
    pub json: String,
    pub tags: Tags,
    /// Still in the format of an earlier version
    pub legacy: bool,
    /// Written by a later version, to be left as it is
    pub newer: bool,
    /// Encrypted with a passphrase this device does not have
    pub sealed: bool,
}

/// A file as last read, with the version the folder listing gave for it then.
#[derive(Clone, Serialize, Deserialize)]
struct Known {
    listed: Option<String>,
    found: Found,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Cache {
    /// Only trusted within one run: a folder listing is checked after a restart
    #[serde(skip)]
    marker: Option<String>,
    files: BTreeMap<String, Known>,
}

/// Spares reading again the files that did not change. Also kept on disk.
static SEEN: Mutex<BTreeMap<(String, String), Cache>> = Mutex::new(BTreeMap::new());

/// Documents whose next read ignores the listings, after a refused write.
static DOUBTED: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

/// The version of each file of the folders that have any.
struct Listing {
    folders: BTreeSet<String>,
    versions: BTreeMap<String, Option<String>>,
}

impl Listing {
    fn absent(&self, name: &str) -> bool {
        let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
        self.folders.contains(folder) && !self.versions.contains_key(name)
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

fn get(client: &Client, token: &str, name: &str) -> Result<Option<String>, Error> {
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

fn onedrive_get(client: &Client, token: &str, name: &str) -> Result<Option<String>, Error> {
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

fn google_get(client: &Client, token: &str, name: &str) -> Result<Option<String>, Error> {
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

/// Never twice the same, so that a new write is always noticed.
fn marker_body(slug: &str, ts: u64) -> String {
    let id = jiff::Timestamp::now().as_nanosecond().to_string();
    serde_json::json!({ "ts": ts, "id": id, "app": "Oxycash", "profile": slug }).to_string()
}

fn slug_of(doc: &str) -> &str {
    years::split_doc(doc).0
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
    pub fn adopt(&self, client: &Client, cfg: &Config) -> Result<(), Error> {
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
            .map_err(|e| e.context("dropbox"))?,
            // OneDrive and Google Drive were added after the folder was renamed
            Target::OneDrive { .. } | Target::Google { .. } => {}
        }
        if let Ok(mut adopted) = ADOPTED.lock() {
            adopted.insert(key);
        }
        Ok(())
    }

    pub fn document(&self) -> &str {
        self.doc()
    }

    fn doc(&self) -> &str {
        match self {
            Target::Dav(dp) => &dp.slug,
            Target::Dropbox { slug, .. }
            | Target::OneDrive { slug, .. }
            | Target::Google { slug, .. } => slug,
        }
    }

    fn get_file(&self, client: &Client, path: &str) -> Result<Option<Found>, Error> {
        match self {
            Target::Dav(dp) => dav_read(client, dp, path),
            Target::Dropbox { token, folder, .. } => dropbox::download(
                &dropbox::Api::default(),
                client,
                token,
                &inside(folder, path),
            )
            .map_err(|e| e.context("dropbox")),
            Target::OneDrive { token, folder, .. } => onedrive::download(
                &onedrive::Api::default(),
                client,
                token,
                &inside(folder, path),
            )
            .map_err(|e| e.context("onedrive")),
            Target::Google { token, folder, .. } => google::download(
                &google::Api::default(),
                client,
                token,
                &inside(folder, path),
            )
            .map_err(|e| e.context("google")),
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

    fn versions(
        &self,
        client: &Client,
        folder: &str,
    ) -> Result<Vec<(String, Option<String>)>, Error> {
        match self {
            Target::Dav(dp) => dav_versions(client, dp, folder),
            Target::Dropbox {
                token,
                folder: root,
                ..
            } => dropbox::versions(
                &dropbox::Api::default(),
                client,
                token,
                &inside(root, folder),
            ),
            Target::OneDrive {
                token,
                folder: root,
                ..
            } => onedrive::versions(
                &onedrive::Api::default(),
                client,
                token,
                &inside(root, folder),
            ),
            Target::Google {
                token,
                folder: root,
                ..
            } => google::versions(
                &google::Api::default(),
                client,
                token,
                &inside(root, folder),
            ),
        }
    }

    /// `None` when the server cannot say, every file is then read.
    fn listing(&self, client: &Client) -> Option<Listing> {
        let doc = self.doc();
        let folders: BTreeSet<String> = layout::names(doc)
            .iter()
            .map(|name| name.rsplit_once('/').map_or("", |(f, _)| f).to_string())
            .collect();
        let mut listing = Listing {
            folders: BTreeSet::new(),
            versions: BTreeMap::new(),
        };
        for folder in folders {
            let path = file_path(doc, &folder);
            let entries = self.versions(client, path.trim_end_matches('/')).ok()?;
            for (name, version) in entries {
                let name = inside(&folder, &name);
                if layout::names(doc).contains(&name) || layout::old_names(doc).contains(&name) {
                    listing.folders.insert(folder.clone());
                    listing.versions.insert(name, version);
                }
            }
        }
        Some(listing)
    }

    /// Where the files last read from this server are kept.
    fn cache_file(&self, cfg: &Config) -> PathBuf {
        shared::sync_dir(cfg, self.doc()).join(format!(
            "{}{}.json",
            SEEN_FILE,
            shared::target_id(self)
        ))
    }

    fn cached(&self, cfg: &Config) -> Cache {
        let key = (self.key(), self.doc().to_string());
        if let Some(cache) = SEEN.lock().ok().and_then(|seen| seen.get(&key).cloned()) {
            return cache;
        }
        crypt::read(&self.cache_file(cfg))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn remember(&self, cfg: &Config, cache: Cache) {
        let path = self.cache_file(cfg);
        // Only for a profile that is here
        if layout::profile_dir(cfg, years::split_doc(self.doc()).0).is_dir()
            && let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_ok()
            && let Ok(text) = serde_json::to_string(&cache)
            && crypt::read(&path).ok().as_ref() != Some(&text)
            && let Err(e) = crypt::write(years::split_doc(self.doc()).0, &path, &text)
        {
            log_dav(cfg, &format!("sync: keep server versions failed: {e}"));
        }
        if let Ok(mut seen) = SEEN.lock() {
            seen.insert((self.key(), self.doc().to_string()), cache);
        }
    }

    /// As after a restart.
    #[cfg(test)]
    pub(crate) fn forget_memory(&self) {
        if let Ok(mut seen) = SEEN.lock() {
            seen.remove(&(self.key(), self.doc().to_string()));
        }
    }

    fn files(&self, client: &Client, cfg: &Config) -> Result<Tags, Error> {
        let doc = self.doc();
        let key = (self.key(), doc.to_string());
        let mut cache = self.cached(cfg);
        let doubted = DOUBTED.lock().is_ok_and(|mut doubted| doubted.remove(&key));
        let listing = if doubted { None } else { self.listing(client) };
        let mut marker = None;
        if listing.is_none() {
            marker = self
                .get_file(client, &dav_marker_filename(doc))?
                .map(|(body, _)| body);
            if !doubted && marker.is_some() && cache.marker == marker {
                return Ok(cache.tags());
            }
            cache.files.clear();
        }
        let mut tags = self.read_changed(client, &layout::names(doc), &cache, listing.as_ref())?;
        if layout::incomplete(doc, |name| tags.contains_key(name)) {
            let old =
                self.read_changed(client, &layout::old_names(doc), &cache, listing.as_ref())?;
            tags.extend(old);
        }
        cache.marker = marker;
        cache.files = tags
            .iter()
            .map(|(name, found)| {
                let listed = listing
                    .as_ref()
                    .and_then(|l| l.versions.get(name).cloned().flatten());
                let found = found.clone();
                (name.clone(), Known { listed, found })
            })
            .collect();
        self.remember(cfg, cache);
        Ok(tags)
    }

    fn read_changed(
        &self,
        client: &Client,
        names: &[String],
        cache: &Cache,
        listing: Option<&Listing>,
    ) -> Result<Tags, Error> {
        let mut tags = Tags::new();
        let mut wanted = Vec::new();
        for name in names {
            let listed = listing.and_then(|l| l.versions.get(name).cloned().flatten());
            match cache.files.get(name) {
                _ if listing.is_some_and(|l| l.absent(name)) => {}
                Some(known) if listed.is_some() && known.listed == listed => {
                    tags.insert(name.clone(), known.found.clone());
                }
                _ => wanted.push(name.clone()),
            }
        }
        tags.extend(self.fetch(client, &wanted)?);
        Ok(tags)
    }

    fn fetch(&self, client: &Client, names: &[String]) -> Result<Tags, Error> {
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
                            .unwrap_or_else(|_| Err(Error::from("read thread failed".to_string())))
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
    pub fn read(
        &self,
        client: &Client,
        cfg: &Config,
        fallback: &str,
    ) -> Result<Option<Snapshot>, Error> {
        let doc = self.doc();
        let tags = self.files(client, cfg)?;
        if tags.is_empty() {
            let old = self.get_file(client, &dav_filename(doc))?;
            return Ok(old.map(|(content, _)| {
                let opened = seal::open(slug_of(doc), &content);
                Snapshot {
                    sealed: opened.is_none(),
                    json: opened.map(|o| o.text).unwrap_or_default(),
                    tags,
                    legacy: true,
                    newer: false,
                }
            }));
        }
        let mut files = layout::split(doc, fallback).unwrap_or_default();
        let missing: Vec<String> = layout::names(doc)
            .into_iter()
            .filter(|name| !tags.contains_key(name))
            .collect();
        let mut legacy = layout::incomplete(doc, |name| tags.contains_key(name));
        let (mut newer, mut sealed) = (false, false);
        for (name, (content, _)) in &tags {
            let Some(opened) = seal::open(slug_of(doc), content) else {
                sealed = true;
                continue;
            };
            newer |= layout::is_newer(&opened.text);
            // Written again, in the form the profile now asks for
            legacy |= opened.stale;
            files.insert(name.clone(), opened.text);
        }
        // What an earlier version left on the server comes before the fallback
        let json =
            layout::gather(doc, &mut files, &missing).and_then(|()| layout::join(doc, &files));
        Ok(Some(Snapshot {
            // An empty text is refused as unreadable by the merge
            json: json.filter(|_| !sealed).unwrap_or_default(),
            tags,
            legacy,
            newer,
            sealed,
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
        let key = (self.key(), doc.to_string());
        if let Ok(mut seen) = SEEN.lock()
            && let Some(cache) = seen.get_mut(&key)
        {
            cache.marker = None;
        }
        let Some(mut files) = layout::split(doc, json) else {
            return Written::Failed;
        };
        layout::set_name(&mut files, layout::profile_name(cfg, doc));
        for (name, body) in files {
            let up_to_date = |content: &str| {
                seal::open(slug_of(doc), content).is_some_and(|o| !o.stale && o.text == body)
            };
            let expect = match known.map(|tags| tags.get(&name)) {
                None => Expect::Any,
                Some(None) => Expect::Absent,
                Some(Some((content, _))) if up_to_date(content) => continue,
                Some(Some((_, version))) => version.clone().map_or(Expect::Any, Expect::Version),
            };
            let Some(sent) = seal::seal(slug_of(doc), &body) else {
                return Written::Failed;
            };
            match self.put_file(client, &file_path(doc, &name), &sent, &expect, cfg) {
                Written::Done => {}
                other => {
                    if let Ok(mut doubted) = DOUBTED.lock() {
                        doubted.insert(key);
                    }
                    return other;
                }
            }
        }
        Written::Done
    }

    pub fn write_marker(&self, client: &Client, ts: u64, cfg: &Config) {
        match self {
            Target::Dav(dp) => {
                dav_write_marker(client, dp, &marker_body(&dp.slug, ts));
            }
            Target::Dropbox {
                token,
                slug,
                folder,
            } => {
                put(
                    client,
                    token,
                    &inside(folder, &dav_marker_filename(slug)),
                    &marker_body(slug, ts),
                    cfg,
                );
            }
            Target::OneDrive {
                token,
                slug,
                folder,
            } => {
                onedrive_put(
                    client,
                    token,
                    &inside(folder, &dav_marker_filename(slug)),
                    &marker_body(slug, ts),
                    cfg,
                );
            }
            Target::Google {
                token,
                slug,
                folder,
            } => {
                google_put(
                    client,
                    token,
                    &inside(folder, &dav_marker_filename(slug)),
                    &marker_body(slug, ts),
                    cfg,
                );
            }
        }
    }

    pub fn backup(&self, client: &Client, json: &str, cfg: &Config) {
        let Some(sealed) = seal::seal(slug_of(self.doc()), json) else {
            log_dav(cfg, "backup: cannot encrypt, nothing sent");
            return;
        };
        let json = sealed.as_str();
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
        match self {
            Target::Dav(dp) => dav_read_index(client, dp, cfg),
            Target::Dropbox { token, folder, .. } => {
                let text = get(client, token, &inside(folder, INDEX))
                    .map_err(|e| log_dav(cfg, &format!("profiles: dropbox: {e}")))?;
                match text {
                    Some(text) => parse_index(&text)
                        .map(Some)
                        .ok_or_else(|| log_dav(cfg, "profiles: parse err")),
                    None => Ok(None),
                }
            }
            Target::OneDrive { token, folder, .. } => {
                let text = onedrive_get(client, token, &inside(folder, INDEX))
                    .map_err(|e| log_dav(cfg, &format!("profiles: onedrive: {e}")))?;
                match text {
                    Some(text) => parse_index(&text)
                        .map(Some)
                        .ok_or_else(|| log_dav(cfg, "profiles: parse err")),
                    None => Ok(None),
                }
            }
            Target::Google { token, folder, .. } => {
                let text = google_get(client, token, &inside(folder, INDEX))
                    .map_err(|e| log_dav(cfg, &format!("profiles: google: {e}")))?;
                match text {
                    Some(text) => parse_index(&text)
                        .map(Some)
                        .ok_or_else(|| log_dav(cfg, "profiles: parse err")),
                    None => Ok(None),
                }
            }
        }
    }

    pub fn write_index(&self, client: &Client, json: &str, cfg: &Config) {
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
}

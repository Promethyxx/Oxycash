use super::{
    Cache, DOUBTED, Expect, Known, Listing, PARALLEL_READS, SEEN, SEEN_FILE, Snapshot, Tags,
    Target, Written, file_path, inside, slug_of,
};
use crate::cloud::dropbox::{self, Found, Mode};
use crate::cloud::webdav::{dav_read, dav_versions, dav_write, log_dav};
use crate::cloud::{google, onedrive};
use crate::error::Error;
use crate::security::{crypt, seal};
use crate::settings::{Config, dav_filename, dav_marker_filename};
use crate::{layout, shared, years};
use reqwest::blocking::Client;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

impl Target {
    pub(super) fn get_file(&self, client: &Client, path: &str) -> Result<Option<Found>, Error> {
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

    pub(super) fn put_file(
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

    pub(super) fn versions(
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
    pub(super) fn listing(&self, client: &Client) -> Option<Listing> {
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
    pub(super) fn cache_file(&self, cfg: &Config) -> PathBuf {
        shared::sync_dir(cfg, self.doc()).join(format!(
            "{}{}.json",
            SEEN_FILE,
            shared::target_id(self)
        ))
    }

    pub(super) fn cached(&self, cfg: &Config) -> Cache {
        let key = (self.key(), self.doc().to_string());
        if let Some(cache) = SEEN.lock().ok().and_then(|seen| seen.get(&key).cloned()) {
            return cache;
        }
        crypt::read(&self.cache_file(cfg))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub(super) fn remember(&self, cfg: &Config, cache: Cache) {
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

    pub(super) fn files(&self, client: &Client, cfg: &Config) -> Result<Tags, Error> {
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

    pub(super) fn read_changed(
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

    pub(super) fn fetch(&self, client: &Client, names: &[String]) -> Result<Tags, Error> {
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
}

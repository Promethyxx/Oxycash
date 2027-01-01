// oxycash-rs - remote.rs
// The places a profile is synchronised to: the main service (WebDAV, Dropbox, OneDrive or Google Drive) and WebDAV 2.
use crate::error::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cloud::dropbox::Found;
use crate::cloud::webdav::dav_adopt_folder;
use crate::layout::SEEN_FILE;
use crate::settings::Service;
use crate::settings::{Config, DavProfile, data_folder, old_folder};

mod files;
mod helpers;
mod index;
use helpers::{file_path, get, inside, marker_body, prune, put, slug_of};

impl Config {
    /// Where a profile is synchronised: the main service first, then WebDAV 2.
    pub fn targets(&self, slug: &str) -> Vec<Target> {
        let mut targets = Vec::new();
        if let Some(account) = self.account() {
            targets.push(Target::Cloud {
                service: account.service,
                token: account.token.clone(),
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
}

/// What a reference copy belongs to. It has to stay the same from one run and one build to
/// the next, so it holds no sign-in token.
pub fn target_id(target: &Target) -> String {
    let name = match target {
        Target::Dav(_) => target.key(),
        Target::Cloud {
            service, folder, ..
        } => format!("{} {folder}", service.name()),
    };
    let digest = Sha256::digest(name.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

const INDEX: &str = "oxycash_profiles.json";

const PARALLEL_READS: usize = 7;

pub enum Expect {
    Any,
    Absent,
    Version(String),
}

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
    Cloud {
        service: Service,
        token: String,
        slug: String,
        folder: String,
    },
}

impl Target {
    /// Tells apart the places a reference copy can come from.
    pub fn key(&self) -> String {
        match self {
            Target::Dav(dp) => format!("{} {} {}", dp.dav_url, dp.dav_user, old_folder(&dp.folder)),
            Target::Cloud { token, folder, .. } => format!("{token} {}", old_folder(folder)),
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
            Target::Cloud {
                service,
                token,
                folder,
                ..
            } => service
                .drive()
                .adopt(client, token, &old_folder(folder), folder)
                .map_err(|e| e.context(service.name()))?,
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
            Target::Cloud { slug, .. } => slug,
        }
    }
}

#[cfg(test)]
mod tests;

// oxycash-rs - remote.rs
// The places a profile is synchronised to: the main service (WebDAV, Dropbox, OneDrive or Google Drive) and WebDAV 2.
use crate::error::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::cloud::dropbox::{self, Found};
use crate::cloud::webdav::dav_adopt_folder;
use crate::settings::{Config, DavProfile, old_folder};

mod drive;
mod files;
mod index;
use drive::{
    file_path, get, google_get, google_put, inside, marker_body, onedrive_get, onedrive_put,
    prune_dropbox, prune_google, prune_onedrive, put, slug_of,
};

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
}

#[cfg(test)]
mod tests;

// oxycash-rs - remote.rs
// The places a profile is synchronised to: the main service (WebDAV or Dropbox) and WebDAV 2.
use reqwest::blocking::Client;

use crate::config::{Config, DavProfile, dav_filename, dav_marker_filename};
use crate::crypt;
use crate::dropbox::{self, Found, Mode};
use crate::profiles::{ProfileEntry, parse_index};
use crate::webdav::{
    dav_backup_purge, dav_backup_upload, dav_read, dav_read_index, dav_rename, dav_write,
    dav_write_index, dav_write_marker, log_dav,
};

const INDEX: &str = "oxycash_profiles.json";

pub enum Expect {
    Any,
    Absent,
    Version(String),
}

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

fn get(client: &Client, token: &str, name: &str) -> Result<Option<String>, String> {
    let found = dropbox::download(&dropbox::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

fn inside(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// The remote copy travels encrypted when the master password is on. `None` means
/// the files cannot follow: nothing must be sent.
fn payload(json: &str) -> Option<String> {
    if crypt::enabled() {
        crypt::seal_text(json)
    } else {
        Some(json.to_string())
    }
}

/// The remote copy as readable text, `Err` when it is encrypted and no key is open.
fn readable(text: String) -> Result<String, String> {
    if crypt::sealed(&text) {
        crypt::open_text(&text).ok_or_else(|| "unreadable remote copy".into())
    } else {
        Ok(text)
    }
}

fn marker_body(slug: &str, ts: u64) -> String {
    serde_json::json!({ "ts": ts, "app": "Oxycash", "profile": slug }).to_string()
}

impl Target {
    /// Tells apart the places a reference copy can come from.
    pub fn key(&self) -> String {
        match self {
            Target::Dav(dp) => format!("{} {} {}", dp.dav_url, dp.dav_user, dp.folder),
            Target::Dropbox { token, folder, .. } => format!("{token} {folder}"),
        }
    }

    /// The profile and its version. `Ok(None)` when it is not there yet.
    pub fn read(&self, client: &Client) -> Result<Option<Found>, String> {
        match self {
            Target::Dav(dp) => dav_read(client, dp)?
                .map(|(text, version)| readable(text).map(|text| (text, version)))
                .transpose(),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => dropbox::download(
                &dropbox::Api::default(),
                client,
                token,
                &inside(folder, &dav_filename(slug)),
            )
            .and_then(|found| {
                found
                    .map(|(text, version)| readable(text).map(|text| (text, version)))
                    .transpose()
            })
            .map_err(|e| format!("dropbox: {e}")),
        }
    }

    pub fn write(&self, client: &Client, json: &str, expect: &Expect, cfg: &Config) -> Written {
        let Some(sealed) = payload(json) else {
            return Written::Failed;
        };
        match self {
            Target::Dav(dp) => dav_write(client, dp, &sealed, expect, cfg),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => {
                let mode = match expect {
                    Expect::Any => Mode::Overwrite,
                    Expect::Absent => Mode::Add,
                    Expect::Version(rev) => Mode::Update(rev),
                };
                let name = inside(folder, &dav_filename(slug));
                let api = dropbox::Api::default();
                match dropbox::replace(&api, client, token, &name, &sealed, mode) {
                    Ok(true) => Written::Done,
                    Ok(false) => Written::Conflict,
                    Err(e) => {
                        log_dav(cfg, &format!("dropbox: upload {name} failed: {e}"));
                        Written::Failed
                    }
                }
            }
        }
    }

    pub fn write_marker(&self, client: &Client, ts: u64, cfg: &Config) {
        match self {
            Target::Dav(dp) => {
                dav_write_marker(client, dp, ts);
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
        }
    }

    pub fn backup(&self, client: &Client, json: &str, cfg: &Config) {
        let Some(sealed) = payload(json) else {
            return;
        };
        match self {
            Target::Dav(dp) => {
                dav_backup_upload(client, dp, &sealed, cfg);
                dav_backup_purge(client, dp, cfg);
            }
            Target::Dropbox {
                token,
                slug,
                folder,
            } => {
                let ts = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
                let name = format!("backup/oxycash_{slug}_{ts}.json");
                put(client, token, &inside(folder, &name), &sealed, cfg);
                dropbox::backup_purge(client, token, &inside(folder, "backup"), cfg);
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
        }
    }

    /// Move the data and marker files of a renamed profile.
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
}

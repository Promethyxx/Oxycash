// oxycash-rs - remote.rs
// The places a profile is synchronised to: the main service (WebDAV or Dropbox) and WebDAV 2.
use reqwest::blocking::Client;

use crate::config::{Config, DavProfile, dav_filename, dav_marker_filename};
use crate::dropbox;
use crate::model::AppData;
use crate::profiles::{ProfileEntry, is_empty_data, parse_index};
use crate::webdav::{
    ConnectResult, dav_backup_upload, dav_connect, dav_read_index, dav_read_marker, dav_rename,
    dav_save, dav_write_index, dav_write_marker, log_dav,
};

const INDEX: &str = "oxycash_profiles.json";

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
    dropbox::download(&dropbox::Api::default(), client, token, name)
}

fn inside(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

fn marker_body(slug: &str, ts: u64) -> String {
    serde_json::json!({ "ts": ts, "app": "Oxycash", "profile": slug }).to_string()
}

fn marker_ts(text: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get("ts").and_then(|t| t.as_u64()))
        .unwrap_or(0)
}

impl Target {
    pub fn connect(&self, client: &Client, local_json: &str, cfg: &Config) -> ConnectResult {
        match self {
            Target::Dav(dp) => dav_connect(client, dp, local_json, cfg),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => match get(client, token, &inside(folder, &dav_filename(slug))) {
                Ok(Some(text)) => match AppData::from_json(&text) {
                    Ok(data) => ConnectResult::Loaded(Box::new(data)),
                    Err(e) => ConnectResult::Failed(format!("parse err: {e}")),
                },
                Ok(None) if is_empty_data(local_json) => ConnectResult::Pushed,
                Ok(None) if self.save(client, local_json, cfg) => ConnectResult::Pushed,
                Ok(None) => ConnectResult::Failed("first push failed".into()),
                Err(e) => ConnectResult::Failed(format!("dropbox: {e}")),
            },
        }
    }

    pub fn save(&self, client: &Client, json: &str, cfg: &Config) -> bool {
        match self {
            Target::Dav(dp) => dav_save(client, dp, json, cfg),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => put(
                client,
                token,
                &inside(folder, &dav_filename(slug)),
                json,
                cfg,
            ),
        }
    }

    pub fn read_marker(&self, client: &Client) -> u64 {
        match self {
            Target::Dav(dp) => dav_read_marker(client, dp),
            Target::Dropbox {
                token,
                slug,
                folder,
            } => get(client, token, &inside(folder, &dav_marker_filename(slug)))
                .ok()
                .flatten()
                .map_or(0, |text| marker_ts(&text)),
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
    fn marker_keeps_its_timestamp() {
        assert_eq!(marker_ts(&marker_body("a\"b", 42)), 42);
        assert_eq!(marker_ts("not json"), 0);
    }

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

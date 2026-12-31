use super::{
    INDEX, Target, get, google_get, google_put, inside, marker_body, onedrive_get, onedrive_put,
    prune_dropbox, prune_google, prune_onedrive, put, slug_of,
};
use crate::cloud::dropbox::{self};
use crate::cloud::webdav::{
    dav_backup_upload, dav_move_folder, dav_read_index, dav_rename, dav_write_index,
    dav_write_marker, log_dav,
};
use crate::cloud::{google, onedrive};
use crate::layout;
use crate::profiles::{ProfileEntry, parse_index};
use crate::security::seal;
use crate::settings::{Config, dav_filename, dav_marker_filename};
use reqwest::blocking::Client;

impl Target {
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

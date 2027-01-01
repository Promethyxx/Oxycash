use super::{INDEX, Target, get, inside, marker_body, prune, put, slug_of};
use crate::cloud::webdav::{
    dav_backup_upload, dav_move_folder, dav_read_index, dav_rename, dav_write_index,
    dav_write_marker,
};
use crate::layout;
use crate::profiles::{ProfileEntry, parse_index};
use crate::security::seal;
use crate::settings::log_dav;
use crate::settings::{Config, dav_filename, dav_marker_filename};
use reqwest::blocking::Client;

impl Target {
    pub fn write_marker(&self, client: &Client, ts: u64, cfg: &Config) {
        match self {
            Target::Dav(dp) => {
                dav_write_marker(client, dp, &marker_body(&dp.slug, ts));
            }
            Target::Cloud {
                service,
                token,
                slug,
                folder,
            } => put(
                *service,
                client,
                token,
                &inside(folder, &dav_marker_filename(slug)),
                &marker_body(slug, ts),
                cfg,
            ),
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
            Target::Cloud {
                service,
                token,
                slug,
                folder,
            } => {
                let ts = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H%M%S");
                let name = format!("backup/oxycash_{slug}_{ts}.json");
                put(*service, client, token, &inside(folder, &name), json, cfg);
                prune(
                    *service,
                    client,
                    token,
                    &inside(folder, "backup"),
                    slug,
                    cfg,
                );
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
            Target::Cloud {
                service,
                token,
                folder,
                ..
            } => {
                let label = service.name();
                let text = get(*service, client, token, &inside(folder, INDEX))
                    .map_err(|e| log_dav(cfg, &format!("profiles: {label}: {e}")))?;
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
            Target::Cloud {
                service,
                token,
                folder,
                ..
            } => put(*service, client, token, &inside(folder, INDEX), json, cfg),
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
            Target::Cloud {
                service,
                token,
                folder,
                ..
            } => {
                let (from, to) = (inside(folder, &from), inside(folder, &to));
                if let Err(e) = service.drive().rename(client, token, &from, &to) {
                    log_dav(cfg, &format!("{}: move {from} failed: {e}", service.name()));
                }
            }
        }
    }

    /// Move the marker and the single file of earlier versions of a renamed profile.
    pub fn rename(&self, client: &Client, new_slug: &str, cfg: &Config) {
        match self {
            Target::Dav(dp) => dav_rename(dp, new_slug, cfg),
            Target::Cloud {
                service,
                token,
                slug,
                folder,
            } => {
                let drive = service.drive();
                for (from, to) in [
                    (dav_filename(slug), dav_filename(new_slug)),
                    (dav_marker_filename(slug), dav_marker_filename(new_slug)),
                ] {
                    let (from, to) = (inside(folder, &from), inside(folder, &to));
                    let moved = get(*service, client, token, &from).and_then(|found| match found {
                        Some(text) => {
                            drive.upload(client, token, &to, &text)?;
                            drive.delete(client, token, &from)
                        }
                        None => Ok(()),
                    });
                    if let Err(e) = moved {
                        log_dav(cfg, &format!("{}: move {from} failed: {e}", service.name()));
                    }
                }
            }
        }
    }
}

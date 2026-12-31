use crate::cloud::dropbox::{self};
use crate::cloud::webdav::log_dav;
use crate::cloud::{google, onedrive};
use crate::error::Error;
use crate::settings::{Config, excess_backups};
use crate::{layout, years};
use reqwest::blocking::Client;

pub(super) fn put(client: &Client, token: &str, name: &str, body: &str, cfg: &Config) -> bool {
    let api = dropbox::Api::default();
    match dropbox::upload(&api, client, token, name, body) {
        Ok(()) => true,
        Err(e) => {
            log_dav(cfg, &format!("dropbox: upload {name} failed: {e}"));
            false
        }
    }
}

pub(super) fn prune_dropbox(client: &Client, token: &str, folder: &str, doc: &str, cfg: &Config) {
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

pub(super) fn get(client: &Client, token: &str, name: &str) -> Result<Option<String>, Error> {
    let found = dropbox::download(&dropbox::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

pub(super) fn onedrive_put(
    client: &Client,
    token: &str,
    name: &str,
    body: &str,
    cfg: &Config,
) -> bool {
    let api = onedrive::Api::default();
    match onedrive::upload(&api, client, token, name, body) {
        Ok(()) => true,
        Err(e) => {
            log_dav(cfg, &format!("onedrive: upload {name} failed: {e}"));
            false
        }
    }
}

pub(super) fn prune_onedrive(client: &Client, token: &str, folder: &str, doc: &str, cfg: &Config) {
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

pub(super) fn onedrive_get(
    client: &Client,
    token: &str,
    name: &str,
) -> Result<Option<String>, Error> {
    let found = onedrive::download(&onedrive::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

pub(super) fn google_put(
    client: &Client,
    token: &str,
    name: &str,
    body: &str,
    cfg: &Config,
) -> bool {
    let api = google::Api::default();
    match google::upload(&api, client, token, name, body) {
        Ok(()) => true,
        Err(e) => {
            log_dav(cfg, &format!("google: upload {name} failed: {e}"));
            false
        }
    }
}

pub(super) fn prune_google(client: &Client, token: &str, folder: &str, doc: &str, cfg: &Config) {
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

pub(super) fn google_get(
    client: &Client,
    token: &str,
    name: &str,
) -> Result<Option<String>, Error> {
    let found = google::download(&google::Api::default(), client, token, name)?;
    Ok(found.map(|(text, _)| text))
}

pub(super) fn inside(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// Never twice the same, so that a new write is always noticed.
pub(super) fn marker_body(slug: &str, ts: u64) -> String {
    let id = jiff::Timestamp::now().as_nanosecond().to_string();
    serde_json::json!({ "ts": ts, "id": id, "app": "Oxycash", "profile": slug }).to_string()
}

pub(super) fn slug_of(doc: &str) -> &str {
    years::split_doc(doc).0
}

pub(super) fn file_path(doc: &str, name: &str) -> String {
    let (slug, _) = years::split_doc(doc);
    format!("{}/{slug}/{name}", layout::FOLDER)
}

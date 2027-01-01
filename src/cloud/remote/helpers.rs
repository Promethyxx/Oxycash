use crate::cloud::drive::Service;
use crate::cloud::webdav::log_dav;
use crate::error::Error;
use crate::settings::{Config, excess_backups};
use crate::{layout, years};
use reqwest::blocking::Client;

pub(super) fn put(
    service: Service,
    client: &Client,
    token: &str,
    name: &str,
    body: &str,
    cfg: &Config,
) {
    if let Err(e) = service.drive().upload(client, token, name, body) {
        log_dav(
            cfg,
            &format!("{}: upload {name} failed: {e}", service.name()),
        );
    }
}

/// Delete the backups of a profile beyond those that are kept.
pub(super) fn prune(
    service: Service,
    client: &Client,
    token: &str,
    folder: &str,
    doc: &str,
    cfg: &Config,
) {
    let (drive, label) = (service.drive(), service.name());
    let entries = match drive.versions(client, token, folder) {
        Ok(entries) => entries,
        Err(e) => {
            log_dav(cfg, &format!("{label}: list {folder} failed: {e}"));
            return;
        }
    };
    let names = entries.into_iter().map(|(name, _)| name).collect();
    for name in excess_backups(names, doc) {
        if let Err(e) = drive.delete(client, token, &format!("{folder}/{name}")) {
            log_dav(cfg, &format!("{label}: delete {name} failed: {e}"));
        }
    }
}

pub(super) fn get(
    service: Service,
    client: &Client,
    token: &str,
    name: &str,
) -> Result<Option<String>, Error> {
    let found = service.drive().download(client, token, name)?;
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

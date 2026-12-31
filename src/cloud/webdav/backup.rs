use super::{auth_header, dav_delete, file_url, limited_text, log_dav, method, put_with_dirs};
use crate::cloud::remote::Expect;
use crate::error::Error;
use crate::settings::{Config, DavProfile, excess_backups};

pub fn dav_backup_upload(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    json: &str,
    cfg: &Config,
) {
    let ts = jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d_%H%M%S")
        .to_string();
    let path = format!("backup/oxycash_{}_{}.json", dp.slug, ts);
    put_with_dirs(client, dp, &path, json, &Expect::Any, cfg);
    for name in dav_excess_backups(client, dp, cfg) {
        if let Some(url) = file_url(dp, &format!("backup/{name}")) {
            dav_delete(client, dp, &url, cfg);
        }
    }
}

pub(super) fn dav_excess_backups(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    cfg: &Config,
) -> Vec<String> {
    let listing = || -> Result<String, Error> {
        let url = file_url(dp, "backup/").ok_or(Error::PasswordMissing)?;
        let response = client
            .request(method("PROPFIND")?, url)
            .header("Authorization", auth_header(&dp.dav_user, &dp.dav_pass))
            .header("Depth", "1")
            .send()
            .map_err(|e| Error::Message(format!("PROPFIND err: {e}")))?;
        match response.status().as_u16() {
            207 => limited_text(response),
            s => Err(Error::Status {
                action: "PROPFIND",
                code: s,
            }),
        }
    };
    match listing() {
        Ok(xml) => excess_backups(listed_names(&xml), &dp.slug),
        Err(e) => {
            log_dav(cfg, &format!("backup list: {e}"));
            Vec::new()
        }
    }
}

pub(super) fn listed_names(xml: &str) -> Vec<String> {
    xml.split('<')
        .filter_map(|part| {
            let (tag, text) = part.split_once('>')?;
            let element = tag.split_whitespace().next()?;
            let local = element.rsplit(':').next()?;
            if element.starts_with('/') || !local.eq_ignore_ascii_case("href") {
                return None;
            }
            let last = text.trim().rsplit('/').next()?;
            let (name, _) = url::form_urlencoded::parse(last.as_bytes()).next()?;
            Some(name.into_owned())
        })
        .collect()
}

/// The files of a folder and their version tags. A missing folder holds nothing.
pub fn dav_versions(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    folder: &str,
) -> Result<Vec<(String, Option<String>)>, Error> {
    let url = file_url(dp, &format!("{folder}/")).ok_or(Error::PasswordMissing)?;
    let response = client
        .request(method("PROPFIND")?, url)
        .header("Authorization", auth_header(&dp.dav_user, &dp.dav_pass))
        .header("Depth", "1")
        .send()
        .map_err(|e| Error::Message(format!("PROPFIND err: {e}")))?;
    match response.status().as_u16() {
        207 => Ok(listed_versions(&limited_text(response)?)),
        404 | 409 => Ok(Vec::new()),
        s => Err(Error::Status {
            action: "PROPFIND",
            code: s,
        }),
    }
}

pub(super) fn listed_versions(xml: &str) -> Vec<(String, Option<String>)> {
    let mut files: Vec<(String, Option<String>)> = Vec::new();
    let mut current = false;
    for part in xml.split('<') {
        let Some((tag, text)) = part.split_once('>') else {
            continue;
        };
        let Some(element) = tag.split_whitespace().next() else {
            continue;
        };
        if element.starts_with('/') {
            continue;
        }
        let local = element.rsplit(':').next().unwrap_or(element);
        if local.eq_ignore_ascii_case("href") {
            // A folder ends with a slash and has no name of its own
            let last = text.trim().rsplit('/').next().unwrap_or_default();
            let name = url::form_urlencoded::parse(last.as_bytes()).next();
            current = name.is_some();
            if let Some((name, _)) = name {
                files.push((name.into_owned(), None));
            }
        } else if current
            && local.eq_ignore_ascii_case("getetag")
            && !text.trim().is_empty()
            && let Some(file) = files.last_mut()
        {
            file.1 = Some(text.trim().to_string());
        }
    }
    files
}

// ── Profile index ─────────────────────────────────────────────────────────────

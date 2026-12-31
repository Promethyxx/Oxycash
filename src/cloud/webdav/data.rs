use super::{auth_header, dir_url, ensure_dir, folder_urls, limited_text, log_dav, method};
use crate::cloud::remote::{Expect, Written};
use crate::error::Error;
use crate::settings::{Config, DavProfile};

/// The file and its version tag. `Ok(None)` when it is not there yet.
pub fn dav_read(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    path: &str,
) -> Result<Option<(String, Option<String>)>, Error> {
    let url = file_url(dp, path).ok_or(Error::PasswordMissing)?;
    let response = client
        .get(&url)
        .header("Authorization", auth_header(&dp.dav_user, &dp.dav_pass))
        .send()
        .map_err(|e| Error::Message(format!("GET err: {e}")))?;
    match response.status().as_u16() {
        200 => {
            // A weak tag cannot be used as a write condition
            let version = response
                .headers()
                .get("ETag")
                .and_then(|h| h.to_str().ok())
                .filter(|tag| !tag.starts_with("W/"))
                .map(str::to_string);
            let text = limited_text(response).map_err(|e| Error::Message(format!("GET {e}")))?;
            Ok(Some((text, version)))
        }
        // 409: the folder itself is missing
        404 | 409 => Ok(None),
        s => Err(Error::Status {
            action: "GET",
            code: s,
        }),
    }
}

/// Write the file only if the server still holds what `expect` says.
pub fn dav_write(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    path: &str,
    json: &str,
    expect: &Expect,
    cfg: &Config,
) -> Written {
    match put_with_dirs(client, dp, path, json, expect, cfg) {
        Some(200 | 201 | 204) => Written::Done,
        Some(412) => Written::Conflict,
        _ => Written::Failed,
    }
}

/// Where a file named relative to the data folder is.
pub(super) fn file_url(dp: &DavProfile, path: &str) -> Option<String> {
    dir_url(dp).map(|d| format!("{d}{path}"))
}

/// The folders holding `path`, outermost first.
pub(super) fn parent_urls(dp: &DavProfile, path: &str) -> Vec<String> {
    let mut urls = folder_urls(dp);
    let Some(mut url) = urls.last().cloned() else {
        return urls;
    };
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    for part in parts {
        url = format!("{url}{part}/");
        urls.push(url.clone());
    }
    urls
}

/// PUT, creating the remote folders only when the server reports them missing.
pub(super) fn put_with_dirs(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    path: &str,
    body: &str,
    expect: &Expect,
    cfg: &Config,
) -> Option<u16> {
    let url = file_url(dp, path)?;
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    match dav_put_raw(client, &url, body, &auth, expect, cfg) {
        Some(404 | 409) => {}
        status => return status,
    }
    for dir in parent_urls(dp, path) {
        if let Err(e) = ensure_dir(client, &dir, &auth, cfg) {
            log_dav(cfg, &format!("ensure {dir} failed: {e}"));
            return None;
        }
    }
    dav_put_raw(client, &url, body, &auth, expect, cfg)
}

/// Rename the data folder of an earlier version. Nothing is touched when the new
/// one is already there.
pub fn dav_adopt_folder(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    old: &str,
    cfg: &Config,
) -> Result<(), Error> {
    let mut before = dp.clone();
    before.folder = old.to_string();
    let (Some(from), Some(to)) = (dir_url(&before), dir_url(dp)) else {
        return Ok(());
    };
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    let exists = |url: &str| -> Result<bool, Error> {
        let status = client
            .request(method("PROPFIND")?, url)
            .header("Authorization", &auth)
            .header("Depth", "0")
            .send()
            .map_err(|e| Error::Message(format!("PROPFIND err: {e}")))?
            .status()
            .as_u16();
        match status {
            200 | 207 => Ok(true),
            404 | 409 => Ok(false),
            s => Err(Error::Status {
                action: "PROPFIND",
                code: s,
            }),
        }
    };
    if from == to || !exists(&from)? || exists(&to)? {
        return Ok(());
    }
    let status = client
        .request(method("MOVE")?, &from)
        .header("Authorization", &auth)
        .header("Destination", &to)
        .header("Overwrite", "F")
        .send()
        .map_err(|e| Error::Message(format!("MOVE err: {e}")))?
        .status()
        .as_u16();
    log_dav(cfg, &format!("MOVE {from} to {to} status={status}"));
    // 404 and 412: another device did it meanwhile
    match status {
        201 | 204 | 404 | 412 => Ok(()),
        s => Err(Error::Status {
            action: "MOVE",
            code: s,
        }),
    }
}

pub fn dav_move_folder(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    from: &str,
    to: &str,
    cfg: &Config,
) {
    let (Some(from), Some(to), Ok(verb)) = (file_url(dp, from), file_url(dp, to), method("MOVE"))
    else {
        return;
    };
    let answer = client
        .request(verb, format!("{from}/"))
        .header("Authorization", auth_header(&dp.dav_user, &dp.dav_pass))
        .header("Destination", format!("{to}/"))
        .header("Overwrite", "F")
        .send();
    match answer {
        Ok(r) => log_dav(cfg, &format!("MOVE {from} status={}", r.status())),
        Err(e) => log_dav(cfg, &format!("MOVE {from} err: {e}")),
    }
}

pub(super) fn dav_put_raw(
    client: &reqwest::blocking::Client,
    url: &str,
    body: &str,
    auth: &str,
    expect: &Expect,
    cfg: &Config,
) -> Option<u16> {
    log_dav(cfg, &format!("PUT {}", url));
    let request = client
        .put(url)
        .header("Authorization", auth)
        .header("Content-Type", "application/json; charset=utf-8");
    let request = match expect {
        Expect::Any => request,
        Expect::Absent => request.header("If-None-Match", "*"),
        Expect::Version(tag) => request.header("If-Match", tag),
    };
    match request.body(body.to_string()).send() {
        Ok(r) => {
            let s = r.status().as_u16();
            log_dav(cfg, &format!("PUT status={}", s));
            Some(s)
        }
        Err(e) => {
            log_dav(cfg, &format!("PUT err: {}", e));
            None
        }
    }
}

// ── Delete ────────────────────────────────────────────────────────────────────

pub(super) fn dav_delete(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    url: &str,
    cfg: &Config,
) {
    log_dav(cfg, &format!("DELETE {}", url));
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    match client.delete(url).header("Authorization", auth).send() {
        Ok(r) => log_dav(cfg, &format!("DELETE status={}", r.status().as_u16())),
        Err(e) => log_dav(cfg, &format!("DELETE err: {}", e)),
    }
}

// ── Backup upload ─────────────────────────────────────────────────────────────

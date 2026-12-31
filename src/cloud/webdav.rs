// oxycash-rs - webdav.rs
// WebDAV HTTP operations. Uses DavProfile (slug + credentials) instead of the
// old per-profile struct so credentials stay global in Config.
use crate::error::Error;
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::cloud::remote::{Expect, Written};
use crate::i18n::tr;
use crate::profiles::{ProfileEntry, parse_index};
use crate::settings::{
    Config, DavProfile, base_dir, dav_filename, dav_marker_filename, excess_backups,
};

const UA: &str = concat!("Oxycash/", env!("CARGO_PKG_VERSION"));

// ── HTTP client ───────────────────────────────────────────────────────────────

/// A budget or an index is a few kilobytes: anything beyond this is an attack or a mistake.
const MAX_REMOTE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Read the body of a response, refusing oversized ones.
pub fn limited_text(response: reqwest::blocking::Response) -> Result<String, Error> {
    read_limited(response, MAX_REMOTE_BYTES)
}

fn read_limited(body: impl std::io::Read, max: u64) -> Result<String, Error> {
    use std::io::Read;
    let mut text = String::new();
    body.take(max + 1)
        .read_to_string(&mut text)
        .map_err(|e| Error::Message(format!("body err: {e}")))?;
    if text.len() as u64 > max {
        return Err(Error::from("response too large".to_string()));
    }
    Ok(text)
}

pub fn make_client() -> Result<reqwest::blocking::Client, Error> {
    let builder = reqwest::blocking::Client::builder()
        .user_agent(UA)
        // Redirects included. Unit tests talk to servers on the local machine.
        .https_only(!cfg!(test))
        .timeout(std::time::Duration::from_secs(10));
    #[cfg(target_os = "android")]
    let builder = {
        let root_store = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::Message(format!("tls: {}", e)))?
        .with_root_certificates(root_store)
        .with_no_client_auth();
        builder.use_preconfigured_tls(tls)
    };
    builder
        .build()
        .map_err(|e| Error::Message(format!("client build: {}", e)))
}

// ── URL helpers ───────────────────────────────────────────────────────────────

/// Plain HTTP would send the password unencrypted. Only unit tests may use it, locally.
pub fn plain_http(url: &str) -> bool {
    unencrypted(url, cfg!(test))
}

fn unencrypted(url: &str, loopback_allowed: bool) -> bool {
    let url = url.trim();
    if !url.to_ascii_lowercase().starts_with("http://") {
        return false;
    }
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from));
    !(loopback_allowed
        && host.is_some_and(|host| {
            host == "localhost"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        }))
}

/// Whether two addresses name the same scheme, host and port.
pub fn same_origin(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => a.origin() == b.origin(),
        _ => false,
    }
}

fn normalise_base(url: &str) -> String {
    let base = if url.ends_with('/') {
        url.to_string()
    } else {
        format!("{}/", url)
    };
    if base.starts_with("http") {
        base
    } else {
        format!("https://{}", base)
    }
}

fn root_url(dp: &DavProfile) -> Option<String> {
    let url = dp.dav_url.trim();
    if url.is_empty() || dp.dav_user.trim().is_empty() || dp.dav_pass.trim().is_empty() {
        return None;
    }
    if plain_http(url) {
        return None;
    }
    Some(normalise_base(url))
}

/// The folder and each of its parents, outermost first.
fn folder_urls(dp: &DavProfile) -> Vec<String> {
    let Some(mut url) = root_url(dp).and_then(|r| url::Url::parse(&r).ok()) else {
        return Vec::new();
    };
    let mut urls = Vec::new();
    for part in dp.folder.split('/').filter(|p| !p.is_empty()) {
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().push(part).push("");
        }
        urls.push(url.to_string());
    }
    urls
}

fn dir_url(dp: &DavProfile) -> Option<String> {
    folder_urls(dp).pop()
}

pub fn dav_full_url(dp: &DavProfile) -> Option<String> {
    dir_url(dp).map(|d| format!("{}{}", d, dav_filename(&dp.slug)))
}

fn dav_marker_url(dp: &DavProfile) -> Option<String> {
    dir_url(dp).map(|d| format!("{}{}", d, dav_marker_filename(&dp.slug)))
}

pub fn auth_header(user: &str, pw: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{}:{}", user, pw)))
}

// ── Logging ───────────────────────────────────────────────────────────────────

pub fn log_dav(cfg: &Config, msg: &str) {
    let path = base_dir(cfg).join("dav.log");
    let ts = jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string();
    let line = format!("[{}] {}\n", ts, msg);
    let _ = std::fs::create_dir_all(base_dir(cfg));
    // One rotation keeps the log from growing forever
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut f) = options.open(&path) {
        // A log written by an earlier version may be readable by others
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}

// ── Connection test ───────────────────────────────────────────────────────────

pub fn dav_test_http(
    dp: &DavProfile,
    client: reqwest::blocking::Client,
    lang: &str,
) -> (bool, String) {
    let url = match dav_full_url(dp) {
        Some(u) => u,
        None if plain_http(&dp.dav_url) => return (false, tr(lang, "t_dav_http")),
        None => return (false, tr(lang, "t_dav_missing")),
    };
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    match client.head(&url).header("Authorization", &auth).send() {
        Ok(r) if r.status().is_success() || r.status().as_u16() == 404 => (
            true,
            format!("{} (HTTP {})", tr(lang, "t_connected"), r.status().as_u16()),
        ),
        Ok(r) => (
            false,
            format!(
                "HTTP {} — {}",
                r.status().as_u16(),
                tr(lang, "t_dav_http_hint")
            ),
        ),
        Err(e) => {
            let mut msg = format!("ERR: {}", e);
            let mut src: &dyn std::error::Error = &e;
            while let Some(s) = src.source() {
                msg.push_str(&format!(" | {}", s));
                src = s;
            }
            (false, msg)
        }
    }
}

fn method(name: &str) -> Result<reqwest::Method, Error> {
    reqwest::Method::from_bytes(name.as_bytes()).map_err(|e| Error::Message(format!("{name}: {e}")))
}

// ── Low-level PROPFIND / MKCOL ────────────────────────────────────────────────

fn propfind(
    client: &reqwest::blocking::Client,
    url: &str,
    auth: &str,
    cfg: &Config,
) -> Result<u16, Error> {
    log_dav(cfg, &format!("PROPFIND {}", url));
    let resp = client
        .request(method("PROPFIND")?, url)
        .header("Authorization", auth)
        .header("Depth", "0")
        .send()
        .map_err(|e| {
            let m = format!("PROPFIND err: {}", e);
            log_dav(cfg, &m);
            m
        })?;
    let s = resp.status().as_u16();
    log_dav(cfg, &format!("PROPFIND status={}", s));
    Ok(s)
}

fn mkcol(
    client: &reqwest::blocking::Client,
    url: &str,
    auth: &str,
    cfg: &Config,
) -> Result<(), Error> {
    log_dav(cfg, &format!("MKCOL {}", url));
    let resp = client
        .request(method("MKCOL")?, url)
        .header("Authorization", auth)
        .send()
        .map_err(|e| {
            let m = format!("MKCOL err: {}", e);
            log_dav(cfg, &m);
            m
        })?;
    let s = resp.status().as_u16();
    log_dav(cfg, &format!("MKCOL status={}", s));
    match s {
        200 | 201 | 204 => Ok(()),
        s => Err(Error::Status {
            action: "MKCOL",
            code: s,
        }),
    }
}

fn ensure_dir(
    client: &reqwest::blocking::Client,
    url: &str,
    auth: &str,
    cfg: &Config,
) -> Result<(), Error> {
    match propfind(client, url, auth, cfg)? {
        200 | 207 => {
            log_dav(cfg, &format!("dir exists: {}", url));
            Ok(())
        }
        404 => mkcol(client, url, auth, cfg),
        s => Err(Error::Status {
            action: "PROPFIND",
            code: s,
        }
        .context(url)),
    }
}

// ── Data file ─────────────────────────────────────────────────────────────────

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
fn file_url(dp: &DavProfile, path: &str) -> Option<String> {
    dir_url(dp).map(|d| format!("{d}{path}"))
}

/// The folders holding `path`, outermost first.
fn parent_urls(dp: &DavProfile, path: &str) -> Vec<String> {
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
fn put_with_dirs(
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

fn dav_put_raw(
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

fn dav_delete(client: &reqwest::blocking::Client, dp: &DavProfile, url: &str, cfg: &Config) {
    log_dav(cfg, &format!("DELETE {}", url));
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    match client.delete(url).header("Authorization", auth).send() {
        Ok(r) => log_dav(cfg, &format!("DELETE status={}", r.status().as_u16())),
        Err(e) => log_dav(cfg, &format!("DELETE err: {}", e)),
    }
}

// ── Backup upload ─────────────────────────────────────────────────────────────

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

fn dav_excess_backups(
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

fn listed_names(xml: &str) -> Vec<String> {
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

fn listed_versions(xml: &str) -> Vec<(String, Option<String>)> {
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

const INDEX: &str = "oxycash_profiles.json";

/// `Ok(None)` when the server has no index yet, `Err` when it cannot be read safely.
pub fn dav_read_index(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    cfg: &Config,
) -> Result<Option<Vec<ProfileEntry>>, ()> {
    let url = file_url(dp, INDEX).ok_or(())?;
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    let resp = client
        .get(&url)
        .header("Authorization", &auth)
        .send()
        .map_err(|e| log_dav(cfg, &format!("profiles: GET err: {}", e)))?;
    match resp.status().as_u16() {
        200 => {
            let text = limited_text(resp)
                .map_err(|e| log_dav(cfg, &format!("profiles: body err: {}", e)))?;
            parse_index(&text)
                .map(Some)
                .ok_or_else(|| log_dav(cfg, "profiles: parse err"))
        }
        404 | 409 => Ok(None),
        s => {
            log_dav(cfg, &format!("profiles: GET HTTP {}", s));
            Err(())
        }
    }
}

pub fn dav_write_index(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    json: &str,
    cfg: &Config,
) -> bool {
    matches!(
        put_with_dirs(client, dp, INDEX, json, &Expect::Any, cfg),
        Some(200 | 201 | 204)
    )
}

// ── Sync marker ───────────────────────────────────────────────────────────────

pub fn now_ts() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn dav_write_marker(client: &reqwest::blocking::Client, dp: &DavProfile, body: &str) -> bool {
    let url = match dav_marker_url(dp) {
        Some(u) => u,
        None => return false,
    };
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    match client
        .put(&url)
        .header("Authorization", &auth)
        .header("Content-Type", "application/json; charset=utf-8")
        .body(body.to_string())
        .send()
    {
        Ok(r) => matches!(r.status().as_u16(), 200 | 201 | 204),
        Err(_) => false,
    }
}

// ── Rename (data file + marker) ───────────────────────────────────────────────

/// GET old data+marker files, PUT to new slug URLs, DELETE old files.
pub fn dav_rename(old_dp: &DavProfile, new_slug: &str, cfg: &Config) {
    let client = match make_client() {
        Ok(c) => c,
        Err(_) => return,
    };

    let mut new_dp = old_dp.clone();
    new_dp.slug = new_slug.to_string();

    let old_data_url = match dav_full_url(old_dp) {
        Some(u) => u,
        None => return,
    };
    let new_data_url = match dav_full_url(&new_dp) {
        Some(u) => u,
        None => return,
    };
    let old_marker_url = match dav_marker_url(old_dp) {
        Some(u) => u,
        None => return,
    };
    let new_marker_url = match dav_marker_url(&new_dp) {
        Some(u) => u,
        None => return,
    };
    let auth = auth_header(&old_dp.dav_user, &old_dp.dav_pass);

    // Rename data file
    dav_move_file(&client, &old_data_url, &new_data_url, &auth, cfg);
    // Rename marker file (best-effort, may not exist)
    dav_move_file(&client, &old_marker_url, &new_marker_url, &auth, cfg);
}

fn dav_move_file(
    client: &reqwest::blocking::Client,
    old_url: &str,
    new_url: &str,
    auth: &str,
    cfg: &Config,
) {
    log_dav(cfg, &format!("MOVE {} → {}", old_url, new_url));
    // GET old
    let resp = match client.get(old_url).header("Authorization", auth).send() {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            log_dav(cfg, &format!("MOVE GET status={} (skipping)", r.status()));
            return;
        }
        Err(e) => {
            log_dav(cfg, &format!("MOVE GET err: {}", e));
            return;
        }
    };
    let body = match resp.text() {
        Ok(t) => t,
        Err(e) => {
            log_dav(cfg, &format!("MOVE body err: {}", e));
            return;
        }
    };
    // PUT new
    match client
        .put(new_url)
        .header("Authorization", auth)
        .header("Content-Type", "application/json; charset=utf-8")
        .body(body)
        .send()
    {
        Ok(r) if matches!(r.status().as_u16(), 200 | 201 | 204) => {}
        Ok(r) => {
            log_dav(
                cfg,
                &format!("MOVE PUT status={} (not deleting old)", r.status()),
            );
            return;
        }
        Err(e) => {
            log_dav(cfg, &format!("MOVE PUT err: {}", e));
            return;
        }
    }
    // DELETE old
    if let Ok(r) = client.delete(old_url).header("Authorization", auth).send() {
        log_dav(cfg, &format!("MOVE DELETE status={}", r.status()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_read_from_a_listing() {
        let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">
            <d:response><d:href>/dav/oxycash/backup/</d:href></d:response>
            <d:response><d:href>/dav/oxycash/backup/oxycash_ren%C3%A9_a.json</d:href></d:response>
            <D:response><D:href>https://c.example.com/b.json</D:href></D:response>
        </d:multistatus>"#;
        assert_eq!(listed_names(xml), ["oxycash_rené_a.json", "b.json"]);
    }

    #[test]
    fn nested_folders_are_listed_outermost_first_and_encoded() {
        let dp = DavProfile {
            slug: "a".into(),
            folder: "Apps/My budget#1".into(),
            dav_url: "cloud.example.com/dav".into(),
            dav_user: "u".into(),
            dav_pass: "p".into(),
        };
        assert_eq!(
            folder_urls(&dp),
            [
                "https://cloud.example.com/dav/Apps/",
                "https://cloud.example.com/dav/Apps/My%20budget%231/",
            ]
        );
    }

    #[test]
    fn an_oversized_body_is_refused_not_truncated() {
        assert!(read_limited("abcd".as_bytes(), 4).is_ok_and(|text| text == "abcd"));
        assert!(read_limited("abcde".as_bytes(), 4).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_log_is_private() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oxycash-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            ..Config::default()
        };
        log_dav(&cfg, "first");
        let path = base_dir(&cfg).join("dav.log");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
        log_dav(&cfg, "second");
        assert_eq!(
            std::fs::metadata(&path)?.permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn plain_http_is_refused_even_on_the_local_machine() {
        assert!(unencrypted("http://127.0.0.1:8080/dav", false));
        assert!(unencrypted("http://localhost/dav", false));
        assert!(same_origin("https://x.org/a", "https://x.org:443/b"));
        assert!(!same_origin("https://x.org/a", "https://x.org.evil.net/a"));
        assert!(!same_origin("https://x.org/a", "http://x.org/a"));
        assert!(plain_http("http://cloud.example.com/dav"));
        assert!(plain_http(" HTTP://192.168.1.2/dav"));
        assert!(!plain_http("http://127.0.0.1:8080/dav"));
        assert!(!plain_http("http://localhost/dav"));
        assert!(!plain_http("https://cloud.example.com/dav"));
        assert!(!plain_http("cloud.example.com/dav"));
    }
}

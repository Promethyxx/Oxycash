// oxycash-rs - webdav.rs
// WebDAV HTTP operations. Uses DavProfile (slug + credentials) instead of the
// old per-profile struct so credentials stay global in Config.
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::config::{Config, DavProfile, base_dir, dav_filename, dav_marker_filename};
use crate::i18n::tr;
use crate::profiles::{ProfileEntry, parse_index};
use crate::remote::{Expect, Written};

const UA: &str = "Oxycash-rs/0.1";

// ── HTTP client ───────────────────────────────────────────────────────────────

/// A budget or an index is a few kilobytes: anything beyond this is an attack or a mistake.
pub const MAX_REMOTE_BYTES: u64 = 32 * 1024 * 1024;

/// Read the body of a response, refusing oversized ones.
pub fn limited_text(response: reqwest::blocking::Response) -> Result<String, String> {
    if let Some(len) = response.content_length()
        && len > MAX_REMOTE_BYTES
    {
        return Err(format!("response too large: {len} bytes"));
    }
    use std::io::Read;
    let mut body = String::new();
    response
        .take(MAX_REMOTE_BYTES)
        .read_to_string(&mut body)
        .map_err(|e| format!("body err: {e}"))?;
    Ok(body)
}

pub fn make_client() -> Result<reqwest::blocking::Client, String> {
    let builder = reqwest::blocking::Client::builder()
        .user_agent(UA)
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
        .map_err(|e| format!("tls: {}", e))?
        .with_root_certificates(root_store)
        .with_no_client_auth();
        builder.use_preconfigured_tls(tls)
    };
    builder.build().map_err(|e| format!("client build: {}", e))
}

// ── URL helpers ───────────────────────────────────────────────────────────────

/// A base URL is refused when it is plain HTTP: the basic credentials would travel unencrypted.
/// The local machine stays allowed: nothing there can be overheard from outside.
fn plain_http(url: &str) -> bool {
    let trimmed = url.trim();
    if !trimmed.to_ascii_lowercase().starts_with("http://") {
        return false;
    }
    let host = url::Url::parse(trimmed)
        .ok()
        .and_then(|u| u.host_str().map(String::from));
    !host.is_some_and(|host| {
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

fn normalise_base(url: &str) -> String {
    let base = if url.ends_with('/') {
        url.to_string()
    } else {
        format!("{url}/")
    };
    let lower = base.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        base
    } else {
        format!("https://{base}")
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

/// Adds one encoded segment to a base URL.
fn push_segment(base: &str, segment: &str) -> Option<String> {
    let mut url = url::Url::parse(base).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(segment);
    Some(url.to_string())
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

fn backup_dir_url(dp: &DavProfile) -> Option<String> {
    dir_url(dp).map(|d| format!("{}backup/", d))
}

pub fn dav_full_url(dp: &DavProfile) -> Option<String> {
    dir_url(dp).and_then(|d| push_segment(&d, &dav_filename(&dp.slug)))
}

fn dav_marker_url(dp: &DavProfile) -> Option<String> {
    dir_url(dp).and_then(|d| push_segment(&d, &dav_marker_filename(&dp.slug)))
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
    // The log is only for debugging: one rotation keeps it from growing forever.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_REMOTE_BYTES) {
        let _ = std::fs::rename(&path, base_dir(cfg).join("dav.log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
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

fn method(name: &str) -> Result<reqwest::Method, String> {
    reqwest::Method::from_bytes(name.as_bytes()).map_err(|e| format!("{name}: {e}"))
}

// ── Low-level PROPFIND / MKCOL ────────────────────────────────────────────────

fn propfind(
    client: &reqwest::blocking::Client,
    url: &str,
    auth: &str,
    cfg: &Config,
) -> Result<u16, String> {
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
) -> Result<(), String> {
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
        s => Err(format!("MKCOL HTTP {}", s)),
    }
}

fn ensure_dir(
    client: &reqwest::blocking::Client,
    url: &str,
    auth: &str,
    cfg: &Config,
) -> Result<(), String> {
    match propfind(client, url, auth, cfg)? {
        200 | 207 => {
            log_dav(cfg, &format!("dir exists: {}", url));
            Ok(())
        }
        404 => mkcol(client, url, auth, cfg),
        s => Err(format!("PROPFIND HTTP {} for {}", s, url)),
    }
}

// ── Data file ─────────────────────────────────────────────────────────────────

/// The file and its version tag. `Ok(None)` when it is not there yet.
pub fn dav_read(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
) -> Result<Option<(String, Option<String>)>, String> {
    let url = dav_full_url(dp)
        .ok_or("url, user or password missing (plain HTTP is refused, use https)")?;
    let response = client
        .get(&url)
        .header("Authorization", auth_header(&dp.dav_user, &dp.dav_pass))
        .send()
        .map_err(|e| format!("GET err: {e}"))?;
    match response.status().as_u16() {
        200 => {
            // A weak tag cannot be used as a write condition
            let version = response
                .headers()
                .get("ETag")
                .and_then(|h| h.to_str().ok())
                .filter(|tag| !tag.starts_with("W/"))
                .map(str::to_string);
            let text = limited_text(response).map_err(|e| format!("GET body err: {e}"))?;
            Ok(Some((text, version)))
        }
        // 409: the folder itself is missing
        404 | 409 => Ok(None),
        s => Err(format!("GET HTTP {s}")),
    }
}

/// Write the file only if the server still holds what `expect` says.
pub fn dav_write(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    json: &str,
    expect: &Expect,
    cfg: &Config,
) -> Written {
    let Some(url) = dav_full_url(dp) else {
        return Written::Failed;
    };
    match put_with_dirs(client, dp, &url, json, expect, cfg) {
        Some(200 | 201 | 204) => Written::Done,
        Some(412) => Written::Conflict,
        _ => Written::Failed,
    }
}

/// PUT, creating the remote folders only when the server reports them missing.
fn put_with_dirs(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    url: &str,
    body: &str,
    expect: &Expect,
    cfg: &Config,
) -> Option<u16> {
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    match dav_put_raw(client, url, body, &auth, expect, cfg) {
        Some(404 | 409) => {}
        status => return status,
    }
    for dir in folder_urls(dp).into_iter().chain(backup_dir_url(dp)) {
        if let Err(e) = ensure_dir(client, &dir, &auth, cfg) {
            log_dav(cfg, &format!("ensure {} failed: {}", dir, e));
            return None;
        }
    }
    dav_put_raw(client, url, body, &auth, expect, cfg)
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

#[allow(dead_code)]
pub fn dav_delete(dp: &DavProfile, url: &str, cfg: &Config) -> bool {
    let client = match make_client() {
        Ok(c) => c,
        Err(e) => {
            log_dav(cfg, &format!("dav_delete: client err: {}", e));
            return false;
        }
    };
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    log_dav(cfg, &format!("DELETE {}", url));
    match client.delete(url).header("Authorization", &auth).send() {
        Ok(r) => {
            let s = r.status().as_u16();
            log_dav(cfg, &format!("DELETE status={}", s));
            matches!(s, 200 | 204)
        }
        Err(e) => {
            log_dav(cfg, &format!("DELETE err: {}", e));
            false
        }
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
    let name = format!("oxycash_{}_{}.json", dp.slug, ts);
    let url = backup_dir_url(dp).and_then(|d| push_segment(&d, &name));
    if let Some(url) = url {
        put_with_dirs(client, dp, &url, json, &Expect::Any, cfg);
    }
}

/// How many backups per profile are worth keeping on the server.
pub const BACKUPS_KEPT: usize = 10;

/// Delete the older backups of every profile, so the server folder cannot grow forever.
pub fn dav_backup_purge(client: &reqwest::blocking::Client, dp: &DavProfile, cfg: &Config) {
    let Some(dir) = backup_dir_url(dp) else {
        return;
    };
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    let Ok(propfind) = method("PROPFIND") else {
        return;
    };
    let listing = match client
        .request(propfind, &dir)
        .header("Authorization", &auth)
        .header("Depth", "1")
        .send()
    {
        Ok(r) if r.status().as_u16() == 207 => limited_text(r).unwrap_or_default(),
        _ => return,
    };
    let stale = stale_backups(propfind_names(&listing), BACKUPS_KEPT);
    for name in stale {
        let Some(url) = push_segment(&dir, &name) else {
            continue;
        };
        match client.delete(&url).header("Authorization", &auth).send() {
            Ok(r) => log_dav(cfg, &format!("purge {name}: HTTP {}", r.status())),
            Err(e) => log_dav(cfg, &format!("purge {name} failed: {e}")),
        }
    }
}

/// The decoded file names inside a PROPFIND answer.
fn propfind_names(listing: &str) -> Vec<String> {
    let mut names = Vec::new();
    for part in listing.split('<') {
        let Some(rest) = part
            .strip_prefix("d:href")
            .or_else(|| part.strip_prefix("D:href"))
            .or_else(|| part.strip_prefix("href"))
        else {
            continue;
        };
        let Some((_, value)) = rest.split_once('>') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        if let Some(name) = value.rsplit('/').find(|s| !s.is_empty()) {
            names.push(urldecode(name));
        }
    }
    names
}

fn urldecode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The backup file names beyond the newest `kept` of each profile.
pub fn stale_backups(names: Vec<String>, kept: usize) -> Vec<String> {
    fn stamp(name: &str) -> Option<(&str, &str)> {
        let rest = name.strip_prefix("oxycash_")?.strip_suffix(".json")?;
        if rest.len() < 18 {
            return None;
        }
        let (slug, stamp) = rest.split_at(rest.len() - 17);
        let bytes = stamp.as_bytes();
        let shaped = bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[10] == b'_'
            && stamp
                .char_indices()
                .all(|(i, c)| matches!(i, 4 | 7 | 10) || c.is_ascii_digit());
        shaped.then_some((slug, stamp))
    }
    let mut per_profile: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for name in names {
        let Some((slug, stamp)) = stamp(&name) else {
            continue;
        };
        let (slug, stamp) = (slug.to_string(), stamp.to_string());
        match per_profile.iter_mut().find(|(s, _)| *s == slug) {
            Some(entry) => entry.1.push((name, stamp)),
            None => per_profile.push((slug, vec![(name, stamp)])),
        }
    }
    let mut stale = Vec::new();
    per_profile.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, mut backups) in per_profile {
        backups.sort_by_key(|(_, stamp)| stamp.clone());
        let overflow = backups.len().saturating_sub(kept);
        stale.extend(backups.into_iter().take(overflow).map(|(n, _)| n));
    }
    stale
}

// ── Profile index ─────────────────────────────────────────────────────────────

fn index_url(dp: &DavProfile) -> Option<String> {
    dir_url(dp).and_then(|d| push_segment(&d, "oxycash_profiles.json"))
}

/// `Ok(None)` when the server has no index yet, `Err` when it cannot be read safely.
pub fn dav_read_index(
    client: &reqwest::blocking::Client,
    dp: &DavProfile,
    cfg: &Config,
) -> Result<Option<Vec<ProfileEntry>>, ()> {
    let url = index_url(dp).ok_or(())?;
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
    match index_url(dp) {
        Some(url) => matches!(
            put_with_dirs(client, dp, &url, json, &Expect::Any, cfg),
            Some(200 | 201 | 204)
        ),
        None => false,
    }
}

// ── Sync marker ───────────────────────────────────────────────────────────────

pub fn now_ts() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn dav_write_marker(client: &reqwest::blocking::Client, dp: &DavProfile, ts: u64) -> bool {
    let url = match dav_marker_url(dp) {
        Some(u) => u,
        None => return false,
    };
    let auth = auth_header(&dp.dav_user, &dp.dav_pass);
    let body = format!(
        "{{\"ts\":{},\"app\":\"Oxycash\",\"profile\":\"{}\"}}",
        ts, dp.slug
    );
    match client
        .put(&url)
        .header("Authorization", &auth)
        .header("Content-Type", "application/json; charset=utf-8")
        .body(body)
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
    fn a_file_url_is_encoded_and_refuses_plain_http() {
        let dp = |url: &str| DavProfile {
            slug: "../x".into(),
            folder: "cfg".into(),
            dav_url: url.into(),
            dav_user: "u".into(),
            dav_pass: "p".into(),
        };
        assert!(dav_full_url(&dp("http://cloud.example.com/dav")).is_none());
        assert!(dav_full_url(&dp("http://127.0.0.1/dav")).is_some());
        let url = dav_full_url(&dp("https://cloud.example.com/dav/")).unwrap_or_default();
        assert_eq!(url, "https://cloud.example.com/dav/cfg/oxycash_..%2Fx.json");
    }

    #[test]
    fn old_backups_are_the_oldest_of_each_profile() {
        let listing = r#"<D:multistatus>
            <d:response><d:href>/dav/backup/oxycash_a_2026-01-02_120000.json</d:href></d:response>
            <d:response><d:href>/dav/backup/oxycash_a_2026-01-01_120000.json</d:href></d:response>
            <d:response><d:href>/dav/backup/oxycash_b_2025-01-01_120000.json</d:href></d:response>
            <d:response><d:href>/dav/backup/oxycash_a_2026-01-03_120000.json</d:href></d:response>
            <d:response><d:href>/dav/backup/other.txt</d:href></d:response>
        </D:multistatus>"#;
        let names = propfind_names(listing);
        assert_eq!(names.len(), 5);
        assert_eq!(
            stale_backups(names, 1),
            [
                "oxycash_a_2026-01-01_120000.json",
                "oxycash_a_2026-01-02_120000.json"
            ]
        );
    }
}

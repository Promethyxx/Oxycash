// oxycash-rs - webdav.rs
// WebDAV HTTP operations. Uses DavProfile (slug + credentials) instead of the
// old per-profile struct so credentials stay global in Config.
use crate::error::Error;
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::i18n::tr;
use crate::settings::{Config, DavProfile, base_dir, dav_filename, dav_marker_filename};

mod backup;
mod data;
mod index;
pub use backup::{dav_backup_upload, dav_versions};
pub use data::{dav_adopt_folder, dav_move_folder, dav_read, dav_write};
use data::{dav_delete, file_url, put_with_dirs};
pub use index::{dav_read_index, dav_rename, dav_write_index, dav_write_marker, now_ts};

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

#[cfg(test)]
mod tests;

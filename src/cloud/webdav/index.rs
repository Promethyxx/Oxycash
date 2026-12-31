use super::{
    auth_header, dav_full_url, dav_marker_url, file_url, limited_text, log_dav, make_client,
    put_with_dirs,
};
use crate::cloud::remote::Expect;
use crate::profiles::{ProfileEntry, parse_index};
use crate::settings::{Config, DavProfile};

pub(super) const INDEX: &str = "oxycash_profiles.json";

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

pub(super) fn dav_move_file(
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

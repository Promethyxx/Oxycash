//! A service may replace a refresh token as it is used: what stands for what, until the
//! settings are saved.
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Refresh tokens a service replaced, by the one they replace.
static RENEWED: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// The refresh token to use in place of `refresh_token`, which a service may have replaced.
pub fn latest(refresh_token: &str) -> String {
    let renewed = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
    renewed
        .get(refresh_token)
        .map_or_else(|| refresh_token.to_string(), Clone::clone)
}

pub fn record(old: &str, new: &str) {
    let mut renewed = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
    for value in renewed.values_mut().filter(|v| v.as_str() == old) {
        *value = new.to_string();
    }
    renewed.insert(old.to_string(), new.to_string());
}

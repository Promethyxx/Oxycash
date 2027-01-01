// oxycash-rs - callbacks/settings/mod.rs
// Callbacks: WebDAV1/2 (save/test/clear), currency, language, theme, font scale,
// profile management, backup toggles, data dir, export/import/reset.
#[cfg(not(target_os = "android"))]
use crate::callbacks::sync::refresh;
use crate::error::Error;
use slint::{ComponentHandle, Global};
use std::sync::{Arc, Mutex};

use crate::cloud::webdav::{dav_test_http, make_client};
use crate::fonts;
use crate::i18n::{self, tr};
#[cfg(not(target_os = "android"))]
use crate::layout;
#[cfg(not(target_os = "android"))]
use crate::model::AppData;
use crate::model::Mode;
use crate::model::detect_budget_month;
use crate::push::push_i18n;
use crate::push::{
    push_charts, push_currencies, push_debts, push_expenses, push_month, push_projection,
    push_savings, push_settings,
};
use crate::settings::save_config;
use crate::state::{AppState, lock};
use crate::storage::Storage;
use crate::ui_helpers::{apply_theme, show_toast, status_str};
#[cfg(not(target_os = "android"))]
use crate::years::ProfileBundle;
use crate::{AppWindow, Palette};

#[cfg(not(target_os = "android"))]
pub(crate) fn save_file(w: &AppWindow, lang: &str, file: &str, extension: &str, bytes: &[u8]) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter(extension, &[extension])
        .set_file_name(file)
        .save_file()
    else {
        return;
    };
    match write_private(&path, bytes) {
        Ok(()) => show_toast(w, &tr(lang, "t_exported")),
        Err(e) => show_toast(w, &format!("{}: {}", tr(lang, "t_error"), e)),
    }
}

/// A new file is readable by its owner only; an existing one keeps its permissions.
#[cfg(not(target_os = "android"))]
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)
}

#[cfg(target_os = "android")]
pub(crate) fn save_file(w: &AppWindow, lang: &str, file: &str, extension: &str, bytes: &[u8]) {
    let mime = match extension {
        "csv" => "text/csv",
        "json" => "application/json",
        "pdf" => "application/pdf",
        _ => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    };
    match crate::platform::downloads::save(file, mime, bytes) {
        Ok(()) => show_toast(
            w,
            &format!(
                "{}: {}",
                tr(lang, "t_exported"),
                crate::platform::downloads::FOLDER
            ),
        ),
        Err(e) => show_toast(w, &format!("{}: {}", tr(lang, "t_error"), e)),
    }
}

fn lang_of(state: &Arc<Mutex<AppState>>) -> String {
    lock(state).storage.cfg.lang.clone()
}

mod appearance;
mod data;
mod dav;
mod profiles;

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    dav::register(window, state);
    appearance::register(window, state);
    profiles::register(window, state);
    data::register(window, state);
}

// ── Private helpers ───────────────────────────────────────────────────────────

/// The file name and content of a JSON export, for one year or for all of them.
fn json_export(storage: &Storage, slug: &str, year: &str) -> Option<(String, String)> {
    if year == "all" {
        let json = storage.export_profile(slug)?;
        return Some((format!("Oxycash_{slug}.json"), json));
    }
    let year = year.parse().unwrap_or(storage.cfg.year);
    let json = storage.export_json(slug, year)?;
    Some((format!("Oxycash_{slug}_{year}.json"), json))
}

/// A profile folder creates a new profile.
#[cfg(not(target_os = "android"))]
fn import_folder(w: &AppWindow, state: &Arc<Mutex<AppState>>, dir: &std::path::Path) {
    let lang = lang_of(state);
    let Ok(bundle) = layout::import(dir) else {
        show_toast(w, &tr(&lang, "t_invalid"));
        return;
    };
    let mut st = lock(state);
    let slug = st.storage.import_profile(bundle);
    st.storage.switch_profile(&slug);
    drop(st);
    refresh(w, state, None);
    show_toast(w, &tr(&lang, "t_import_ok"));
}

/// The folder of one year goes into the picked profile and year.
#[cfg(not(target_os = "android"))]
fn import_year_folder(
    w: &AppWindow,
    state: &Arc<Mutex<AppState>>,
    dir: &std::path::Path,
    slug: &str,
    year: &str,
) {
    let mut st = lock(state);
    let lang = st.storage.cfg.lang.clone();
    let year = year.parse().unwrap_or(st.storage.cfg.year);
    let slug = if slug.is_empty() {
        st.storage.cfg.active.clone()
    } else {
        slug.to_string()
    };
    let imported = layout::import_year_folder(dir)
        .is_ok_and(|data| st.storage.import_year(&slug, year, &data));
    drop(st);
    if !imported {
        show_toast(w, &tr(&lang, "t_invalid"));
        return;
    }
    refresh(w, state, None);
    show_toast(w, &tr(&lang, "t_import_ok"));
}

/// A file holding a whole profile creates one, any other goes into the picked year.
#[cfg(not(target_os = "android"))]
fn import(w: &AppWindow, state: &Arc<Mutex<AppState>>, raw: &str, slug: &str, year: &str) {
    let mut st = lock(state);
    let lang = st.storage.cfg.lang.clone();
    if let Ok(bundle) = serde_json::from_str::<ProfileBundle>(raw) {
        let slug = st.storage.import_profile(bundle);
        st.storage.switch_profile(&slug);
    } else {
        let Ok(data) = AppData::from_json(raw) else {
            show_toast(w, &tr(&lang, "t_invalid"));
            return;
        };
        if year == "all" {
            show_toast(w, &tr(&lang, "t_pick_year"));
            return;
        }
        let slug = if slug.is_empty() {
            st.storage.cfg.active.clone()
        } else {
            slug.to_string()
        };
        let year = year.parse().unwrap_or(st.storage.cfg.year);
        if !st.storage.import_year(&slug, year, &data) {
            show_toast(w, &tr(&lang, "t_invalid"));
            return;
        }
    }
    drop(st);
    refresh(w, state, None);
    show_toast(w, &tr(&lang, "t_import_ok"));
}

pub fn extract_host(url: &str) -> String {
    let s = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    s[..s.find('/').unwrap_or(s.len())].to_string()
}

/// Spawn a thread to resolve `host`:443, wait up to 6s, return the IP string or None.
/// On failure, the error string is returned so the caller can feed it to their step! macro.
pub fn resolve_dns(host: &str, lang: &str) -> Result<String, Error> {
    let (tx, rx) = std::sync::mpsc::channel();
    let host2 = host.to_string();
    std::thread::spawn(move || {
        let r = std::net::ToSocketAddrs::to_socket_addrs(&(host2.as_str(), 443u16))
            .map(|mut it| it.next().map(|a| a.ip().to_string()));
        let _ = tx.send(r);
    });
    match rx.recv_timeout(std::time::Duration::from_secs(6)) {
        Ok(Ok(Some(ip))) => Ok(ip),
        Ok(Ok(None)) => Err(Error::Message(format!(
            "3/4 FAIL {}: {}",
            tr(lang, "t_dns_empty"),
            host
        ))),
        Ok(Err(e)) => Err(Error::Message(format!("3/4 FAIL DNS: {}", e))),
        Err(_) => Err(Error::Message(format!(
            "3/4 FAIL {} 6s",
            tr(lang, "t_dns_timeout")
        ))),
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::model::Line;
    use crate::ui_tests::App;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn lines(app: &App) -> Vec<String> {
        let st = lock(&app.state);
        let month = st.storage.data.months.get("JAN");
        month.map_or_else(Vec::new, |m| {
            m.fixed.iter().map(|l| l.name.clone()).collect()
        })
    }

    fn filled() -> Result<App, slint::PlatformError> {
        let app = App::start()?;
        {
            let mut st = lock(&app.state);
            let month = st.storage.data.months.entry("JAN".into()).or_default();
            month.fixed.push(Line::new("Rent"));
            st.storage.save();
        }
        Ok(app)
    }

    fn profiles(app: &App) -> usize {
        lock(&app.state).storage.cfg.profiles.len()
    }

    #[test]
    fn an_exported_profile_is_imported_as_a_new_one() -> Outcome {
        let app = filled()?;
        let bundle = lock(&app.state).storage.export_profile("default");
        import(
            &app.window,
            &app.state,
            &bundle.ok_or("no export")?,
            "",
            "all",
        );
        assert_eq!(profiles(&app), 2);
        assert_eq!(lines(&app), ["Rent"]);
        Ok(())
    }

    #[test]
    fn a_year_file_goes_into_the_picked_year_only() -> Outcome {
        let app = filled()?;
        let file = lock(&app.state).storage.export_json("default", 2026);
        let file = file.ok_or("no export")?;
        lock(&app.state).storage.reset();
        import(&app.window, &app.state, &file, "", "all");
        import(&app.window, &app.state, "not json", "", "2026");
        import(&app.window, &app.state, "{}", "", "2026");
        assert!(lines(&app).is_empty());
        import(&app.window, &app.state, &file, "", "2026");
        assert_eq!(lines(&app), ["Rent"]);
        assert_eq!(profiles(&app), 1);
        Ok(())
    }

    #[test]
    fn a_json_export_is_one_file_for_a_year_or_the_profile() -> Outcome {
        let app = filled()?;
        let st = lock(&app.state);
        let (file, _) = json_export(&st.storage, "default", "2026").ok_or("no export")?;
        assert_eq!(file, "Oxycash_default_2026.json");
        let (file, json) = json_export(&st.storage, "default", "all").ok_or("no export")?;
        assert_eq!(file, "Oxycash_default.json");
        assert!(serde_json::from_str::<ProfileBundle>(&json).is_ok());
        Ok(())
    }

    #[test]
    fn folders_are_imported_as_a_profile_or_a_year() -> Outcome {
        let app = filled()?;
        let json = lock(&app.state).storage.export_profile("default");
        let bundle: ProfileBundle = serde_json::from_str(&json.ok_or("no export")?)?;
        let dir = crate::settings::app_dir().join("exported");
        layout::export(&dir, &bundle)?;
        import_folder(&app.window, &app.state, &dir);
        assert_eq!(profiles(&app), 2);

        lock(&app.state).storage.reset();
        // A year folder of an earlier version
        let folder = dir.join("2026");
        std::fs::create_dir_all(&folder)?;
        let year: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("2026.json"))?)?;
        std::fs::write(folder.join("months.json"), year["months"].to_string())?;
        import_year_folder(&app.window, &app.state, &folder, "", "2026");
        assert_eq!(lines(&app), ["Rent"]);

        let nothing = crate::settings::app_dir().join("nothing");
        import_folder(&app.window, &app.state, &nothing);
        import_year_folder(&app.window, &app.state, &nothing, "", "2026");
        assert_eq!(profiles(&app), 2);
        Ok(())
    }

    #[test]
    fn the_host_of_an_address_is_found() {
        assert_eq!(
            extract_host("https://cloud.example.com/dav"),
            "cloud.example.com"
        );
        assert_eq!(extract_host("http://localhost:80"), "localhost:80");
        assert!(resolve_dns("localhost", "en").is_ok());
        assert!(resolve_dns("nowhere.invalid", "en").is_err());
    }
}

// oxycash-rs - callbacks_settings.rs
// Callbacks: WebDAV1/2 (save/test/clear), currency, language, theme, font scale,
// profile management, backup toggles, data dir, export/import/reset.
use slint::{ComponentHandle, Global};
use std::sync::{Arc, Mutex};

use crate::config::{DAV_FOLDER, base_dir, save_config};
use crate::fonts;
use crate::i18n::{self, tr};
use crate::layout;
use crate::model::detect_budget_month;
use crate::model::{AppData, Mode};
use crate::push::push_i18n;
use crate::push::{
    push_charts, push_currencies, push_debts, push_expenses, push_month, push_projection,
    push_savings, push_settings,
};
use crate::state::{AppState, lock};
use crate::storage::Storage;
use crate::sync;
use crate::ui_helpers::{apply_theme, show_toast, status_str};
use crate::webdav::{dav_test_http, make_client};
use crate::years::ProfileBundle;
use crate::{AppWindow, Palette};

#[cfg(not(target_os = "android"))]
fn save_file(w: &AppWindow, lang: &str, file: &str, extension: &str, bytes: &[u8]) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter(extension, &[extension])
        .set_file_name(file)
        .save_file()
    else {
        return;
    };
    match std::fs::write(&path, bytes) {
        Ok(()) => show_toast(w, &tr(lang, "t_exported")),
        Err(e) => show_toast(w, &format!("{}: {}", tr(lang, "t_error"), e)),
    }
}

#[cfg(target_os = "android")]
fn save_file(w: &AppWindow, lang: &str, file: &str, extension: &str, bytes: &[u8]) {
    let mime = match extension {
        "csv" => "text/csv",
        _ => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    };
    match crate::downloads::save(file, mime, bytes) {
        Ok(()) => show_toast(
            w,
            &format!("{}: {}", tr(lang, "t_exported"), crate::downloads::FOLDER),
        ),
        Err(e) => show_toast(w, &format!("{}: {}", tr(lang, "t_error"), e)),
    }
}

fn lang_of(state: &Arc<Mutex<AppState>>) -> String {
    lock(state).storage.cfg.lang.clone()
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    // ── WebDAV1 ───────────────────────────────────────────────────────────────

    // Save + reconnect DAV1
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_dav(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let url: String = w.get_settings_dav_url().into();
            let user: String = w.get_settings_dav_user().into();
            let pass: String = w.get_settings_dav_pass().into();
            st.storage.save_dropbox_token("");
            st.storage.save_onedrive_token("");
            st.storage.save_google_token("");
            st.storage.save_folder(&w.get_cloud_folder());
            st.storage.save_dav_config(&url, &user, &pass);
            w.set_settings_dav_status(tr(&st.storage.cfg.lang, "t_connecting").into());
            st.storage.load();
            drop(st);
            let lang = lang_of(&state_ref);
            sync::refresh(
                &w,
                &state_ref,
                Some(Box::new(move |w, ok| {
                    if ok {
                        w.set_settings_dav_status(tr(&lang, "t_connected").into());
                        show_toast(w, &tr(&lang, "t_dav_connected"));
                    }
                })),
            );
        });
    }

    // Progressive 4-step DAV1 test (runs in a thread)
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_test_dav(move || {
            let ww2 = ww.clone();
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let url: String = w.get_settings_dav_url().into();
            let user: String = w.get_settings_dav_user().into();
            let pass: String = w.get_settings_dav_pass().into();
            st.storage.save_folder(&w.get_cloud_folder());
            st.storage.save_dav_config(&url, &user, &pass);
            let dp = st.storage.cfg.dav_profile(&st.storage.cfg.active);
            let lang = st.storage.cfg.lang.clone();
            drop(st);
            w.set_settings_dav_status("1/4 init client…".into());

            let state_ref2 = state_ref.clone();
            let ww3 = ww2.clone();

            macro_rules! step {
                ($ww:expr, $msg:expr) => {{
                    let ww_ = $ww.clone();
                    let msg_ = $msg.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ww_.upgrade() {
                            w.set_settings_dav_status(msg_.into());
                        }
                    });
                }};
            }

            std::thread::spawn(move || {
                let client = match make_client() {
                    Ok(c) => c,
                    Err(e) => {
                        step!(ww3, format!("1/4 FAIL client: {}", e));
                        return;
                    }
                };
                step!(ww3, "2/4 TCP 1.1.1.1…");
                if let Err(e) = std::net::TcpStream::connect_timeout(
                    &std::net::SocketAddr::from(([1, 1, 1, 1], 443)),
                    std::time::Duration::from_secs(4),
                ) {
                    step!(ww3, format!("2/4 FAIL {}: {}", tr(&lang, "t_network"), e));
                    return;
                }

                step!(ww3, "3/4 DNS…");
                let host = extract_host(&dp.dav_url);
                let ip = match resolve_dns(&host, &lang) {
                    Ok(ip) => ip,
                    Err(e) => {
                        step!(ww3, e);
                        return;
                    }
                };

                step!(ww3, format!("4/4 HTTPS {} → {}…", host, ip));
                let (ok, msg) = dav_test_http(&dp, client, &lang);
                let msg2 = msg.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = ww3.upgrade() {
                        w.set_settings_dav_status(format!("4/4 {}", msg2).into());
                    }
                });
                let _ = slint::invoke_from_event_loop(move || {
                    let mut st = lock(&state_ref2);
                    if ok {
                        st.storage.dav_ok = true;
                    }
                    let status = status_str(st.storage.status()).to_string();
                    drop(st);
                    if let Some(w) = ww2.upgrade() {
                        w.set_sync_status(status.into());
                        show_toast(&w, &msg);
                    }
                });
            });
        });
    }

    // Clear DAV1
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_clear_dav(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.save_dav_config("", "", "");
            st.storage.dav_ok = false;
            w.set_settings_dav_url("".into());
            w.set_settings_dav_user("".into());
            w.set_settings_dav_pass("".into());
            w.set_settings_dav_status(tr(&st.storage.cfg.lang, "t_config_cleared").into());
            w.set_sync_status(status_str(st.storage.status()).into());
            push_settings(&w, &st);
            crate::push::push_categories(&w, &st);
            show_toast(&w, &tr(&st.storage.cfg.lang, "t_config_cleared"));
        });
    }

    // ── WebDAV2 ───────────────────────────────────────────────────────────────

    // Save + reconnect DAV2
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_dav2(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let url: String = w.get_settings_dav2_url().into();
            let user: String = w.get_settings_dav2_user().into();
            let pass: String = w.get_settings_dav2_pass().into();
            let enabled: bool = w.get_settings_dav2_enabled();
            st.storage.save_dav2_config(&url, &user, &pass, enabled);
            w.set_settings_dav2_status(tr(&st.storage.cfg.lang, "t_connecting").into());
            st.storage.load();
            drop(st);
            let lang = lang_of(&state_ref);
            sync::refresh(
                &w,
                &state_ref,
                Some(Box::new(move |w, ok| {
                    if ok {
                        w.set_settings_dav2_status(tr(&lang, "t_connected").into());
                        show_toast(w, &format!("2 · {}", tr(&lang, "t_dav_connected")));
                    } else {
                        w.set_settings_dav2_status(tr(&lang, "t_dav_failed_hint").into());
                        show_toast(w, &format!("2 · {}", tr(&lang, "t_dav_failed")));
                    }
                })),
            );
        });
    }

    // Progressive 4-step DAV2 test (runs in a thread)
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_test_dav2(move || {
            let ww2 = ww.clone();
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let url: String = w.get_settings_dav2_url().into();
            let user: String = w.get_settings_dav2_user().into();
            let pass: String = w.get_settings_dav2_pass().into();
            let enabled: bool = w.get_settings_dav2_enabled();
            st.storage.save_dav2_config(&url, &user, &pass, enabled);
            let dp = st.storage.cfg.dav2_profile(&st.storage.cfg.active.clone());
            let lang = st.storage.cfg.lang.clone();
            drop(st);
            w.set_settings_dav2_status("1/4 init client…".into());

            let state_ref2 = state_ref.clone();
            let ww3 = ww2.clone();

            macro_rules! step {
                ($ww:expr, $msg:expr) => {{
                    let ww_ = $ww.clone();
                    let msg_ = $msg.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ww_.upgrade() {
                            w.set_settings_dav2_status(msg_.into());
                        }
                    });
                }};
            }

            std::thread::spawn(move || {
                let client = match make_client() {
                    Ok(c) => c,
                    Err(e) => {
                        step!(ww3, format!("1/4 FAIL client: {}", e));
                        return;
                    }
                };
                step!(ww3, "2/4 TCP 1.1.1.1…");
                if let Err(e) = std::net::TcpStream::connect_timeout(
                    &std::net::SocketAddr::from(([1, 1, 1, 1], 443)),
                    std::time::Duration::from_secs(4),
                ) {
                    step!(ww3, format!("2/4 FAIL {}: {}", tr(&lang, "t_network"), e));
                    return;
                }

                step!(ww3, "3/4 DNS…");
                let host = extract_host(&dp.dav_url);
                let ip = match resolve_dns(&host, &lang) {
                    Ok(ip) => ip,
                    Err(e) => {
                        step!(ww3, e);
                        return;
                    }
                };

                step!(ww3, format!("4/4 HTTPS {} → {}…", host, ip));
                let (_ok, msg) = dav_test_http(&dp, client, &lang);
                let msg2 = msg.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = ww3.upgrade() {
                        w.set_settings_dav2_status(format!("4/4 {}", msg2).into());
                    }
                });
                let _ = slint::invoke_from_event_loop(move || {
                    let st = lock(&state_ref2);
                    let status = status_str(st.storage.status()).to_string();
                    drop(st);
                    if let Some(w) = ww2.upgrade() {
                        w.set_sync_status(status.into());
                        show_toast(&w, &msg);
                    }
                });
            });
        });
    }

    // Clear DAV2
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_clear_dav2(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.save_dav2_config("", "", "", false);
            w.set_settings_dav2_url("".into());
            w.set_settings_dav2_user("".into());
            w.set_settings_dav2_pass("".into());
            w.set_settings_dav2_enabled(false);
            w.set_settings_dav2_status(tr(&st.storage.cfg.lang, "t_config_cleared").into());
            show_toast(
                &w,
                &format!("2 · {}", tr(&st.storage.cfg.lang, "t_config_cleared")),
            );
        });
    }

    // ── Currency / Lang / Theme / Font ────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_month_start(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage
                .set_month_start(&w.get_settings_month_start_edit());
            let day = st.storage.cfg.month_start;
            st.current_month = detect_budget_month(day).to_string();
            w.set_settings_month_start_edit(day.to_string().into());
            push_month(&w, &st);
            push_charts(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_currency(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let cur: String = w.get_settings_currency_edit().into();
            st.storage.set_currency(&cur);
            w.set_currency(st.storage.cfg.currency.clone().into());
            push_currencies(&w, &st);
            show_toast(&w, &tr(&st.storage.cfg.lang, "t_currency_saved"));
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_lang(move |code| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.set_lang(&code);
            fonts::prefer(i18n::resolve(&code));
            push_i18n(&w, &code);
            push_month(&w, &st);
            push_charts(&w, &st);
            push_debts(&w, &st);
            push_savings(&w, &st);
            push_expenses(&w, &st);
            push_projection(&w, &st);
            push_settings(&w, &st);
        });
    }

    {
        let ww = window.as_weak();
        window.on_toggle_theme(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let new_dark = !w.get_is_dark();
            w.set_is_dark(new_dark);
            apply_theme(&w, new_dark);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_font_scale_down(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.font_scale = (st.storage.cfg.font_scale - 2).max(-6);
            save_config(&st.storage.cfg);
            Palette::get(&w).set_font_offset(st.storage.cfg.font_scale as f32);
            show_toast(
                &w,
                &format!(
                    "{} {}",
                    tr(&st.storage.cfg.lang, "t_font"),
                    st.storage.cfg.font_scale
                ),
            );
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_font_scale_up(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.font_scale = (st.storage.cfg.font_scale + 2).min(8);
            save_config(&st.storage.cfg);
            Palette::get(&w).set_font_offset(st.storage.cfg.font_scale as f32);
            show_toast(
                &w,
                &format!(
                    "{} +{}",
                    tr(&st.storage.cfg.lang, "t_font"),
                    st.storage.cfg.font_scale
                ),
            );
        });
    }

    // ── Profiles ──────────────────────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_switch_profile(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.cfg.profiles.len() {
                let slug = st.storage.cfg.profiles[i].slug.clone();
                st.storage.switch_profile(&slug);
                crate::push::show_tutorial_if_due(&w, &st);
                drop(st);
                sync::refresh(&w, &state_ref, None);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_mode(move |code| {
            let (Some(w), Some(mode)) = (ww.upgrade(), Mode::from_code(&code)) else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.data.mode = Some(mode);
            st.storage
                .data
                .tabs
                .get_or_insert_with(Default::default)
                .apply_mode(mode);
            st.storage.save();
            push_settings(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        window.on_tutorial_closed(move |hide| {
            let mut st = lock(&state_ref);
            st.storage.data.tutorial = Some(!hide);
            st.storage.save();
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_profile(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.cfg.profiles.len() && st.storage.cfg.profiles.len() > 1 {
                let slug = st.storage.cfg.profiles[i].slug.clone();
                st.storage.delete_profile(&slug);
                st.storage.load();
                drop(st);
                sync::refresh(&w, &state_ref, None);
                show_toast(&w, &tr(&lang_of(&state_ref), "t_profile_deleted"));
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_profile(move |name, mode| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let n: String = name.into();
            let n = n.trim();
            if n.is_empty() {
                return;
            }
            let slug = st.storage.add_profile(n);
            st.storage.switch_profile(&slug);
            let mode = Mode::from_code(&mode).unwrap_or_default();
            st.storage.data.mode = Some(mode);
            st.storage
                .data
                .tabs
                .get_or_insert_with(Default::default)
                .apply_mode(mode);
            st.storage.save();
            drop(st);
            sync::refresh(&w, &state_ref, None);
            show_toast(
                &w,
                &format!("{} : {}", tr(&lang_of(&state_ref), "t_profile_created"), n),
            );
        });
    }

    // Rename profile
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_rename_profile(move |new_name| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let n: String = new_name.into();
            let old_slug = st.storage.cfg.active.clone();
            let _new_slug = st.storage.rename_profile(&old_slug, &n);
            // If slug changed, update active month key prefix is unaffected
            // (month keys are JAN/FEB/... not slug-based)
            st.storage.load();
            drop(st);
            sync::refresh(&w, &state_ref, None);
            show_toast(
                &w,
                &format!("{} : {}", tr(&lang_of(&state_ref), "t_profile_renamed"), n),
            );
        });
    }

    // ── Backup / Data dir ─────────────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_backup_local(move |val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.set_backup_local(val);
            w.set_settings_backup_local(val);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_backup_webdav(move |val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.set_backup_webdav(val);
            w.set_settings_backup_webdav(val);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_data_dir(move |path| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let p: String = path.into();
            st.storage.set_data_dir(&p);
            w.set_settings_data_dir_display(st.storage.data_dir_display().into());
            w.set_settings_backup_dir_display(st.storage.backup_dir_display().into());
            show_toast(&w, &tr(&st.storage.cfg.lang, "t_folder_saved"));
            drop(st);
            sync::refresh(&w, &state_ref, None);
        });
    }

    {
        let state_ref = state.clone();
        window.on_set_tab_visible(move |name, val| {
            let mut st = lock(&state_ref);
            let tabs = st.storage.data.tabs.get_or_insert_with(Default::default);
            match name.as_str() {
                "debts" => tabs.debts = val,
                "invoices" => tabs.invoices = val,
                "journal" => tabs.journal = val,
                "savings" => tabs.savings = val,
                "expenses" => tabs.expenses = val,
                "projection" => tabs.projection = val,
                "rebates" => tabs.rebates = val,
                "categories" => tabs.categories = val,
                "charts" => tabs.charts = val,
                _ => return,
            }
            st.storage.save();
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_year(move |year| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let Ok(year) = year.parse() else {
                return;
            };
            lock(&state_ref).storage.switch_year(year);
            sync::refresh(&w, &state_ref, None);
        });
    }

    // ── Export / Import / Reset ───────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_do_export(move |slug, year| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            // Empty until something else than what is shown is picked
            let slug = if slug.is_empty() {
                st.storage.cfg.active.clone()
            } else {
                slug.to_string()
            };
            let lang = st.storage.cfg.lang.clone();
            let bundle = if year == "all" {
                st.storage
                    .export_profile(&slug)
                    .and_then(|json| serde_json::from_str::<ProfileBundle>(&json).ok())
            } else {
                year_bundle(
                    &st.storage,
                    &slug,
                    year.parse().unwrap_or(st.storage.cfg.year),
                )
            };
            let Some(bundle) = bundle else {
                show_toast(&w, &tr(&lang, "t_nothing"));
                return;
            };
            drop(st);
            #[cfg(not(target_os = "android"))]
            let parent = rfd::FileDialog::new().pick_folder();
            #[cfg(target_os = "android")]
            let parent = dirs::data_local_dir();
            let Some(parent) = parent else {
                return;
            };
            // Laid out as on the server, so that the years of a profile share one folder
            let root = if parent.ends_with(DAV_FOLDER) {
                parent
            } else {
                parent.join(DAV_FOLDER)
            };
            // An export is not encrypted and must never land on the data of the app
            let own = base_dir(&lock(&state_ref).storage.cfg);
            if root
                .canonicalize()
                .is_ok_and(|root| own.canonicalize().is_ok_and(|own| own == root))
            {
                show_toast(&w, &format!("{}: {}", tr(&lang, "t_error"), root.display()));
                return;
            }
            let dir = root.join(layout::FOLDER).join(&slug);
            match layout::export(&dir, &bundle) {
                Ok(()) => show_toast(&w, &tr(&lang, "t_exported")),
                Err(e) => show_toast(&w, &format!("{}: {}", tr(&lang, "t_error"), e)),
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_do_export_report(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            let lang = st.storage.cfg.lang.clone();
            let year = st.storage.cfg.year;
            let bytes = crate::report::build(&st.storage.data, &lang, year);
            let file = format!("Oxycash_{}_{year}.xlsx", st.storage.active_profile().slug);
            drop(st);
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(e) => {
                    show_toast(&w, &format!("{}: {}", tr(&lang, "t_error"), e));
                    return;
                }
            };
            save_file(&w, &lang, &file, "xlsx", &bytes);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_do_export_csv(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            let lang = st.storage.cfg.lang.clone();
            let year = st.storage.cfg.year;
            let text = crate::report::csv(&st.storage.data, &lang);
            let file = format!("Oxycash_{}_{year}.csv", st.storage.active_profile().slug);
            drop(st);
            save_file(&w, &lang, &file, "csv", text.as_bytes());
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_do_import(move |slug, year| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            #[cfg(not(target_os = "android"))]
            {
                let path = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .pick_file();
                if let Some(p) = path {
                    match crate::crypt::read(&p) {
                        Ok(raw) if layout::is_folder_entry(&p, &raw) => {
                            if let Some(dir) = p.parent() {
                                import_folder(&w, &state_ref, dir);
                            }
                        }
                        Ok(raw) => import(&w, &state_ref, &raw, &slug, &year),
                        Err(e) => show_toast(
                            &w,
                            &format!("{}: {}", tr(&lang_of(&state_ref), "t_error"), e),
                        ),
                    }
                }
            }
            #[cfg(target_os = "android")]
            {
                let _ = (slug, year);
                show_toast(&w, &tr(&lang_of(&state_ref), "t_no_import"));
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_do_import_folder(move |slug, year| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            #[cfg(not(target_os = "android"))]
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                // A whole profile is never poured into an existing one
                if year == "all" || layout::is_profile_folder(&dir) {
                    import_folder(&w, &state_ref, &dir);
                } else {
                    import_year_folder(&w, &state_ref, &dir, &slug, &year);
                }
            }
            #[cfg(target_os = "android")]
            {
                let _ = (slug, year);
                show_toast(&w, &tr(&lang_of(&state_ref), "t_no_import"));
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_do_reset(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if !st.storage.reset() {
                show_toast(&w, &tr(&st.storage.cfg.lang, "t_error"));
                return;
            }
            push_month(&w, &st);
            push_charts(&w, &st);
            push_debts(&w, &st);
            push_savings(&w, &st);
            push_expenses(&w, &st);
            push_projection(&w, &st);
            crate::push::push_rebates(&w, &st);
            show_toast(&w, &tr(&st.storage.cfg.lang, "t_reset_done"));
        });
    }
}

// ── Private helpers ───────────────────────────────────────────────────────────

/// One year of a profile with its shared lists.
fn year_bundle(storage: &Storage, slug: &str, year: i16) -> Option<ProfileBundle> {
    let data = AppData::from_json(&storage.export_json(slug, year)?).ok()?;
    let name = storage.cfg.profiles.iter().find(|p| p.slug == slug)?;
    let mut shared = data.clone();
    shared.set_year_part(AppData::default());
    Some(ProfileBundle {
        name: name.name.clone(),
        shared,
        years: [(year, data.year_part())].into(),
    })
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
    sync::refresh(w, state, None);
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
    sync::refresh(w, state, None);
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
    sync::refresh(w, state, None);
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
pub fn resolve_dns(host: &str, lang: &str) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let host2 = host.to_string();
    std::thread::spawn(move || {
        let r = std::net::ToSocketAddrs::to_socket_addrs(&(host2.as_str(), 443u16))
            .map(|mut it| it.next().map(|a| a.ip().to_string()));
        let _ = tx.send(r);
    });
    match rx.recv_timeout(std::time::Duration::from_secs(6)) {
        Ok(Ok(Some(ip))) => Ok(ip),
        Ok(Ok(None)) => Err(format!("3/4 FAIL {}: {}", tr(lang, "t_dns_empty"), host)),
        Ok(Err(e)) => Err(format!("3/4 FAIL DNS: {}", e)),
        Err(_) => Err(format!("3/4 FAIL {} 6s", tr(lang, "t_dns_timeout"))),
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
    fn folders_are_imported_as_a_profile_or_a_year() -> Outcome {
        let app = filled()?;
        let json = lock(&app.state).storage.export_profile("default");
        let bundle: ProfileBundle = serde_json::from_str(&json.ok_or("no export")?)?;
        let dir = crate::config::app_dir().join("exported");
        layout::export(&dir, &bundle)?;
        import_folder(&app.window, &app.state, &dir);
        assert_eq!(profiles(&app), 2);

        lock(&app.state).storage.reset();
        import_year_folder(&app.window, &app.state, &dir.join("2026"), "", "2026");
        assert_eq!(lines(&app), ["Rent"]);

        let nothing = crate::config::app_dir().join("nothing");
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

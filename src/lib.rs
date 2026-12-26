#![allow(non_snake_case)]

#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod ui {
    slint::include_modules!();
}
pub use ui::*;

mod annual_report;
mod applock;
mod callbacks_budget;
mod callbacks_cloud;
mod callbacks_data;
mod callbacks_details;
mod callbacks_exercise;
mod callbacks_misc;
mod callbacks_rates;
mod callbacks_rebates;
mod callbacks_settings;
#[cfg(not(target_os = "android"))]
mod camt;
mod compute;
mod config;
mod conflicts;
mod crypt;
#[cfg(target_os = "android")]
mod downloads;
mod dropbox;
mod error;
mod exercise;
mod fonts;
mod google;
mod i18n;
#[cfg(not(target_os = "android"))]
mod import;
#[cfg(not(target_os = "android"))]
mod import_ui;
mod layout;
mod members;
mod merge;
mod model;
mod money;
mod nextcloud;
mod notify;
mod oauth;
mod onedrive;
mod pdf;
mod profiles;
mod push;
mod qr_bill;
mod rates;
mod rebates;
mod reminders;
mod remote;
mod report;
#[cfg(not(target_os = "android"))]
mod restore_ui;
mod seal;
mod search;
mod secrets;
mod shared;
#[cfg(feature = "screenshots")]
mod shots;
mod state;
mod storage;
mod sync;
mod theme;
mod ui_helpers;
mod webdav;
#[cfg(target_os = "android")]
mod widget;
#[cfg(not(target_os = "android"))]
mod window_state;
mod workbook;
#[cfg(not(target_os = "android"))]
mod workbook_read;
mod years;

use std::sync::{Arc, Mutex};

use compute::sync_expenses_from_months;
use push::{
    push_charts, push_debts, push_expenses, push_i18n, push_month, push_projection, push_savings,
    push_settings,
};
use state::{AppState, lock};
use ui_helpers::{apply_theme, month_key_to_tab, status_str};

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    if let Some(path) = app.internal_data_path() {
        config::set_android_data_dir(path);
    }
    notify::init(app.clone());
    let result = slint::android::init(app)
        .map_err(|e| e.to_string())
        .and_then(|()| run().map_err(|e| e.to_string()));
    if let Err(e) = result {
        webdav::log_dav(&config::load_config(), &format!("start failed: {e}"));
    }
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .select()?;
    if let Err(e) = slint::set_xdg_app_id("io.github.promethyxx.Oxycash") {
        eprintln!("Failed to set the application id: {e}");
    }
    run()
}

fn run() -> Result<(), slint::PlatformError> {
    let mut app = AppState::new();
    let year = years::current(app.storage.cfg.month_start);
    if year != app.storage.cfg.year {
        app.storage.switch_year(year);
    }
    let state = Arc::new(Mutex::new(app));
    let window = AppWindow::new()?;

    setup(&window, &state);

    sync::watch(&window, &state);
    sync::refresh(&window, &state, None);
    let _reminders = notify::watch();
    #[cfg(target_os = "android")]
    slint::Timer::single_shot(std::time::Duration::from_millis(800), || {
        notify::request_permission();
    });

    #[cfg(all(not(target_os = "android"), not(feature = "screenshots")))]
    window_state::restore(&window);

    #[cfg(feature = "screenshots")]
    let _shots = shots::start(&window, &state);

    window.run()
}

fn setup(window: &AppWindow, state: &state::Shared) {
    // Initial data push
    {
        let mut st = lock(state);
        sync_expenses_from_months(&mut st);
        window.set_app_version(env!("CARGO_PKG_VERSION").into());
        window.set_current_tab(month_key_to_tab(&st.current_month));
        window.set_profile_name(st.storage.active_profile().name.clone().into());
        window.set_currency(st.storage.cfg.currency.clone().into());
        window.set_sync_status(status_str(st.storage.status()).into());
        fonts::register();
        fonts::prefer(i18n::resolve(&st.storage.cfg.lang));
        push_month(window, &st);
        push_charts(window, &st);
        push_debts(window, &st);
        push_savings(window, &st);
        push_expenses(window, &st);
        push_projection(window, &st);
        push::push_rebates(window, &st);
        push::push_rates(window, &st);
        push::push_exercise(window, &st);
        push_settings(window, &st);
        push::show_tutorial_if_due(window, &st);
        Details::get(window).set_inline_category(cfg!(not(target_os = "android")));
        callbacks_details::start(window, &st);
        apply_theme(window, true);
        #[cfg(target_os = "android")]
        window.set_status_bar_height(48.0);
        push_i18n(window, &st.storage.cfg.lang);
        Palette::get(window).set_font_offset(st.storage.cfg.font_scale as f32);
    }

    // Register all callbacks
    callbacks_budget::register(window, state);
    callbacks_data::register(window, state);
    callbacks_settings::register(window, state);
    callbacks_misc::register(window, state);
    callbacks_cloud::register(window, state);
    callbacks_details::register(window, state);
    callbacks_rebates::register(window, state);
    callbacks_rates::register(window, state);
    callbacks_exercise::register(window, state);
    conflicts::register(window, state);
    search::register(window, state);
    #[cfg(not(target_os = "android"))]
    import_ui::register(window, state);
    #[cfg(not(target_os = "android"))]
    restore_ui::register(window, state);
}

#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod test_dav;
#[cfg(test)]
mod ui_action_tests;
#[cfg(all(test, not(target_os = "android")))]
mod ui_tests;

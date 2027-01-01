#![allow(non_snake_case)]

#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod ui {
    slint::include_modules!();
}
pub use ui::*;

mod accounting;
mod callbacks;
mod cloud;
mod compute;
mod error;
mod files;
mod fonts;
mod i18n;
#[cfg(not(target_os = "android"))]
mod import_ui;
mod layout;
mod model;
mod money;
mod platform;
mod profiles;
mod push;
mod rates;
mod rebates;
mod reminders;
#[cfg(not(target_os = "android"))]
mod restore_ui;
mod search;
mod security;
mod settings;
mod shared;
#[cfg(feature = "screenshots")]
mod shots;
mod state;
mod storage;
mod sync;
#[cfg(test)]
mod sync_tests;
mod theme;
mod ui_helpers;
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
        settings::set_android_data_dir(path);
    }
    platform::notify::init(app.clone());
    let result = slint::android::init(app)
        .map_err(|e| e.to_string())
        .and_then(|()| run().map_err(|e| e.to_string()));
    if let Err(e) = result {
        settings::log_dav(&settings::load_config(), &format!("start failed: {e}"));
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

    callbacks::sync::watch(&window, &state);
    callbacks::sync::refresh(&window, &state, None);
    let _reminders = platform::notify::watch();
    #[cfg(target_os = "android")]
    slint::Timer::single_shot(std::time::Duration::from_millis(800), || {
        platform::notify::request_permission();
    });

    #[cfg(all(not(target_os = "android"), not(feature = "screenshots")))]
    platform::window_state::restore(&window);

    #[cfg(feature = "screenshots")]
    let _shots = shots::start(&window, &state);

    window.run()
}

fn setup(window: &AppWindow, state: &state::Shared) {
    // Initial data push
    {
        let mut st = lock(state);
        sync_expenses_from_months(&mut st.storage.data);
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
        callbacks::details::start(window, &st);
        apply_theme(window, true);
        #[cfg(target_os = "android")]
        window.set_status_bar_height(48.0);
        push_i18n(window, &st.storage.cfg.lang);
        Palette::get(window).set_font_offset(st.storage.cfg.font_scale as f32);
    }

    // Register all callbacks
    callbacks::budget::register(window, state);
    callbacks::data::register(window, state);
    callbacks::settings::register(window, state);
    callbacks::misc::register(window, state);
    callbacks::cloud::register(window, state);
    callbacks::details::register(window, state);
    callbacks::rebates::register(window, state);
    callbacks::rates::register(window, state);
    callbacks::exercise::register(window, state);
    callbacks::conflicts::register(window, state);
    search::register(window, state);
    #[cfg(not(target_os = "android"))]
    import_ui::register(window, state);
    #[cfg(not(target_os = "android"))]
    restore_ui::register(window, state);
}

#[cfg(test)]
mod ui_action_tests;
#[cfg(all(test, not(target_os = "android")))]
mod ui_tests;

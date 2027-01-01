// oxycash-rs - push/settings.rs
use crate::settings::Service;
use slint::{Global, ModelRc, SharedString, VecModel};

use super::month::push_details;
use crate::cloud::nextcloud;
use crate::i18n;
use crate::model::Mode;
use crate::state::AppState;
use crate::years;
use crate::{AppWindow, Choice, Details, ProfileItem, SyncSeal};

pub const NEXTCLOUD: i32 = 0;
pub const DROPBOX: i32 = 1;
pub const WEBDAV: i32 = 2;
pub const ONEDRIVE: i32 = 3;
pub const GOOGLE: i32 = 4;

const CURRENCIES: [(&str, &str); 10] = [
    ("$", "cur_usd"),
    ("€", "cur_eur"),
    ("£", "cur_gbp"),
    ("¥", "cur_jpy"),
    ("CHF", "cur_chf"),
    ("CNY", "cur_cny"),
    ("AUD", "cur_aud"),
    ("CAD", "cur_cad"),
    ("HKD", "cur_hkd"),
    ("NZD", "cur_nzd"),
];

/// The known currencies sorted by name, plus the typed one when it is none of them.
pub fn push_currencies(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let mut known: Vec<(&str, String)> = CURRENCIES
        .iter()
        .map(|&(code, key)| (code, format!("{} ({code})", i18n::tr(&cfg.lang, key))))
        .collect();
    known.sort_by_key(|(_, name)| name.to_lowercase());
    if !known.iter().any(|(code, _)| *code == cfg.currency) {
        known.push((&cfg.currency, cfg.currency.clone()));
    }
    let currencies: Vec<Choice> = known
        .into_iter()
        .map(|(code, name)| Choice {
            code: code.into(),
            name: name.into(),
        })
        .collect();
    window.set_settings_currencies(ModelRc::new(VecModel::from(currencies)));
}

/// Open the tutorial of the active profile unless it asked not to see it again.
pub fn show_tutorial_if_due(window: &AppWindow, state: &AppState) {
    // Its choice is only known once the profile is open
    if crate::security::crypt::locked(&state.storage.cfg.active) {
        return;
    }
    let hidden = state.storage.data.tutorial == Some(false);
    window.set_tutorial_hide(hidden);
    if !hidden {
        window.set_tutorial_step(0);
        window.set_tutorial_open(true);
    }
}

pub fn push_last_success(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let last = crate::shared::last_success(cfg, &cfg.active).unwrap_or_default();
    SyncSeal::get(window).set_last_success(last.into());
}

pub fn push_settings(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    SyncSeal::get(window).set_enabled(cfg.sync_phrases.contains_key(&cfg.active));
    push_last_success(window, state);
    let cfg = &state.storage.cfg;
    let active_slug = &cfg.active;

    let items: Vec<ProfileItem> = cfg
        .profiles
        .iter()
        .enumerate()
        .map(|(i, p)| ProfileItem {
            name: p.name.clone().into(),
            slug: p.slug.clone().into(),
            active: p.slug == *active_slug,
            idx: i as i32,
        })
        .collect();
    window.set_settings_profiles(ModelRc::new(VecModel::from(items)));
    window.set_settings_active_slug(active_slug.as_str().into());
    let profiles: Vec<Choice> = cfg
        .profiles
        .iter()
        .map(|p| Choice {
            code: p.slug.as_str().into(),
            name: p.name.as_str().into(),
        })
        .collect();
    window.set_settings_profile_choices(ModelRc::new(VecModel::from(profiles)));
    let years: Vec<Choice> = years::all()
        .map(|year| Choice {
            code: year.to_string().into(),
            name: year.to_string().into(),
        })
        .collect();
    let every_year = Choice {
        code: "all".into(),
        name: i18n::tr(&cfg.lang, "cfg_all_years").into(),
    };
    let io_years: Vec<Choice> = std::iter::once(every_year)
        .chain(years.iter().cloned())
        .collect();
    let year_labels: Vec<SharedString> = years.iter().map(|y| y.name.clone()).collect();
    window.set_settings_years(ModelRc::new(VecModel::from(year_labels)));
    let year_index = years::all().position(|year| year == cfg.year);
    window.set_settings_year_index(year_index.map_or(-1, |i| i as i32));
    window.set_settings_io_years(ModelRc::new(VecModel::from(io_years)));
    window.set_settings_year(cfg.year.to_string().into());

    let automatic = (i18n::AUTO, i18n::tr(&cfg.lang, "lang_auto"));
    let languages: Vec<Choice> = std::iter::once(automatic)
        .chain(i18n::languages())
        .map(|(code, name)| Choice {
            code: code.into(),
            name: name.into(),
        })
        .collect();
    window.set_settings_languages(ModelRc::new(VecModel::from(languages)));
    push_currencies(window, state);
    window.set_settings_lang(cfg.lang.as_str().into());

    // DAV credentials are global
    window.set_settings_dav_url(cfg.dav_url.clone().into());
    window.set_settings_dav_user(cfg.dav_user.clone().into());
    window.set_settings_dav_pass(cfg.dav_pass.clone().into());
    window.set_settings_dav2_url(cfg.dav2_url.clone().into());
    window.set_settings_dav2_user(cfg.dav2_user.clone().into());
    window.set_settings_dav2_pass(cfg.dav2_pass.clone().into());
    window.set_settings_dav2_enabled(cfg.dav2_enabled);

    let nextcloud_server = nextcloud::server_of(&cfg.dav_url);
    let service = cfg.service();
    let (provider, name) = if let Some(service) = service {
        match service {
            Service::Dropbox => (DROPBOX, "Dropbox"),
            Service::OneDrive => (ONEDRIVE, "OneDrive"),
            Service::Google => (GOOGLE, "Google Drive"),
        }
    } else if nextcloud_server.is_some() {
        (NEXTCLOUD, "Nextcloud")
    } else if cfg.has_dav() {
        (WEBDAV, "WebDAV")
    } else {
        (NEXTCLOUD, "WebDAV")
    };
    window.set_cloud_provider(provider);
    window.set_cloud_folder(cfg.folder.as_str().into());
    Details::get(window).set_saved_folder(cfg.folder.as_str().into());
    window.set_cloud_name(name.into());
    window.set_cloud_server(nextcloud_server.unwrap_or_default().into());
    window.set_dropbox_connected(service == Some(Service::Dropbox));
    window.set_onedrive_connected(service == Some(Service::OneDrive));
    window.set_google_connected(service == Some(Service::Google));
    window
        .set_nextcloud_connected(service.is_none() && cfg.has_dav() && nextcloud_server.is_some());

    let prof = state.storage.active_profile();
    window.set_settings_currency_edit(cfg.currency.clone().into());
    window.set_profile_name(prof.name.clone().into());
    window.set_currency(cfg.currency.clone().into());
    window.set_settings_month_start_edit(cfg.month_start.to_string().into());
    window.set_settings_backup_local(cfg.backup_local);
    window.set_settings_backup_webdav(cfg.backup_webdav);
    window.set_settings_data_dir_display(state.storage.data_dir_display().into());
    window.set_settings_backup_dir_display(state.storage.backup_dir_display().into());
    window.set_settings_data_dir_edit(cfg.data_dir.clone().into());
    let tabs = state.storage.data.tabs.clone().unwrap_or_default();
    window.set_show_debts(tabs.debts);
    window.set_show_invoices(tabs.invoices);
    window.set_show_journal(tabs.journal);
    window.set_show_savings(tabs.savings);
    window.set_show_expenses(tabs.expenses);
    window.set_show_projection(tabs.projection);
    window.set_show_rebates(tabs.rebates);
    window.set_show_exercise(tabs.exercise);
    window.set_show_rates(tabs.rates);
    window.set_show_categories(tabs.categories);
    window.set_show_charts(tabs.charts);
    let modes: Vec<Choice> = Mode::ALL
        .into_iter()
        .map(|mode| Choice {
            code: mode.code().into(),
            name: i18n::tr(&cfg.lang, mode.label_key()).into(),
        })
        .collect();
    window.set_settings_mode_choices(ModelRc::new(VecModel::from(modes)));
    window.set_settings_active_mode(state.storage.data.mode().code().into());
    window.set_tutorial_hide(state.storage.data.tutorial == Some(false));
    if crate::settings::vault_refused() {
        window.set_settings_dav_status(i18n::tr(&cfg.lang, "t_vault_failed").into());
    }
    push_details(window, state);
}

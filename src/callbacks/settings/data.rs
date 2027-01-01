use super::*;
use crate::Tab;
use crate::callbacks::sync::refresh;
use crate::callbacks::{Cx, handler};

pub(super) fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let cx = Cx::new(window, state);
    // ── Backup / Data dir ─────────────────────────────────────────────────────

    window.on_set_backup_local(handler!(cx, |w, st, val| {
        st.storage.set_backup_local(val);
        w.set_settings_backup_local(val);
    }));

    window.on_set_backup_webdav(handler!(cx, |w, st, val| {
        st.storage.set_backup_webdav(val);
        w.set_settings_backup_webdav(val);
    }));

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
            refresh(&w, &state_ref, None);
        });
    }

    {
        let state_ref = state.clone();
        window.on_set_tab_visible(move |tab, val| {
            let mut st = lock(&state_ref);
            let tabs = st.storage.data.tabs.get_or_insert_with(Default::default);
            match tab {
                Tab::Debts => tabs.debts = val,
                Tab::Invoices => tabs.invoices = val,
                Tab::Journal => tabs.journal = val,
                Tab::Savings => tabs.savings = val,
                Tab::Expenses => tabs.expenses = val,
                Tab::Projection => tabs.projection = val,
                Tab::Rebates => tabs.rebates = val,
                Tab::Exercise => tabs.exercise = val,
                Tab::Rates => tabs.rates = val,
                Tab::Categories => tabs.categories = val,
                Tab::Charts => tabs.charts = val,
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
            refresh(&w, &state_ref, None);
        });
    }

    // ── Export / Import / Reset ───────────────────────────────────────────────

    window.on_do_export(handler!(cx, |w, st, slug, year| {
        // Empty until something else than what is shown is picked
        let slug = if slug.is_empty() {
            st.storage.cfg.active.clone()
        } else {
            slug.to_string()
        };
        let lang = st.storage.cfg.lang.clone();
        let locked = crate::security::crypt::locked(&slug);
        let export = json_export(&st.storage, &slug, &year);
        drop(st);
        match export {
            None if locked => show_toast(&w, &tr(&lang, "t_profile_locked")),
            Some((file, json)) => save_file(&w, &lang, &file, "json", json.as_bytes()),
            None => show_toast(&w, &tr(&lang, "t_nothing")),
        }
    }));

    window.on_do_export_report(handler!(cx, |w, st| {
        let lang = st.storage.cfg.lang.clone();
        let year = st.storage.cfg.year;
        let bytes = crate::accounting::report::build(&st.storage.data, &lang, year);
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
    }));

    window.on_do_export_csv(handler!(cx, |w, st| {
        let lang = st.storage.cfg.lang.clone();
        let year = st.storage.cfg.year;
        let text = crate::accounting::report::csv(&st.storage.data, &lang);
        let file = format!("Oxycash_{}_{year}.csv", st.storage.active_profile().slug);
        drop(st);
        save_file(&w, &lang, &file, "csv", text.as_bytes());
    }));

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
                    match crate::security::crypt::read(&p) {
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

    window.on_do_reset(handler!(cx, |w, st| {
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
    }));
}

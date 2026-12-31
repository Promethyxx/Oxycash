use super::*;

pub(super) fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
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
                "exercise" => tabs.exercise = val,
                "rates" => tabs.rates = val,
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
            let locked = crate::security::crypt::locked(&slug);
            let export = json_export(&st.storage, &slug, &year);
            drop(st);
            match export {
                None if locked => show_toast(&w, &tr(&lang, "t_profile_locked")),
                Some((file, json)) => save_file(&w, &lang, &file, "json", json.as_bytes()),
                None => show_toast(&w, &tr(&lang, "t_nothing")),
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
            let text = crate::accounting::report::csv(&st.storage.data, &lang);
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

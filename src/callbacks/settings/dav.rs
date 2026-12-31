use super::*;

pub(super) fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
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
}

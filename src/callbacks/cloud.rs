// oxycash-rs - callbacks/cloud.rs
// Browser sign-in to Nextcloud, Dropbox, OneDrive and Google Drive.
use crate::cloud::webdav::same_origin;
use crate::error::Error;
use slint::{ComponentHandle, Global};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::cloud::webdav::{log_dav, make_client};
use crate::i18n::tr;
use crate::push::push_settings;
use crate::settings::{backup_local, cloud_path};
use crate::state::{AppState, lock};
use crate::ui_helpers::{show_toast, status_str};
use crate::{
    AppWindow, Details, SyncSeal, cloud::dropbox, cloud::google, cloud::nextcloud, cloud::oauth,
    cloud::onedrive, cloud::sync, security::seal,
};

pub const NEXTCLOUD: i32 = 0;
pub const DROPBOX: i32 = 1;
pub const WEBDAV: i32 = 2;
pub const ONEDRIVE: i32 = 3;
pub const GOOGLE: i32 = 4;

const GIVE_UP_AFTER: Duration = Duration::from_secs(10 * 60);
const POLL_EVERY: Duration = Duration::from_secs(2);

/// Only the latest attempt counts: starting or cancelling one retires the others.
static ATTEMPT: AtomicU64 = AtomicU64::new(0);

enum Connected {
    Nextcloud {
        url: String,
        user: String,
        pass: String,
    },
    Dropbox(String),
    OneDrive(String),
    Google(String),
}

#[cfg(not(target_os = "android"))]
fn open_browser(url: &str) -> Result<(), Error> {
    webbrowser::open(url).map_err(|e| Error::Message(format!("browser: {e}")))
}

#[cfg(target_os = "android")]
fn open_browser(url: &str) -> Result<(), Error> {
    use jni::objects::{JObject, JValue};
    use jni::{JavaVM, jni_sig, jni_str};

    const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let context = unsafe { JObject::from_raw(env, ctx.context().cast()) };
        let text = env.new_string(url)?;
        let uri = env
            .call_static_method(
                jni_str!("android/net/Uri"),
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(text.as_ref())],
            )?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[JValue::Object(action.as_ref()), JValue::Object(&uri)],
        )?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
        )?;
        env.call_method(
            &context,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })
    .map_err(|e| Error::Message(format!("browser: {e}")))
}

fn cancelled(attempt: u64) -> bool {
    ATTEMPT.load(Ordering::SeqCst) != attempt
}

fn sign_in_nextcloud(server: &str, attempt: u64) -> Result<Option<Connected>, Error> {
    let client = make_client()?;
    let login = nextcloud::start(&client, server)?;
    open_browser(&login.login)?;
    let started = Instant::now();
    while started.elapsed() < GIVE_UP_AFTER {
        std::thread::sleep(POLL_EVERY);
        if cancelled(attempt) {
            return Ok(None);
        }
        // The network can drop while the app is in the background: keep trying.
        let Ok(Some(creds)) = nextcloud::poll(&client, &login.poll) else {
            continue;
        };
        if !same_origin(&creds.server, &login.poll.endpoint) {
            return Err("invalid server answer".into());
        }
        let url = nextcloud::files_url(&creds.server, &creds.login_name)
            .ok_or("invalid server answer")?;
        return Ok(Some(Connected::Nextcloud {
            url,
            user: creds.login_name,
            pass: creds.app_password,
        }));
    }
    Err("timeout".into())
}

fn sign_in_dropbox(attempt: u64) -> Result<Option<Connected>, Error> {
    let client = make_client()?;
    let api = dropbox::Api::default();
    let login = oauth::start(&api.provider)?;
    open_browser(&login.url)?;
    let Some(code) = login.wait(GIVE_UP_AFTER, || cancelled(attempt))? else {
        return Ok(None);
    };
    let token = login.finish(&api.provider, &client, &code)?;
    Ok(Some(Connected::Dropbox(token)))
}

fn sign_in_onedrive(attempt: u64) -> Result<Option<Connected>, Error> {
    let client = make_client()?;
    let api = onedrive::Api::default();
    let login = oauth::start(&api.provider)?;
    open_browser(&login.url)?;
    let Some(code) = login.wait(GIVE_UP_AFTER, || cancelled(attempt))? else {
        return Ok(None);
    };
    let token = login.finish(&api.provider, &client, &code)?;
    Ok(Some(Connected::OneDrive(token)))
}

fn sign_in_google(attempt: u64) -> Result<Option<Connected>, Error> {
    let client = make_client()?;
    let api = google::Api::default();
    let login = oauth::start(&api.provider)?;
    open_browser(&login.url)?;
    let Some(code) = login.wait(GIVE_UP_AFTER, || cancelled(attempt))? else {
        return Ok(None);
    };
    let token = login.finish(&api.provider, &client, &code)?;
    Ok(Some(Connected::Google(token)))
}

fn apply(w: &AppWindow, state: &Arc<Mutex<AppState>>, connected: Connected) {
    let mut st = lock(state);
    // The data found on the service replaces what is on screen.
    let json = st.storage.data.to_json();
    backup_local(&st.storage.cfg, &st.storage.cfg.active, &json);
    st.storage.save_folder(&w.get_cloud_folder());
    match connected {
        Connected::Nextcloud { url, user, pass } => {
            // A folder already chosen inside the same account is kept.
            let url = if st.storage.cfg.dav_url.starts_with(&url) {
                st.storage.cfg.dav_url.clone()
            } else {
                url
            };
            st.storage.save_dropbox_token("");
            st.storage.save_onedrive_token("");
            st.storage.save_google_token("");
            st.storage.save_dav_config(&url, &user, &pass);
        }
        Connected::Dropbox(token) => {
            st.storage.save_onedrive_token("");
            st.storage.save_google_token("");
            st.storage.save_dropbox_token(&token);
        }
        Connected::OneDrive(token) => {
            st.storage.save_dropbox_token("");
            st.storage.save_google_token("");
            st.storage.save_onedrive_token(&token);
        }
        Connected::Google(token) => {
            st.storage.save_dropbox_token("");
            st.storage.save_onedrive_token("");
            st.storage.save_google_token(&token);
        }
    }
    reload(w, state, st);
}

/// Fetch the data of the chosen service and folder, or create it there.
fn reload(w: &AppWindow, state: &Arc<Mutex<AppState>>, mut st: MutexGuard<'_, AppState>) {
    st.storage.load();
    push_settings(w, &st);
    let lang = st.storage.cfg.lang.clone();
    drop(st);
    sync::refresh(
        w,
        state,
        Some(Box::new(move |w, ok| {
            // A failure has already been explained by the synchronisation
            if ok {
                show_toast(w, &tr(&lang, "t_connected"));
            }
        })),
    );
}

fn set_phrase(w: &AppWindow, state: &Arc<Mutex<AppState>>, phrase: Option<&str>) {
    let mut st = lock(state);
    if crate::security::crypt::locked(&st.storage.cfg.active) {
        return;
    }
    st.storage.set_sync_phrase(phrase);
    push_settings(w, &st);
    show_toast(w, &tr(&st.storage.cfg.lang, "t_saved"));
    // Reads again what a missing passphrase had refused
    st.storage.load();
    drop(st);
    sync::refresh(w, state, None);
}

fn register_phrase(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let seal_ui = SyncSeal::get(window);
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        seal_ui.on_save(move |phrase, again| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let refused = if phrase.chars().count() < seal::MIN_LENGTH {
                Some("t_phrase_short")
            } else if phrase != again {
                Some("t_phrase_differs")
            } else {
                None
            };
            match refused {
                Some(key) => {
                    let lang = lock(&state_ref).storage.cfg.lang.clone();
                    show_toast(&w, &tr(&lang, key));
                }
                None => set_phrase(&w, &state_ref, Some(phrase.as_str())),
            }
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        seal_ui.on_remove(move || {
            if let Some(w) = ww.upgrade() {
                set_phrase(&w, &state_ref, None);
            }
        });
    }
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    register_phrase(window, state);
    Details::get(window)
        .on_cloud_path(|url, folder, in_use| cloud_path(&url, &folder, in_use).into());
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_cloud_save_folder(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            let json = st.storage.data.to_json();
            backup_local(&st.storage.cfg, &st.storage.cfg.active, &json);
            sync::flush();
            st.storage.save_folder(&w.get_cloud_folder());
            st.storage.drop_repeated_folder();
            reload(&w, &state, st);
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_cloud_connect(move || {
            let Some(w) = weak.upgrade() else { return };
            let attempt = ATTEMPT.fetch_add(1, Ordering::SeqCst) + 1;
            if w.get_cloud_waiting() {
                w.set_cloud_waiting(false);
                return;
            }
            w.set_settings_dav_status("".into());
            let provider = w.get_cloud_provider();
            let server = if provider == NEXTCLOUD {
                let Some(server) = nextcloud::normalize_server(&w.get_cloud_server()) else {
                    let lang = lock(&state).storage.cfg.lang.clone();
                    let key = if crate::cloud::webdav::plain_http(&w.get_cloud_server()) {
                        "t_dav_http"
                    } else {
                        "t_dav_missing"
                    };
                    show_toast(&w, &tr(&lang, key));
                    return;
                };
                server
            } else {
                String::new()
            };
            w.set_cloud_waiting(true);

            let state = state.clone();
            let weak = w.as_weak();
            std::thread::spawn(move || {
                let result = match provider {
                    DROPBOX => sign_in_dropbox(attempt),
                    ONEDRIVE => sign_in_onedrive(attempt),
                    GOOGLE => sign_in_google(attempt),
                    _ => sign_in_nextcloud(&server, attempt),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak.upgrade() else { return };
                    if cancelled(attempt) {
                        return;
                    }
                    w.set_cloud_waiting(false);
                    match result {
                        Ok(Some(connected)) => apply(&w, &state, connected),
                        Ok(None) => {}
                        Err(e) => {
                            log_dav(&lock(&state).storage.cfg, &format!("sign-in: {e}"));
                            let message = if matches!(e, Error::PortBusy { .. }) {
                                let lang = lock(&state).storage.cfg.lang.clone();
                                tr(&lang, "t_port_busy").replace("{port}", &oauth::PORT.to_string())
                            } else {
                                e.to_string()
                            };
                            w.set_settings_dav_status(message.as_str().into());
                            show_toast(&w, &message);
                        }
                    }
                });
            });
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_cloud_disconnect(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            st.storage.save_dropbox_token("");
            st.storage.save_onedrive_token("");
            st.storage.save_google_token("");
            st.storage.load();
            let lang = st.storage.cfg.lang.clone();
            w.set_sync_status(status_str(st.storage.status()).into());
            push_settings(&w, &st);
            drop(st);
            sync::refresh(&w, &state, None);
            show_toast(&w, &tr(&lang, "t_config_cleared"));
        });
    }
}

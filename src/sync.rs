// oxycash-rs - sync.rs
// Single background thread for WebDAV traffic, so the UI never waits on the server.
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use slint::ComponentHandle;

use crate::AppWindow;
use crate::compute::sync_expenses_from_months;
use crate::config::Config;
use crate::crypt;
use crate::i18n::tr;
use crate::profiles::ProfileSync;
use crate::push::{
    push_charts, push_debts, push_expenses, push_month, push_projection, push_rebates,
    push_savings, push_settings,
};
use crate::remote::{Expect, Written};
use crate::shared::{SyncError, Synced, sync_data};
use crate::state::{AppState, lock};
use crate::storage::{ProfileChange, Remote, sync_profiles};
use crate::ui_helpers::{show_toast, status_str};
use crate::webdav::{log_dav, make_client, now_ts};
use crate::years;

const POLL: Duration = Duration::from_secs(30);

type Done = Box<dyn FnOnce(&AppWindow, bool) + Send>;

enum Job {
    Save {
        cfg: Config,
        slug: String,
        json: String,
        ts: u64,
    },
    Load {
        cfg: Config,
        slug: String,
        documents: Vec<(String, String)>,
        done: Box<dyn FnOnce(Option<ProfileSync>, Remote) + Send>,
    },
    Decrypt {
        cfg: Config,
        key: crypt::Key,
    },
    Flush(Sender<()>),
}

fn queue() -> &'static Sender<Job> {
    static QUEUE: OnceLock<Sender<Job>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || worker(rx));
        tx
    })
}

fn enqueue(pending: &mut VecDeque<Job>, job: Job) {
    if let Job::Save { slug: new, .. } = &job {
        pending.retain(|j| !matches!(j, Job::Save { slug, .. } if slug == new));
    }
    pending.push_back(job);
}

fn worker(rx: Receiver<Job>) {
    let mut client = None;
    let mut pending = VecDeque::new();
    loop {
        if pending.is_empty() {
            match rx.recv() {
                Ok(job) => enqueue(&mut pending, job),
                Err(_) => return,
            }
        }
        while let Ok(job) = rx.try_recv() {
            enqueue(&mut pending, job);
        }
        let Some(job) = pending.pop_front() else {
            continue;
        };

        if let Job::Flush(ack) = job {
            let _ = ack.send(());
            continue;
        }
        if let Job::Decrypt { cfg, key } = job {
            decrypt_remotes(&cfg, &key, client.as_ref());
            continue;
        }
        if client.is_none() {
            client = make_client()
                .map_err(|e| {
                    if let Job::Save { cfg, .. } | Job::Load { cfg, .. } = &job {
                        log_dav(cfg, &e);
                    }
                })
                .ok();
        }
        match job {
            Job::Save {
                cfg,
                slug,
                json,
                ts,
            } => {
                if !cfg.targets(&slug).is_empty() {
                    let synced = client
                        .as_ref()
                        .ok_or(SyncError::Unreachable)
                        .and_then(|c| sync_data(c, &cfg, &slug, &json, false, ts));
                    if let Some(listener) = LISTENER.get() {
                        listener(synced);
                    }
                }
            }
            Job::Load {
                cfg,
                slug,
                documents,
                done,
            } => {
                let Some(c) = &client else {
                    done(None, Remote::Failed(SyncError::Unreachable));
                    continue;
                };
                let profiles = sync_profiles(c, &cfg);
                let mut merged = cfg.clone();
                if let Some(p) = &profiles {
                    p.apply(&mut merged);
                }
                let remote = if merged.profiles.iter().any(|p| p.slug == slug) {
                    if cfg.targets(&slug).is_empty() {
                        Remote::Skipped
                    } else {
                        documents
                            .iter()
                            .map(|(doc, json)| sync_data(c, &cfg, doc, json, true, now_ts()))
                            .collect::<Result<_, _>>()
                            .map_or_else(Remote::Failed, Remote::Synced)
                    }
                } else {
                    Remote::Skipped
                };
                done(profiles, remote);
            }
            Job::Flush(_) => {}
            Job::Decrypt { .. } => {}
        }
    }
}

type Listener = Box<dyn Fn(Result<Synced, SyncError>) + Send + Sync>;
static LISTENER: OnceLock<Listener> = OnceLock::new();

/// Show what a background exchange brought back.
pub fn watch(w: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let weak = w.as_weak();
    let state = state.clone();
    let _ = LISTENER.set(Box::new(move |synced| {
        let weak = weak.clone();
        let state = state.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            if st.storage.syncing {
                return;
            }
            st.storage.dav_ok = synced.is_ok();
            report(&w, &mut st, synced.as_ref().err().copied(), false);
            if synced.is_ok_and(|s| st.storage.apply_synced(&s)) {
                push_data(&w, &mut st);
            }
            push_status(&w, &st);
        });
    }));
}

/// Look for the changes of other people while the app is open. Keep the timer alive.
pub fn poll(state: &Arc<Mutex<AppState>>) -> slint::Timer {
    let timer = slint::Timer::default();
    let state = state.clone();
    timer.start(slint::TimerMode::Repeated, POLL, move || {
        let st = lock(&state);
        let slug = st.storage.cfg.active.clone();
        if !crypt::locked() && !st.storage.syncing && !st.storage.cfg.targets(&slug).is_empty() {
            for (doc, json) in st.storage.documents() {
                queue_save(st.storage.cfg.clone(), doc, json, now_ts());
            }
        }
    });
    timer
}

pub fn queue_save(cfg: Config, slug: String, json: String, ts: u64) {
    let _ = queue().send(Job::Save {
        cfg,
        slug,
        json,
        ts,
    });
}

/// The master password is gone: turn the encrypted remote copies back into plain text.
pub fn queue_decrypt(cfg: Config, key: crypt::Key) {
    let _ = queue().send(Job::Decrypt { cfg, key });
}

/// Read every remote copy, and write it back unencrypted with the key still in hand.
fn decrypt_remotes(cfg: &Config, key: &crypt::Key, client: Option<&reqwest::blocking::Client>) {
    let Some(client) = client else {
        return;
    };
    for profile in &cfg.profiles {
        for doc in years::docs(cfg, &profile.slug) {
            for target in cfg.targets(&doc) {
                let found = match target.read(client) {
                    Ok(found) => found,
                    Err(e) => {
                        log_dav(cfg, &format!("decrypt: {e}"));
                        continue;
                    }
                };
                let Some((text, _)) = found else {
                    continue;
                };
                if !crypt::sealed(&text) {
                    continue;
                }
                let Ok(plain) = crypt::open_with(key, &text) else {
                    log_dav(cfg, &format!("decrypt: '{}' cannot be opened", doc));
                    continue;
                };
                if target.write(client, &plain, &Expect::Any, cfg) != Written::Done {
                    log_dav(cfg, &format!("decrypt: writing '{}' failed", doc));
                }
            }
        }
    }
}

/// Wait until every queued job is done.
pub fn flush() {
    let (tx, rx) = channel();
    if queue().send(Job::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(Duration::from_secs(30));
    }
}

fn push_data(w: &AppWindow, st: &mut AppState) {
    sync_expenses_from_months(st);
    push_month(w, st);
    push_charts(w, st);
    push_debts(w, st);
    push_savings(w, st);
    push_expenses(w, st);
    push_projection(w, st);
    push_rebates(w, st);
}

fn push_status(w: &AppWindow, st: &AppState) {
    w.set_syncing(st.storage.syncing);
    w.set_sync_status(
        if st.storage.syncing {
            "syncing"
        } else {
            status_str(st.storage.status())
        }
        .into(),
    );
}

/// Explain a failure once, until it changes or goes away.
fn report(w: &AppWindow, st: &mut AppState, error: Option<SyncError>, again: bool) {
    if !again && st.storage.sync_error == error {
        return;
    }
    st.storage.sync_error = error;
    let message = error.map_or_else(String::new, |e| tr(&st.storage.cfg.lang, e.key()));
    if !message.is_empty() {
        show_toast(w, &message);
    }
    w.set_settings_dav_status(message.into());
}

/// Show the local copy right away, then replace it with the server version when it arrives.
/// The content stays read-only in between.
pub fn refresh(w: &AppWindow, state: &Arc<Mutex<AppState>>, done: Option<Done>) {
    let mut st = lock(state);
    push_data(w, &mut st);
    push_settings(w, &st);
    w.set_profile_name(st.storage.active_profile().name.clone().into());
    push_status(w, &st);

    if !st.storage.syncing {
        return;
    }

    let seq = st.storage.load_seq;
    let weak = w.as_weak();
    let state = state.clone();
    let job = Job::Load {
        cfg: st.storage.cfg.clone(),
        slug: st.storage.cfg.active.clone(),
        documents: st.storage.local_documents(),
        done: Box::new(move |profiles, remote| {
            let _ = slint::invoke_from_event_loop(move || {
                let Some(w) = weak.upgrade() else { return };
                let mut st = lock(&state);
                match profiles.map_or(ProfileChange::None, |p| st.storage.apply_profiles(&p)) {
                    ProfileChange::Active => {
                        st.storage.load();
                        drop(st);
                        refresh(&w, &state, done);
                        return;
                    }
                    ProfileChange::List => {
                        push_settings(&w, &st);
                        w.set_profile_name(st.storage.active_profile().name.clone().into());
                    }
                    ProfileChange::None => {}
                }
                if st.storage.load_seq != seq {
                    return;
                }
                let error = match &remote {
                    Remote::Failed(e) => Some(*e),
                    _ => None,
                };
                let ok = st.storage.apply_remote(remote);
                // `done` is set when the user asked, who then gets the answer again
                report(&w, &mut st, error, done.is_some());
                push_data(&w, &mut st);
                push_status(&w, &st);
                if let Some(done) = done {
                    done(&w, ok);
                }
            });
        }),
    };
    let _ = queue().send(job);
}

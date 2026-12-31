// oxycash-rs - sync.rs
// Single background thread for WebDAV traffic, so the UI never waits on the server.
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use crate::AppWindow;
use crate::cloud::webdav::{log_dav, make_client, now_ts};
use crate::compute::sync_expenses_from_months;
use crate::i18n::tr;
use crate::profiles::ProfileSync;
use crate::push::{
    push_charts, push_debts, push_expenses, push_last_success, push_month, push_projection,
    push_rebates, push_savings, push_settings,
};
use crate::settings::Config;
use crate::shared::{SyncError, Synced, sync_data};
use crate::state::{AppState, lock};
use crate::storage::{ProfileChange, Remote, sync_profiles};
use crate::ui_helpers::{show_toast, status_str};

/// Entries typed one after the other are sent together.
const QUIET: Duration = Duration::from_secs(3);
/// Longest time a change waits while others keep coming.
const PATIENCE: Duration = Duration::from_secs(15);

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

/// Wait for a pause in the changes. Anything but a save ends the wait at once.
fn settle(rx: &Receiver<Job>, pending: &mut VecDeque<Job>) {
    let start = Instant::now();
    while pending.iter().all(|job| matches!(job, Job::Save { .. })) {
        let left = PATIENCE.saturating_sub(start.elapsed());
        match rx.recv_timeout(QUIET.min(left)) {
            Ok(job) => enqueue(pending, job),
            Err(_) => return,
        }
        if left.is_zero() {
            return;
        }
    }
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
        settle(&rx, &mut pending);
        let Some(job) = pending.pop_front() else {
            continue;
        };

        if let Job::Flush(ack) = job {
            let _ = ack.send(());
            continue;
        }
        if client.is_none() {
            client = make_client()
                .map_err(|e| {
                    if let Job::Save { cfg, .. } | Job::Load { cfg, .. } = &job {
                        log_dav(cfg, &e.to_string());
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
            crate::cloud::conflicts::push(&w, &st);
            push_status(&w, &st);
        });
    }));
}

pub fn queue_save(cfg: Config, slug: String, json: String, ts: u64) {
    let _ = queue().send(Job::Save {
        cfg,
        slug,
        json,
        ts,
    });
}

/// Wait until every queued job is done.
pub fn flush() {
    let (tx, rx) = channel();
    if queue().send(Job::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(Duration::from_secs(10));
    }
}

pub(crate) fn push_data(w: &AppWindow, st: &mut AppState) {
    sync_expenses_from_months(st);
    push_month(w, st);
    push_charts(w, st);
    push_debts(w, st);
    push_savings(w, st);
    push_expenses(w, st);
    push_projection(w, st);
    push_rebates(w, st);
    crate::push::push_rates(w, st);
    crate::cloud::conflicts::push(w, st);
}

fn push_status(w: &AppWindow, st: &AppState) {
    push_last_success(w, st);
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
    crate::callbacks::details::show_lock(w, &st);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn save(json: &str) -> Job {
        Job::Save {
            cfg: Config::default(),
            slug: "a".into(),
            json: json.into(),
            ts: 0,
        }
    }

    #[test]
    fn a_flush_ends_the_wait_and_only_the_last_save_is_kept() -> Result<(), &'static str> {
        let (tx, rx) = channel();
        let (ack, _done) = channel();
        let mut pending = VecDeque::from([save("1")]);
        tx.send(save("2")).map_err(|_| "send")?;
        tx.send(Job::Flush(ack)).map_err(|_| "send")?;
        let start = Instant::now();
        settle(&rx, &mut pending);
        assert!(start.elapsed() < QUIET);
        assert_eq!(pending.len(), 2);
        assert!(matches!(&pending[0], Job::Save { json, .. } if json == "2"));
        Ok(())
    }
}

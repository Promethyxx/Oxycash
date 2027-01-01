// oxycash-rs - sync.rs
// Single background thread for WebDAV traffic, so the UI never waits on the server.
// It knows nothing of the window: `callbacks::sync` shows what comes back.
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::cloud::webdav::{make_client, now_ts};
use crate::layout;
use crate::profiles::{ProfileSync, index_json, is_empty_data, merge, same_entries};
use crate::security::crypt;
use crate::settings::{Config, log_dav};
use crate::shared::{SyncError, Synced, sync_data};
use crate::years::damaged_file;

/// Entries typed one after the other are sent together.
const QUIET: Duration = Duration::from_secs(3);
/// Longest time a change waits while others keep coming.
const PATIENCE: Duration = Duration::from_secs(15);

/// What the servers answered for the shown profile.
pub enum Remote {
    Synced(Vec<Synced>),
    Failed(SyncError),
    Skipped,
}

/// Merge the local profile list with the one on each server and publish the result.
pub fn sync_profiles(client: &reqwest::blocking::Client, cfg: &Config) -> Option<ProfileSync> {
    let servers: Vec<_> = cfg
        .targets(&cfg.active)
        .into_iter()
        .filter(|target| target.adopt(client, cfg).is_ok())
        .filter_map(|target| {
            target
                .read_index(client, cfg)
                .ok()
                .map(|index| (target, index))
        })
        .collect();
    if servers.is_empty() {
        return None;
    }

    let remote = servers
        .iter()
        .filter_map(|(_, index)| index.as_deref())
        .fold(Vec::new(), |acc, index| merge(&acc, index));

    // A default profile that cannot be read is not an unused one
    let unused = !crypt::keyless("default")
        && damaged_file(cfg, "default").is_none()
        && is_empty_data(&layout::read(cfg, "default").unwrap_or_default());
    let sync = ProfileSync::new(&cfg.entries(), &remote, unused);

    for (target, index) in &servers {
        if !index
            .as_deref()
            .is_some_and(|i| same_entries(i, &sync.entries))
        {
            target.write_index(client, &index_json(&sync.entries), cfg);
        }
    }
    Some(sync)
}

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
    if let Job::Save {
        cfg: newer,
        slug: new,
        ..
    } = &job
    {
        pending.retain(|j| {
            !matches!(j, Job::Save { cfg, slug, .. } if slug == new && cfg.data_dir == newer.data_dir)
        });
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

/// Be told what each background save brought back. Only the first listener is kept.
pub fn listen(listener: impl Fn(Result<Synced, SyncError>) + Send + Sync + 'static) {
    let _ = LISTENER.set(Box::new(listener));
}

pub fn queue_save(cfg: Config, slug: String, json: String, ts: u64) {
    let _ = queue().send(Job::Save {
        cfg,
        slug,
        json,
        ts,
    });
}

/// Read the profile list and the documents of the shown profile, then hand them to `done`.
pub fn queue_load(
    cfg: Config,
    slug: String,
    documents: Vec<(String, String)>,
    done: impl FnOnce(Option<ProfileSync>, Remote) + Send + 'static,
) {
    let _ = queue().send(Job::Load {
        cfg,
        slug,
        documents,
        done: Box::new(done),
    });
}

/// Wait until every queued job is done. False when one is still running: what it reads
/// or writes must not be moved or converted yet.
pub fn flush() -> bool {
    flush_within(Duration::from_secs(10))
}

fn flush_within(limit: Duration) -> bool {
    let (tx, rx) = channel();
    queue().send(Job::Flush(tx)).is_ok() && rx.recv_timeout(limit).is_ok()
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
    fn a_save_of_another_data_folder_is_not_replaced() {
        let mut pending = VecDeque::from([save("1")]);
        let mut other = save("2");
        if let Job::Save { cfg, .. } = &mut other {
            cfg.data_dir = "elsewhere".into();
        }
        enqueue(&mut pending, other);
        assert_eq!(pending.len(), 2);
    }

    #[test]
    fn a_flush_tells_when_a_job_is_still_running() -> Result<(), &'static str> {
        let (release, held) = channel::<()>();
        queue_load(Config::default(), "a".into(), Vec::new(), move |_, _| {
            let _ = held.recv_timeout(Duration::from_secs(30));
        });
        assert!(!flush_within(Duration::from_millis(200)));
        release.send(()).map_err(|_| "send")?;
        assert!(flush_within(Duration::from_secs(20)));
        Ok(())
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

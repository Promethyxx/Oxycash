use super::*;
use crate::settings::local_backups;

const UNDO_STEPS: usize = 20;

pub struct Restorable {
    doc: String,
    json: String,
    /// When the backup was made
    pub when: String,
}

impl Storage {
    /// A synchronised document that lost a file is taken again from the server: merging
    /// what is left would pass the missing part off as removed.
    pub(super) fn forget_gutted(&self, slug: &str) {
        if self.cfg.targets(slug).is_empty() {
            return;
        }
        for doc in [slug.to_string(), years::doc(slug, self.cfg.year)] {
            if layout::missing(&self.cfg, &doc).is_some() {
                shared::forget_base(&self.cfg, &doc);
            }
        }
    }

    /// The exit backup alone would leave nothing recent after a crash.
    pub(super) fn daily_backup(&self, slug: &str) {
        let today = jiff::ZonedDateTime::now().strftime("%Y-%m-%d").to_string();
        let mut docs = vec![slug.to_string(), years::doc(slug, self.cfg.year)];
        docs.dedup();
        for doc in docs {
            let done = local_backups(&self.cfg, &doc)
                .first()
                .is_some_and(|(_, when)| when.starts_with(&today));
            if !done && let Some(json) = layout::read(&self.cfg, &doc) {
                backup_local(&self.cfg, &doc, &json);
            }
        }
    }

    /// The latest readable backup of the damaged document.
    pub fn restorable(&self) -> Option<Restorable> {
        let damaged = self.damaged.as_ref()?;
        // Going back to a backup would undo what a newer version wrote
        if layout::made_by_newer(damaged) {
            return None;
        }
        let doc = years::docs(&self.cfg, &self.cfg.active)
            .into_iter()
            .find(|doc| layout::damaged(&self.cfg, doc).as_ref() == Some(damaged))?;
        local_backups(&self.cfg, &doc)
            .into_iter()
            .find_map(|(path, when)| {
                let json = crypt::read(&path).ok()?;
                AppData::from_json(&json).ok()?;
                Some(Restorable {
                    doc: doc.clone(),
                    json,
                    when,
                })
            })
    }

    pub fn restore_backup(&mut self) -> bool {
        let Some(found) = self.restorable() else {
            return false;
        };
        if let Err(e) = layout::restore(&self.cfg, &found.doc, &found.json) {
            log_dav(&self.cfg, &format!("restore '{}' failed: {e}", found.doc));
            return false;
        }
        // The server copy wins over an older backup rather than losing what it gained
        shared::forget_base(&self.cfg, &found.doc);
        self.load();
        true
    }

    pub(super) fn remember(&mut self, before: &AppData) {
        let (Ok(old), Ok(new)) = (
            serde_json::to_value(before),
            serde_json::to_value(&self.data),
        ) else {
            return;
        };
        if old == new {
            return;
        }
        if self.history.len() == UNDO_STEPS {
            self.history.remove(0);
        }
        self.history.push((old.to_string(), new.to_string()));
    }

    /// Take back the last change, keeping what was brought in since.
    pub fn undo(&mut self) -> bool {
        if crypt::locked(&self.cfg.active) || self.damaged.is_some() {
            return false;
        }
        let Some((before, after)) = self.history.pop() else {
            return false;
        };
        let Some(data) = shared::combine(&after, &self.data.to_json(), &before)
            .and_then(|json| AppData::from_json(&json).ok())
        else {
            return false;
        };
        let steps = self.history.len();
        self.data = data;
        self.refresh_paid_elsewhere();
        self.save();
        // Saving recorded the undo itself
        self.history.truncate(steps);
        true
    }
}

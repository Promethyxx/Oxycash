use super::*;

impl Storage {
    pub fn apply_remote(&mut self, remote: Remote) -> bool {
        self.syncing = false;
        self.dav_ok = !matches!(remote, Remote::Failed(_));
        if let Remote::Synced(documents) = remote {
            for synced in &documents {
                self.apply_synced(synced);
            }
        }
        self.dav_ok
    }

    /// Bring into the local copy what the others changed. True when the shown data changed.
    pub fn apply_synced(&mut self, synced: &Synced) -> bool {
        let doc = synced.slug.as_str();
        let (slug, year) = years::split_doc(doc);
        // The profile or the server may have changed while the exchange was running
        if self.cfg.profiles.iter().all(|p| p.slug != slug)
            || shared::target_key(&self.cfg, doc) != Some(synced.target)
        {
            return false;
        }
        let active = self.cfg.active == slug;
        let is_profile_file = year == BASE_YEAR;
        let current = self.current_doc(doc, || synced.sent.clone());

        let mut changed = false;
        if !shared::same(&synced.merged, &synced.sent) {
            let Some(mut app) = shared::combine(&synced.sent, &current, &synced.merged)
                .and_then(|json| AppData::from_json(&json).ok())
            else {
                log_dav(&self.cfg, "sync: could not merge the server copy");
                return false;
            };
            if is_profile_file {
                apply_recurring(&mut app);
            } else {
                // The discounts apply to the months of their own year
                let first = if active {
                    self.data.clone()
                } else {
                    self.read_doc(slug).unwrap_or_default()
                };
                let mut whole = first.with_year(&app);
                apply_recurring(&mut whole);
                app = whole.year_part();
            }
            if !shared::same(&app.to_json(), &current) {
                let Some(shown) = self.put_doc(doc, app) else {
                    return false;
                };
                changed = shown;
            }
        }
        if let Some(base) = &synced.base {
            shared::write_base(&self.cfg, doc, base);
        }
        self.conflicts
            .insert(doc.to_string(), synced.conflicts.clone());
        changed
    }

    /// The conflicts of what is shown.
    pub fn pending_conflicts(&self) -> Vec<(String, Conflict)> {
        let slug = &self.cfg.active;
        [slug.clone(), years::doc(slug, self.cfg.year)]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .flat_map(|doc| {
                let list = self.conflicts.get(&doc).cloned().unwrap_or_default();
                list.into_iter().map(move |c| (doc.clone(), c))
            })
            .collect()
    }

    /// Keep what this device holds, or take what the server holds.
    pub fn settle(&mut self, picked: &[(String, Conflict)], from_server: bool) {
        let mut docs: std::collections::BTreeMap<&str, Vec<Conflict>> = Default::default();
        for (doc, conflict) in picked {
            docs.entry(doc).or_default().push(conflict.clone());
        }
        for (doc, conflicts) in docs {
            shared::settle_base(&self.cfg, doc, &conflicts);
            if from_server {
                self.take_server(doc, &conflicts);
            }
            if let Some(list) = self.conflicts.get_mut(doc) {
                list.retain(|c| !conflicts.contains(c));
            }
        }
        self.save();
    }

    pub(super) fn take_server(&mut self, doc: &str, conflicts: &[Conflict]) {
        let current = self.current_doc(doc, String::new);
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&current) else {
            return;
        };
        for conflict in conflicts {
            crate::cloud::merge::patch(&mut value, &conflict.path, conflict.remote.as_ref());
        }
        match AppData::from_json(&value.to_string()) {
            Ok(app) => {
                self.put_doc(doc, app);
            }
            Err(e) => log_dav(
                &self.cfg,
                &format!("sync: could not take the server value: {e}"),
            ),
        }
    }

    /// A document as it stands, part of it in memory when it is shown.
    pub(super) fn current_doc(&self, doc: &str, missing: impl Fn() -> String) -> String {
        let (slug, year) = years::split_doc(doc);
        let active = self.cfg.active == slug;
        let shown_year = active && self.cfg.year == year;
        let stored = || layout::read(&self.cfg, doc).unwrap_or_else(&missing);
        match (shown_year, year == BASE_YEAR) {
            (true, true) => self.data.to_json(),
            (true, false) => self.data.year_part().to_json(),
            // The shared entries are in memory, the months of the profile file are not
            (false, true) if active => match AppData::from_json(&stored()) {
                Ok(first) => self.data.with_year(&first).to_json(),
                Err(_) => stored(),
            },
            _ => stored(),
        }
    }

    /// Store a changed document. `None` when it could not be written, else whether it is shown.
    pub(super) fn put_doc(&mut self, doc: &str, app: AppData) -> Option<bool> {
        let (slug, year) = years::split_doc(doc);
        if let Err(e) = layout::write(&self.cfg, doc, &app.to_json()) {
            log_dav(&self.cfg, &format!("sync: write local failed: {e}"));
            write_failed();
            return None;
        }
        if self.cfg.active != slug {
            return Some(false);
        }
        match (self.cfg.year == year, year == BASE_YEAR) {
            (true, true) => self.data = app,
            (true, false) => self.data.set_year_part(app),
            (false, true) => self.data = app.with_year(&self.data),
            (false, false) => {}
        }
        self.refresh_paid_elsewhere();
        Some(true)
    }

    // ── Save ──────────────────────────────────────────────────────────────────
}

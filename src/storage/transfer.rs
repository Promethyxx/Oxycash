use super::*;

impl Storage {
    /// A year of a profile with its shared entries, `None` when it has no data here.
    pub fn export_json(&self, slug: &str, year: i16) -> Option<String> {
        if crypt::locked(slug) || damaged_file(&self.cfg, slug).is_some() {
            return None;
        }
        let active = self.cfg.active == slug;
        if active && self.cfg.year == year {
            return Some(self.data.to_json());
        }
        let first = self.read_doc(slug)?;
        let mut data = if active {
            self.data.with_year(&first)
        } else {
            first
        };
        if year != BASE_YEAR {
            let content = self.read_doc(&years::doc(slug, year))?;
            data.set_year_part(content);
        }
        apply_recurring(&mut data);
        Some(data.to_json())
    }

    /// Every year of a profile present on this device, in one file.
    pub fn export_profile(&self, slug: &str) -> Option<String> {
        if crypt::locked(slug) || damaged_file(&self.cfg, slug).is_some() {
            return None;
        }
        let name = self
            .cfg
            .profiles
            .iter()
            .find(|p| p.slug == slug)?
            .name
            .clone();
        let active = self.cfg.active == slug;
        let mut shared = if active {
            self.data.clone()
        } else {
            self.read_doc(slug)?
        };
        shared.set_year_part(AppData::default());

        let mut content = std::collections::BTreeMap::new();
        for doc in years::docs(&self.cfg, slug) {
            let (_, year) = years::split_doc(&doc);
            let data = if active && self.cfg.year == year {
                self.data.year_part()
            } else {
                // A year that cannot be read fails the export rather than being left out
                self.read_doc(&doc)?.year_part()
            };
            content.insert(year, data);
        }
        let bundle = ProfileBundle {
            name,
            shared,
            years: content,
        };
        serde_json::to_string_pretty(&bundle).ok()
    }

    /// Create a profile out of an exported one and return its slug.
    #[cfg(not(target_os = "android"))]
    pub fn import_profile(&mut self, mut bundle: ProfileBundle) -> String {
        let wanted = match bundle.name.trim() {
            "" => "Import",
            name => name,
        };
        let mut name = wanted.to_string();
        let mut n = 2;
        while self.cfg.profiles.iter().any(|p| p.name == name) {
            name = format!("{wanted} {n}");
            n += 1;
        }
        let slug = self.add_profile(&name);

        // Earlier exports keep the rebates and the projection with the shared lists
        let old = bundle.shared.clone();
        let mut first = bundle.shared;
        let mut base = bundle
            .years
            .remove(&BASE_YEAR)
            .unwrap_or_else(AppData::new_empty);
        base.inherit_yearly(&old);
        first.set_year_part(base);
        self.store(&slug, first);
        for year in years::all() {
            if let Some(mut data) = bundle.years.remove(&year) {
                data.inherit_yearly(&old);
                self.store(&years::doc(&slug, year), data);
            }
        }
        slug
    }

    /// Replace one year of a profile. Its shared lists only take what they were missing.
    #[cfg(not(target_os = "android"))]
    pub fn import_year(&mut self, slug: &str, year: i16, incoming: &AppData) -> bool {
        if incoming.months.is_empty()
            || crypt::locked(slug)
            || damaged_file(&self.cfg, slug).is_some()
            || self.cfg.profiles.iter().all(|p| p.slug != slug)
        {
            log_dav(&self.cfg, "import: nothing to import");
            return false;
        }
        let active = self.cfg.active == slug;
        let shown = active && self.cfg.year == year;
        let doc = years::doc(slug, year);
        // A file without rebates or projection takes those of the base year
        let mut incoming = incoming.clone();
        if year != BASE_YEAR
            && let Some(base) = self.read_doc(slug)
        {
            incoming.inherit_yearly(&base);
        }
        let incoming = &incoming;

        if active {
            self.data.fill_missing_shared(incoming);
            if shown {
                self.data.set_year_part(incoming.year_part());
            }
        }
        // The profile file holds the shared lists and the base year
        if !active || (!shown && year == BASE_YEAR) {
            let mut first = match self.read_doc(slug) {
                Some(data) => data,
                None if !layout::exists(&self.cfg, slug) => AppData::new_empty(),
                None => return false,
            };
            if !active {
                first.fill_missing_shared(incoming);
            }
            if year == BASE_YEAR {
                first.set_year_part(incoming.year_part());
            }
            self.store(slug, first);
        }
        if !shown && year != BASE_YEAR {
            self.store(&doc, incoming.year_part());
        }
        if active {
            self.refresh_paid_elsewhere();
            self.save();
        }
        true
    }

    /// Write a document that is not necessarily shown, and synchronise it.
    pub(super) fn store(&self, doc: &str, mut data: AppData) {
        if layout::damaged(&self.cfg, doc).is_some() {
            log_dav(
                &self.cfg,
                &format!("store: '{doc}' is unreadable, left as it is"),
            );
            return;
        }
        data.assign_ids();
        let json = data.to_json();
        if let Err(e) = std::fs::create_dir_all(base_dir(&self.cfg)) {
            log_dav(&self.cfg, &format!("import: create_dir failed: {e}"));
        }
        self.write_doc(doc, &json);
        let (slug, _) = years::split_doc(doc);
        if !self.cfg.targets(slug).is_empty() {
            sync::queue_save(self.cfg.clone(), doc.to_string(), json, now_ts());
        }
    }

    /// Empty every year and shared list of the active profile. A copy of the whole profile
    /// goes to the backups first, and nothing is erased without it.
    pub fn reset(&mut self) -> bool {
        if crypt::locked(&self.cfg.active) {
            return false;
        }
        let slug = self.cfg.active.clone();
        if !self.keep_copy("reset") {
            return false;
        }
        for doc in years::docs(&self.cfg, &slug) {
            let empty = AppData::new_empty();
            let data = if years::split_doc(&doc).1 == BASE_YEAR {
                empty
            } else {
                empty.year_part()
            };
            self.store(&doc, data);
        }
        self.data = AppData::new_empty();
        self.refresh_paid_elsewhere();
        true
    }

    /// A copy of the whole active profile in the backups, named after what is about to happen
    pub(super) fn keep_copy(&self, reason: &str) -> bool {
        let slug = &self.cfg.active;
        let dir = backup_dir(&self.cfg);
        let copy = dir.join(format!("oxycash_{slug}_{reason}_{}.json", now_ts()));
        let kept = self.export_profile(slug).is_some_and(|bundle| {
            std::fs::create_dir_all(&dir)
                .and_then(|()| crypt::write(slug, &copy, &bundle))
                .is_ok()
        });
        if !kept {
            log_dav(
                &self.cfg,
                &format!("{reason}: no copy of '{slug}', nothing erased"),
            );
        }
        kept
    }

    /// Put the data read from a workbook in place of the year shown and of the shared lists,
    /// once a copy of the profile is kept.
    #[cfg(not(target_os = "android"))]
    pub fn restore(&mut self, incoming: &AppData) -> bool {
        if crypt::locked(&self.cfg.active) || !self.keep_copy("restore") {
            return false;
        }
        self.data.set_year_part(incoming.year_part());
        self.data.debts.clone_from(&incoming.debts);
        self.data.savings.clone_from(&incoming.savings);
        self.data.categories.clone_from(&incoming.categories);
        self.data.vat_rates.clone_from(&incoming.vat_rates);
        self.refresh_paid_elsewhere();
        self.save();
        true
    }

    // ── Config setters ────────────────────────────────────────────────────────
}

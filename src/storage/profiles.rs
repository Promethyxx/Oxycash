use super::*;

/// The live profile that a removed one was renamed into, if any.
pub(super) fn rename_target(cfg: &Config, slug: &str) -> Option<String> {
    let mut current = slug;
    for _ in 0..=cfg.removed.len() {
        let next = cfg
            .removed
            .iter()
            .find(|e| e.slug == current)?
            .renamed_to
            .as_deref()?;
        if cfg.profiles.iter().any(|p| p.slug == next) {
            return Some(next.to_string());
        }
        current = next;
    }
    None
}

/// Move the files of a local document. False when the destination is taken or it cannot be done.
pub(super) fn move_doc(cfg: &Config, from: &str, to: &str) -> bool {
    if layout::exists(cfg, to) {
        return false;
    }
    let Some(json) = layout::read(cfg, from) else {
        return false;
    };
    if let Err(e) = layout::write(cfg, to, &json).and_then(|()| layout::remove(cfg, from)) {
        log_dav(cfg, &format!("profiles: move '{from}' failed: {e}"));
        return false;
    }
    true
}

/// Move a local document, and its reference copy, to the renamed profile.
pub(super) fn follow_rename(cfg: &Config, doc: &str, new_slug: &str) -> bool {
    let new_doc = years::doc(new_slug, years::split_doc(doc).1);
    if !move_doc(cfg, doc, &new_doc) {
        return false;
    }
    shared::move_base(cfg, doc, &new_doc);
    true
}

pub(super) fn forget_password(cfg: &Config, account: &str) {
    if let Err(e) = secrets::delete(account) {
        log_dav(cfg, &format!("vault: delete {account} failed: {e}"));
    }
}

/// The password of a renamed profile goes with it.
fn move_lock(cfg: &mut Config, from: &str, to: &str) {
    move_phrase(cfg, from, to);
    if cfg.locks.contains_key(to) {
        return;
    }
    if let Some(lock) = cfg.locks.remove(from) {
        cfg.locks.insert(to.to_string(), lock);
        crypt::rename(from, to);
    }
}

/// Its cloud passphrase too.
fn move_phrase(cfg: &mut Config, from: &str, to: &str) {
    if let Some(phrase) = cfg.sync_phrases.remove(from) {
        crate::security::seal::set(to, Some(&phrase));
        cfg.sync_phrases.insert(to.to_string(), phrase);
        forget_password(cfg, &secrets::sync_account(from));
    }
}

/// Rename the files of a profile that cannot be opened, without reading them.
fn rename_locked(cfg: &mut Config, from: &str, to: &str) {
    let (old, new) = (layout::profile_dir(cfg, from), layout::profile_dir(cfg, to));
    if new.exists() {
        return;
    }
    if old.exists()
        && let Err(e) = std::fs::rename(&old, &new)
    {
        log_dav(cfg, &format!("profiles: move '{from}' failed: {e}"));
        return;
    }
    let (old, new) = (shared::sync_root(cfg, from), shared::sync_root(cfg, to));
    if old.exists()
        && let Err(e) = std::fs::rename(&old, &new)
    {
        log_dav(
            cfg,
            &format!("profiles: move sync files of '{from}' failed: {e}"),
        );
    }
    move_lock(cfg, from, to);
}

/// A name made only of symbols still needs a slug: it names the data file.
fn slug_base(name: &str) -> String {
    let slug = slugify(name);
    if slug.is_empty() {
        "profile".to_string()
    } else {
        slug
    }
}

impl Storage {
    pub fn active_profile(&self) -> Profile {
        let slug = &self.cfg.active;
        self.cfg
            .profiles
            .iter()
            .find(|p| &p.slug == slug)
            .or_else(|| self.cfg.profiles.first())
            .cloned()
            .unwrap_or_else(Profile::default_profile)
    }

    pub fn add_profile(&mut self, name: &str) -> String {
        let base = slug_base(name);
        let existing: HashSet<_> = self.cfg.profiles.iter().map(|p| p.slug.clone()).collect();
        let mut slug = base.clone();
        let mut n = 2;
        // The password of a profile removed elsewhere still holds for its files
        while existing.contains(&slug) || self.cfg.locks.contains_key(&slug) {
            slug = format!("{}_{}", base, n);
            n += 1;
        }
        self.cfg.removed.retain(|e| e.slug != slug);
        self.cfg.profiles.push(Profile {
            name: name.to_string(),
            slug: slug.clone(),
            updated: now_ts(),
        });
        save_config(&self.cfg);
        slug
    }

    /// False when nothing was erased. A protected profile is refused: its copy could no longer
    /// be opened once its password is gone.
    pub fn delete_profile(&mut self, slug: &str) -> bool {
        if self.cfg.profiles.len() <= 1 || crypt::enabled(slug) {
            return false;
        }
        let stored = years::docs(&self.cfg, slug)
            .iter()
            .any(|doc| layout::exists(&self.cfg, doc));
        if stored && !self.keep_copy(slug, "deleted") {
            return false;
        }
        self.cfg.profiles.retain(|p| p.slug != slug);
        self.cfg.removed.retain(|e| e.slug != slug);
        self.cfg
            .removed
            .push(ProfileEntry::tombstone(slug, now_ts(), None));
        for doc in years::docs(&self.cfg, slug) {
            shared::forget_base(&self.cfg, &doc);
            if let Err(e) = layout::remove(&self.cfg, &doc) {
                log_dav(
                    &self.cfg,
                    &format!("delete_profile: remove '{doc}' failed: {e}"),
                );
            }
        }
        self.cfg.locks.remove(slug);
        crypt::forget(slug);
        self.cfg.sync_phrases.remove(slug);
        forget_password(&self.cfg, &secrets::sync_account(slug));
        if self.cfg.active == slug
            && let Some(first) = self.cfg.profiles.first()
        {
            self.cfg.active = first.slug.clone();
        }
        save_config(&self.cfg);
        true
    }

    /// Rename a profile: updates name + slug, migrates local file and DAV files.
    /// Returns the new slug.
    pub fn rename_profile(&mut self, old_slug: &str, new_name: &str) -> String {
        let new_name = new_name.trim();
        if new_name.is_empty() || crypt::locked(old_slug) {
            return old_slug.to_string();
        }

        let base = slug_base(new_name);
        let existing: HashSet<_> = self
            .cfg
            .profiles
            .iter()
            .filter(|p| p.slug != old_slug)
            .map(|p| p.slug.clone())
            .collect();
        let mut new_slug = base.clone();
        let mut n = 2;
        while existing.contains(&new_slug)
            || (new_slug != old_slug && self.cfg.locks.contains_key(&new_slug))
        {
            new_slug = format!("{}_{}", base, n);
            n += 1;
        }

        // Only display name changed
        if new_slug == old_slug {
            if let Some(p) = self.cfg.profiles.iter_mut().find(|p| p.slug == old_slug) {
                p.name = new_name.to_string();
                p.updated = now_ts();
            }
            save_config(&self.cfg);
            return new_slug;
        }

        // A save still running would write under the old name again
        if !sync::flush() {
            return old_slug.to_string();
        }

        // Local file rename
        move_lock(&mut self.cfg, old_slug, &new_slug);
        let local: Vec<i16> = years::docs(&self.cfg, old_slug)
            .iter()
            .map(|doc| years::split_doc(doc).1)
            .collect();
        for old_doc in years::docs(&self.cfg, old_slug) {
            shared::forget_base(&self.cfg, &old_doc);
            let (_, year) = years::split_doc(&old_doc);
            move_doc(&self.cfg, &old_doc, &years::doc(&new_slug, year));
        }

        // Remote rename (data file + marker file)
        match make_client() {
            Ok(client) => {
                for target in self.cfg.targets(old_slug) {
                    target.rename_folder(&client, &new_slug, &self.cfg);
                }
                for &year in &local {
                    let new_doc = years::doc(&new_slug, year);
                    for target in self.cfg.targets(&years::doc(old_slug, year)) {
                        target.rename(&client, &new_doc, &self.cfg);
                    }
                }
                // Years this device never opened may exist on the server: move them aside
                let cfg = self.cfg.clone();
                let (old_slug, new_slug) = (old_slug.to_string(), new_slug.clone());
                std::thread::spawn(move || {
                    for year in years::all().filter(|y| !local.contains(y)) {
                        let new_doc = years::doc(&new_slug, year);
                        for target in cfg.targets(&years::doc(&old_slug, year)) {
                            target.rename(&client, &new_doc, &cfg);
                        }
                    }
                });
            }
            Err(e) => log_dav(&self.cfg, &format!("rename_profile: {e}")),
        }

        // Update config
        if let Some(p) = self.cfg.profiles.iter_mut().find(|p| p.slug == old_slug) {
            p.name = new_name.to_string();
            p.slug = new_slug.clone();
            p.updated = now_ts();
        }
        self.cfg
            .removed
            .retain(|e| e.slug != old_slug && e.slug != new_slug);
        self.cfg.removed.push(ProfileEntry::tombstone(
            old_slug,
            now_ts(),
            Some(new_slug.clone()),
        ));
        if self.cfg.active == old_slug {
            self.cfg.active = new_slug.clone();
        }
        save_config(&self.cfg);
        log_dav(
            &self.cfg,
            &format!(
                "rename_profile: '{}' → '{}' ('{}')",
                old_slug, new_slug, new_name
            ),
        );
        new_slug
    }

    pub fn switch_profile(&mut self, slug: &str) {
        if self.cfg.active != slug {
            crypt::close(&self.cfg.active);
        }
        self.cfg.active = slug.to_string();
        save_config(&self.cfg);
        self.load();
    }

    /// Apply the merged profile list. Local data of vanished profiles is moved to the backup folder.
    pub fn apply_profiles(&mut self, sync: &ProfileSync) -> ProfileChange {
        let before = self.cfg.clone();
        sync.apply(&mut self.cfg);
        if self.cfg.entries() == before.entries() && self.cfg.active == before.active {
            return ProfileChange::None;
        }

        let kept: HashSet<_> = self.cfg.profiles.iter().map(|p| p.slug.clone()).collect();
        for gone in before.profiles.iter().filter(|p| !kept.contains(&p.slug)) {
            let renamed_to = rename_target(&self.cfg, &gone.slug);
            if crypt::keyless(&gone.slug) {
                // Nothing can be read: the folder follows a rename as it is, or stays
                if let Some(new_slug) = &renamed_to {
                    rename_locked(&mut self.cfg, &gone.slug, new_slug);
                }
                continue;
            }
            if let Some(new_slug) = &renamed_to {
                move_lock(&mut self.cfg, &gone.slug, new_slug);
            }
            for doc in years::docs(&self.cfg, &gone.slug) {
                let Some(json) = layout::read(&self.cfg, &doc) else {
                    continue;
                };
                if let Some(new_slug) = &renamed_to
                    && follow_rename(&self.cfg, &doc, new_slug)
                {
                    continue;
                }
                let dir = backup_dir(&self.cfg);
                let target = dir.join(format!("oxycash_{}_removed_{}.json", doc, now_ts()));
                let moved = std::fs::create_dir_all(&dir)
                    .and_then(|()| {
                        let owner = renamed_to.as_deref().unwrap_or(&gone.slug);
                        crypt::write(owner, &target, &json)
                    })
                    .and_then(|()| layout::remove(&self.cfg, &doc));
                if let Err(e) = moved {
                    log_dav(&self.cfg, &format!("profiles: move '{doc}' failed: {e}"));
                }
            }
        }
        save_config(&self.cfg);

        if self.cfg.active == before.active {
            ProfileChange::List
        } else {
            ProfileChange::Active
        }
    }

    // ── DAV config ────────────────────────────────────────────────────────────
}

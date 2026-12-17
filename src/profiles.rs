// oxycash-rs - profiles.rs
// Profile list shared between devices through `oxycash_profiles.json`.
use serde::{Deserialize, Serialize};

use crate::config::{Config, Profile, slugify};
use crate::model::{AppData, apply_recurring};

/// The longest slug worth keeping. They come from other devices and servers:
/// anything odd is rewritten or dropped rather than trusted.
const MAX_SLUG: usize = 64;

fn sane_slug(slug: &str) -> Option<String> {
    let slug = slugify(slug);
    (!slug.is_empty() && slug.len() <= MAX_SLUG).then_some(slug)
}

fn sane_entry(mut entry: ProfileEntry) -> Option<ProfileEntry> {
    entry.slug = sane_slug(&entry.slug)?;
    if entry.name.len() > 100 {
        entry.name = entry.name.chars().take(100).collect();
    }
    entry.renamed_to = entry.renamed_to.as_deref().and_then(sane_slug);
    Some(entry)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileEntry {
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub updated: u64,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_to: Option<String>,
}

impl ProfileEntry {
    pub fn tombstone(slug: &str, updated: u64, renamed_to: Option<String>) -> Self {
        Self {
            slug: slug.into(),
            name: String::new(),
            updated,
            deleted: true,
            renamed_to,
        }
    }

    fn live(profile: &Profile) -> Self {
        Self {
            slug: profile.slug.clone(),
            name: profile.name.clone(),
            updated: profile.updated,
            deleted: false,
            renamed_to: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Index {
    profiles: Vec<ProfileEntry>,
}

pub fn parse_index(text: &str) -> Option<Vec<ProfileEntry>> {
    serde_json::from_str::<Index>(text).ok().map(|i| i.profiles)
}

pub fn index_json(entries: &[ProfileEntry]) -> String {
    serde_json::to_string_pretty(&Index {
        profiles: entries.to_vec(),
    })
    .unwrap_or_default()
}

/// The newest entry wins for each slug; `incoming` wins a tie.
pub fn merge(base: &[ProfileEntry], incoming: &[ProfileEntry]) -> Vec<ProfileEntry> {
    let mut out = base.to_vec();
    for entry in incoming {
        match out.iter_mut().find(|e| e.slug == entry.slug) {
            Some(old) if entry.updated >= old.updated => *old = entry.clone(),
            Some(_) => {}
            None => out.push(entry.clone()),
        }
    }
    out
}

pub fn same_entries(a: &[ProfileEntry], b: &[ProfileEntry]) -> bool {
    a.len() == b.len() && a.iter().all(|e| b.contains(e))
}

pub fn is_empty_data(json: &str) -> bool {
    if json.trim().is_empty() {
        return true;
    }
    let Ok(mut data) = AppData::from_json(json) else {
        return false;
    };
    let mut empty = AppData::new_empty();
    apply_recurring(&mut data);
    apply_recurring(&mut empty);
    serde_json::to_value(data).ok() == serde_json::to_value(empty).ok()
}

fn is_untouched_default(entry: &ProfileEntry) -> bool {
    entry.slug == "default" && entry.name == "Default" && entry.updated == 0 && !entry.deleted
}

#[derive(Debug, Clone)]
pub struct ProfileSync {
    pub entries: Vec<ProfileEntry>,
    drop_default: bool,
}

impl ProfileSync {
    /// A new device's empty "Default" profile is not added to an existing list.
    pub fn new(local: &[ProfileEntry], remote: &[ProfileEntry], default_is_empty: bool) -> Self {
        let drop_default = default_is_empty
            && remote.iter().any(|e| !e.deleted)
            && remote.iter().all(|e| e.slug != "default");
        let mut local = local.to_vec();
        if drop_default {
            local.retain(|e| !is_untouched_default(e));
        }
        let remote: Vec<ProfileEntry> = remote
            .iter()
            .filter_map(|e| sane_entry(e.clone()))
            .collect();
        Self {
            entries: merge(&local, &remote),
            drop_default,
        }
    }

    pub fn apply(&self, cfg: &mut Config) {
        let mut current = cfg.entries();
        if self.drop_default {
            current.retain(|e| !is_untouched_default(e));
        }
        let merged = merge(&current, &self.entries);

        let live: Vec<Profile> = merged
            .iter()
            .filter(|e| !e.deleted)
            .filter_map(|e| {
                sane_slug(&e.slug).map(|slug| Profile {
                    name: e.name.clone(),
                    slug,
                    updated: e.updated,
                })
            })
            .collect();
        if live.is_empty() {
            return;
        }

        let mut active = cfg.active.clone();
        for _ in 0..merged.len() {
            if live.iter().any(|p| p.slug == active) {
                break;
            }
            match merged
                .iter()
                .find(|e| e.slug == active)
                .and_then(|e| e.renamed_to.clone())
            {
                Some(next) => active = next,
                None => break,
            }
        }
        if live.iter().all(|p| p.slug != active) {
            active = live[0].slug.clone();
        }

        cfg.active = active;
        cfg.profiles = live;
        cfg.removed = merged
            .into_iter()
            .filter(|e| e.deleted)
            .filter_map(sane_entry)
            .collect();
    }
}

impl Config {
    pub fn entries(&self) -> Vec<ProfileEntry> {
        self.profiles
            .iter()
            .map(ProfileEntry::live)
            .chain(self.removed.iter().cloned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(profiles: &[(&str, &str, u64)]) -> Config {
        Config {
            profiles: profiles
                .iter()
                .map(|&(slug, name, updated)| Profile {
                    slug: slug.into(),
                    name: name.into(),
                    updated,
                })
                .collect(),
            active: profiles[0].0.into(),
            ..Config::default()
        }
    }

    fn slugs(cfg: &Config) -> Vec<&str> {
        cfg.profiles.iter().map(|p| p.slug.as_str()).collect()
    }

    fn pull(
        device: &mut Config,
        remote: &[ProfileEntry],
        default_is_empty: bool,
    ) -> Vec<ProfileEntry> {
        let sync = ProfileSync::new(&device.entries(), remote, default_is_empty);
        sync.apply(device);
        sync.entries
    }

    #[test]
    fn profiles_from_both_devices_are_kept() {
        let mut a = cfg(&[("perso", "Perso", 0)]);
        let index = pull(&mut a, &[], false);
        let mut b = cfg(&[("work", "Work", 5)]);
        let index = pull(&mut b, &index, false);
        pull(&mut a, &index, false);
        assert_eq!(slugs(&a), ["perso", "work"]);
        assert_eq!(slugs(&b), ["work", "perso"]);
    }

    #[test]
    fn deletion_reaches_the_other_device() {
        let mut b = cfg(&[("old", "Old", 0), ("perso", "Perso", 0)]);
        pull(&mut b, &[ProfileEntry::tombstone("old", 10, None)], false);
        assert_eq!(slugs(&b), ["perso"]);
        assert_eq!(b.active, "perso");
    }

    #[test]
    fn active_profile_follows_a_rename() {
        let mut b = cfg(&[("perso", "Perso", 0), ("old", "Old", 0)]);
        b.active = "old".into();
        let mut remote = vec![ProfileEntry::tombstone("old", 10, Some("new".into()))];
        remote.push(ProfileEntry::live(&Profile {
            slug: "new".into(),
            name: "New".into(),
            updated: 10,
        }));
        pull(&mut b, &remote, false);
        assert_eq!(b.active, "new");
        assert_eq!(slugs(&b), ["perso", "new"]);
    }

    #[test]
    fn recreating_a_deleted_profile_wins() {
        let mut a = cfg(&[("perso", "Perso", 0), ("old", "Old", 20)]);
        pull(&mut a, &[ProfileEntry::tombstone("old", 10, None)], false);
        assert_eq!(slugs(&a), ["perso", "old"]);
    }

    #[test]
    fn empty_default_of_a_new_device_is_dropped() {
        let remote = vec![ProfileEntry::live(&Profile {
            slug: "perso".into(),
            name: "Perso".into(),
            updated: 0,
        })];
        let mut fresh = Config::default();
        let index = pull(&mut fresh, &remote, true);
        assert_eq!(slugs(&fresh), ["perso"]);
        assert_eq!(index.len(), 1);

        let mut used = Config::default();
        pull(&mut used, &remote, false);
        assert_eq!(slugs(&used), ["default", "perso"]);
    }

    #[test]
    fn the_last_profile_is_never_removed() {
        let mut a = cfg(&[("perso", "Perso", 0)]);
        pull(&mut a, &[ProfileEntry::tombstone("perso", 10, None)], false);
        assert_eq!(slugs(&a), ["perso"]);
    }

    #[test]
    fn empty_data_is_detected() {
        assert!(is_empty_data(""));
        assert!(is_empty_data(&AppData::new_empty().to_json()));
        assert!(!is_empty_data("not json"));
        let mut data = AppData::new_empty();
        data.debts.push(Default::default());
        assert!(!is_empty_data(&data.to_json()));
    }

    #[test]
    fn slugs_from_the_server_are_rewritten_or_dropped() {
        let remote = [
            ProfileEntry {
                slug: "../../escape".into(),
                name: "Escape".into(),
                updated: 1,
                deleted: false,
                renamed_to: Some("../also/escape".into()),
            },
            ProfileEntry {
                slug: "My Budget!".into(),
                name: "Budget".into(),
                updated: 2,
                deleted: false,
                renamed_to: None,
            },
            ProfileEntry {
                slug: "///".into(),
                name: "No slug".into(),
                updated: 3,
                deleted: false,
                renamed_to: None,
            },
        ];
        let mut device = cfg(&[("perso", "Perso", 0)]);
        let sync = ProfileSync::new(&device.entries(), &remote, false);
        sync.apply(&mut device);
        assert_eq!(slugs(&device), ["perso", "escape", "my_budget"]);
        assert!(device.profiles.iter().all(|p| !p.slug.contains('/')));
    }
}

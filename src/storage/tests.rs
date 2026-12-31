#[cfg(test)]
mod year_tests {
    use super::super::*;
    use crate::model::{Debt, Line, Payment};
    use crate::money::Money;

    #[test]
    fn a_closed_year_keeps_its_months() {
        let dir = std::env::temp_dir().join(format!("oxycash-closed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.load();
        storage.data.months.entry("JAN".into()).or_default().name = "January".into();
        storage.save();
        let year = storage.cfg.year;
        storage.data.books.close(year, "2026-12-31".into());
        storage.data.months.entry("JAN".into()).or_default().name = "Changed".into();
        storage.save();
        assert_eq!(storage.data.months["JAN"].name, "January");
        storage.data.books.reopen(year, "2027-01-02");
        storage.data.months.entry("JAN".into()).or_default().name = "Changed".into();
        storage.save();
        assert_eq!(storage.data.months["JAN"].name, "Changed");
    }

    #[test]
    fn each_year_keeps_its_months_and_shares_the_rest() {
        let has_category =
            |data: &AppData, name: &str| data.categories.iter().any(|c| c.name == name);
        let dir = std::env::temp_dir().join(format!("oxycash-years-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        let fixed = |data: &AppData| -> Vec<(String, Money)> {
            data.months
                .get("JAN")
                .map(|m| m.fixed.iter().map(|l| (l.name.clone(), l.paid())).collect())
                .unwrap_or_default()
        };

        storage.load();
        let month = storage.data.months.entry("JAN".into()).or_default();
        month.fixed.push(Line {
            bank: 100.0.into(),
            debt_id: None,
            payments: vec![Payment {
                date: "2026-01-02".into(),
                amount: 100.0.into(),
                quick: false,
                bank_id: String::new(),
            }],
            ..Line::new("rent")
        });
        month.variables.push(Line {
            bank: 40.0.into(),
            debt_id: Some("d1".into()),
            payments: vec![Payment {
                date: "2026-01-03".into(),
                amount: 40.0.into(),
                quick: false,
                bank_id: String::new(),
            }],
            ..Line::new("loan")
        });
        storage.data.debts.push(Debt {
            id: "d1".into(),
            ..Debt::default()
        });
        storage.save();

        storage.cfg.year = 2027;
        storage.load();
        assert_eq!(fixed(&storage.data), [("rent".to_string(), Money::ZERO)]);
        assert_eq!(storage.data.debts.len(), 1);
        assert_eq!(storage.data.paid_elsewhere.get("d1"), Some(&40.0.into()));

        storage.data.categories.push("home".into());
        let month = storage.data.months.entry("JAN".into()).or_default();
        month.fixed.push(Line::new("new in 2027"));
        storage.save();

        storage.cfg.year = BASE_YEAR;
        storage.load();
        assert_eq!(fixed(&storage.data), [("rent".to_string(), 100.0.into())]);
        assert!(has_category(&storage.data, "home"));

        let exported = storage
            .export_json("default", 2027)
            .and_then(|json| AppData::from_json(&json).ok())
            .unwrap_or_default();
        assert_eq!(fixed(&exported).len(), 2);
        assert!(has_category(&exported, "home"));
        assert!(storage.export_json("default", 2030).is_none());

        // A whole profile becomes a new one
        let bundle = storage
            .export_profile("default")
            .and_then(|json| serde_json::from_str::<ProfileBundle>(&json).ok());
        assert!(bundle.is_some());
        let slug = bundle
            .map(|b| storage.import_profile(b))
            .unwrap_or_default();
        assert_eq!(slug, "default_2");
        let copy = storage
            .export_json(&slug, 2027)
            .and_then(|json| AppData::from_json(&json).ok())
            .unwrap_or_default();
        assert_eq!(fixed(&copy).len(), 2);
        assert!(has_category(&copy, "home"));

        // A single year goes into another profile without replacing its lists
        let club = storage.add_profile("club");
        storage.store(
            &club,
            AppData {
                categories: vec!["club".into()],
                ..AppData::new_empty()
            },
        );
        assert!(storage.import_year(&club, 2015, &exported));
        let imported = storage
            .export_json(&club, 2015)
            .and_then(|json| AppData::from_json(&json).ok())
            .unwrap_or_default();
        assert_eq!(fixed(&imported).len(), 2);
        assert!(has_category(&imported, "club"));
        assert_eq!(imported.debts.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod reset_tests {
    use super::super::*;

    #[test]
    fn a_reset_empties_every_year_and_keeps_a_copy() {
        let dir = std::env::temp_dir().join(format!("oxycash-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.load();
        storage.data.categories.push("home".into());
        storage.save();
        let mut later = AppData::new_empty();
        later
            .months
            .entry("JAN".into())
            .or_default()
            .fixed
            .push(crate::model::Line::new("rent"));
        storage.store("default-2027", later);

        assert!(storage.reset());
        let categories = storage.read_doc("default").map(|d| d.categories);
        let fixed = storage
            .read_doc("default-2027")
            .and_then(|d| d.months.get("JAN").map(|m| m.fixed.len()));
        let copies = std::fs::read_dir(backup_dir(&storage.cfg)).map(|d| {
            d.flatten()
                .filter(|entry| entry.file_name().to_string_lossy().contains("_reset_"))
                .count()
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(categories, Some(Vec::new()));
        assert_eq!(fixed, Some(0));
        assert_eq!(copies.ok(), Some(1));
    }
}

#[cfg(test)]
mod corruption_tests {
    use super::super::*;

    #[test]
    fn a_corrupted_file_is_kept_aside() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("oxycash_default.json"), "{\"months\":")?;
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.load();

        let mut kept = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.to_string_lossy().contains(".json.corrupt-") {
                kept.push(std::fs::read_to_string(path)?);
            }
        }
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(kept, ["{\"months\":"]);
        Ok(())
    }
}

#[cfg(test)]
mod rename_tests {
    use super::super::*;

    #[test]
    fn local_edits_follow_a_remote_rename() {
        let dir = std::env::temp_dir().join(format!("oxycash-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let profile = |slug: &str, name: &str| Profile {
            slug: slug.into(),
            name: name.into(),
            updated: 0,
        };
        let storage_cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            profiles: vec![profile("old", "Old")],
            active: "old".into(),
            ..Config::default()
        };
        let mut storage = Storage {
            cfg: storage_cfg,
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.store(
            "old",
            AppData {
                categories: vec!["offline edit".into()],
                ..AppData::new_empty()
            },
        );

        let remote = [
            ProfileEntry::tombstone("old", 10, Some("new".into())),
            ProfileEntry {
                slug: "new".into(),
                name: "New".into(),
                updated: 10,
                deleted: false,
                renamed_to: None,
            },
        ];
        let sync = ProfileSync::new(&storage.cfg.entries(), &remote, false);
        assert_eq!(storage.apply_profiles(&sync), ProfileChange::Active);
        assert_eq!(storage.cfg.active, "new");

        let kept = storage
            .read_doc("new")
            .map(|data| data.categories)
            .unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept, ["offline edit"]);
    }

    #[test]
    fn a_name_made_of_symbols_still_gets_a_slug() {
        let dir = std::env::temp_dir().join(format!("oxycash-slug-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        assert_eq!(storage.add_profile("!!!"), "profile");
        assert_eq!(storage.add_profile("???"), "profile_2");
    }

    #[test]
    fn an_unreadable_file_is_never_written_over() -> std::io::Result<()> {
        for (file, broken) in [
            ("2026.json", "{\"mon"),
            (
                "shared.json",
                "{\"dettes\": [{\"creancier\": \"X\", \"solde\": \"50\"}]}",
            ),
            ("config.json", "[]"),
        ] {
            let dir =
                std::env::temp_dir().join(format!("oxycash-damaged-{file}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut storage = Storage {
                cfg: Config {
                    data_dir: dir.to_string_lossy().into_owned(),
                    year: BASE_YEAR,
                    ..Config::default()
                },
                data: AppData::default(),
                dav_ok: false,
                syncing: false,
                load_seq: 0,
                sync_error: None,
                conflicts: Default::default(),
                damaged: None,
                history: Vec::new(),
            };
            storage.load();
            storage.save();
            let path = crate::layout::profile_dir(&storage.cfg, "default").join(file);
            std::fs::write(&path, broken)?;

            storage.load();
            storage.save();
            assert_eq!(storage.damaged.as_deref(), Some(path.as_path()), "{file}");
            assert_eq!(std::fs::read_to_string(&path)?, broken);
            assert!(crate::layout::read(&storage.cfg, "default").is_none());
            assert!(crate::layout::write(&storage.cfg, "default", "{\"months\":{}}").is_err());
            assert!(storage.export_profile("default").is_none());
        }
        Ok(())
    }

    #[test]
    fn a_change_that_cannot_be_written_is_reported() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-readonly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                year: BASE_YEAR,
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.load();
        assert_eq!(storage.save(), SyncStatus::Local);
        let folder = crate::layout::profile_dir(&storage.cfg, "default");
        std::fs::remove_dir_all(&folder)?;
        std::fs::write(&folder, "")?;
        assert_eq!(storage.save(), SyncStatus::SaveFailed);
        Ok(())
    }

    #[test]
    fn a_file_of_a_newer_version_is_left_as_it_is() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-newer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                year: BASE_YEAR,
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.load();
        let file = crate::layout::profile_dir(&storage.cfg, "default").join("2026.json");
        assert!(std::fs::read_to_string(&file)?.contains("\"format\""));
        let newer = r#"{"format":2,"months":{}}"#;
        std::fs::write(&file, newer)?;
        storage.load();
        storage.save();
        assert_eq!(storage.damaged.as_deref(), Some(file.as_path()));
        assert!(crate::layout::made_by_newer(&file));
        assert_eq!(std::fs::read_to_string(&file)?, newer);
        std::fs::remove_dir_all(dir)
    }

    fn fresh(name: &str) -> Storage {
        let dir = std::env::temp_dir().join(format!("oxycash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage {
            cfg: Config {
                data_dir: dir.to_string_lossy().into_owned(),
                year: BASE_YEAR,
                ..Config::default()
            },
            data: AppData::default(),
            dav_ok: false,
            syncing: false,
            load_seq: 0,
            sync_error: None,
            conflicts: Default::default(),
            damaged: None,
            history: Vec::new(),
        };
        storage.load();
        storage
    }

    #[test]
    fn a_deleted_file_is_not_taken_for_a_removal() -> std::io::Result<()> {
        let mut storage = fresh("deleted");
        let folder = crate::layout::profile_dir(&storage.cfg, "default");
        let file = folder.join("2026.json");
        std::fs::remove_file(&file)?;
        storage.load();
        storage.save();
        assert_eq!(storage.damaged.as_deref(), Some(file.as_path()));
        assert!(!file.exists());

        storage.cfg.dav_url = "http://127.0.0.1:9".into();
        storage.cfg.dav_user = "u".into();
        storage.cfg.dav_pass = "p".into();
        crate::shared::write_base(&storage.cfg, "default", "{}");
        let base = crate::shared::sync_dir(&storage.cfg, "default").join(crate::shared::BASE_FILE);
        assert!(base.is_file());
        storage.load();
        assert!(!base.exists());
        assert_eq!(storage.damaged, None);
        std::fs::remove_dir_all(&storage.cfg.data_dir)
    }

    #[test]
    fn a_damaged_profile_comes_back_from_its_backup() -> std::io::Result<()> {
        let mut storage = fresh("restore");
        storage.data.categories.push("kept".into());
        storage.save();
        let backups = crate::settings::backup_dir(&storage.cfg);
        let _ = std::fs::remove_dir_all(&backups);
        storage.load();
        let file = crate::layout::profile_dir(&storage.cfg, "default").join("shared.json");
        std::fs::write(&file, "{\"na")?;
        storage.load();
        assert!(storage.restorable().is_some());
        assert!(storage.restore_backup());
        assert_eq!(storage.damaged, None);
        assert!(storage.data.categories.iter().any(|c| *c == "kept"));
        assert!(!storage.restore_backup());
        std::fs::remove_dir_all(&storage.cfg.data_dir)
    }

    #[test]
    fn undo_takes_back_one_change_at_a_time() -> std::io::Result<()> {
        let mut storage = fresh("undo");
        storage.save();
        let month = storage.data.months.entry("JAN".into()).or_default();
        month.fixed.push(crate::model::Line::new("rent"));
        storage.save();
        let month = storage.data.months.entry("JAN".into()).or_default();
        month.fixed.clear();
        storage.save();
        let rent = |s: &Storage| s.data.months.get("JAN").map_or(0, |m| m.fixed.len());
        assert!(storage.undo());
        assert_eq!(rent(&storage), 1);
        assert!(storage.undo());
        assert_eq!(rent(&storage), 0);
        storage.load();
        assert_eq!(rent(&storage), 0);
        assert!(!storage.undo());
        std::fs::remove_dir_all(&storage.cfg.data_dir)
    }
}

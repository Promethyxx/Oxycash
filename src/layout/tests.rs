use super::*;
use crate::model::Line;
use crate::years::ProfileBundle;

fn budget() -> AppData {
    let mut data = AppData::new_empty();
    data.categories.push("home".into());
    data.holdings.push(crate::model::Holding {
        id: "h1".into(),
        asset: "XAU".into(),
        amount: 2.5,
    });
    let month = data.months.entry("FEB".into()).or_default();
    month.fixed.push(Line::new("rent"));
    data
}

/// The months are not written in a fixed order.
fn value(json: Option<String>) -> Option<Value> {
    serde_json::from_str(&json?).ok()
}

#[test]
fn a_document_survives_being_split() {
    for doc in ["home", "home-2027"] {
        let mut data = budget();
        if doc != "home" {
            data.categories.clear();
            data.holdings.clear();
        } else {
            data.books.fiscal_start = 8;
            data.members.push(crate::model::Member {
                name: "Anne".into(),
                ..Default::default()
            });
        }
        let files = split(doc, &data.to_json()).unwrap_or_default();
        assert!(files.keys().all(|name| names(doc).contains(name)));
        assert_eq!(value(join(doc, &files)), value(Some(data.to_json())));
    }
    assert!(names("home").contains(&"2026.json".to_string()));
    assert_eq!(names("home"), ["config.json", "shared.json", "2026.json"]);
    assert_eq!(names("home-2027"), ["2027.json"]);
    assert_eq!(join("home", &Files::new()), None);
}

#[test]
fn the_tabs_of_a_profile_survive_being_split() {
    let mut data = budget();
    data.tabs = Some(crate::model::Tabs {
        charts: false,
        ..Default::default()
    });
    data.tutorial = Some(false);
    let files = split("home", &data.to_json()).unwrap_or_default();
    let back = join("home", &files).and_then(|json| AppData::from_json(&json).ok());
    assert_eq!(back.as_ref().and_then(|d| d.tabs.clone()), data.tabs);
    assert_eq!(back.and_then(|d| d.tutorial), Some(false));
}

#[test]
fn the_mode_of_a_profile_survives_being_split() {
    let mut data = budget();
    data.mode = Some(crate::model::Mode::Accounting);
    let files = split("home", &data.to_json()).unwrap_or_default();
    let back = join("home", &files).and_then(|json| AppData::from_json(&json).ok());
    assert_eq!(back.map(|d| d.mode()), Some(crate::model::Mode::Accounting));
}

#[test]
fn a_damaged_part_refuses_the_whole() {
    let mut files = split("home", &budget().to_json()).unwrap_or_default();
    files.insert("2026.json".into(), "{\"na".into());
    assert_eq!(join("home", &files), None);
}

#[test]
fn a_year_folder_is_gathered_and_kept() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("oxycash-months-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        ..Config::default()
    };
    let profile = profile_dir(&cfg, "default");
    let year = profile.join("2026");
    std::fs::create_dir_all(&year)?;
    let month = json!(budget().months["FEB"]).to_string();
    std::fs::write(year.join("02.json"), month)?;
    let rebates = r#"[]"#;
    std::fs::write(year.join("rabais.json"), rebates)?;
    upgrade(&cfg, "default");
    assert!(profile.join("2026.json").is_file());
    assert!(year.join("02.json").is_file());
    std::fs::remove_file(year.join("02.json"))?;
    let json = read(&cfg, "default").unwrap_or_default();
    let data = AppData::from_json(&json)?;
    assert_eq!(data.months["FEB"].fixed.len(), 1);
    std::fs::remove_dir_all(dir)
}

#[test]
fn the_four_files_of_a_year_become_one() {
    let month = json!(budget().months["FEB"]);
    let months = json!({ "FEB": month }).to_string();
    let mut files = Files::from([
        ("2027/months.json".to_string(), months),
        ("2027/rabais.json".to_string(), "[]".to_string()),
    ]);
    assert_eq!(
        gather("home-2027", &mut files, &names("home-2027")),
        Some(())
    );
    assert!(files.contains_key("2027.json"));
    let data = join("home-2027", &files).and_then(|json| AppData::from_json(&json).ok());
    assert_eq!(data.map(|d| d.months["FEB"].fixed.len()), Some(1));
    files.remove("2027.json");
    files.insert("2027/months.json".into(), "{\"na".into());
    assert_eq!(join("home-2027", &files), None);
}

#[test]
fn the_folder_of_the_previous_version_is_converted() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("oxycash-previous-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        ..Config::default()
    };
    let data = budget();
    let new = split("default", &data.to_json()).unwrap_or_default();
    let profile = profile_dir(&cfg, "default");
    let year = profile.join("2026");
    std::fs::create_dir_all(&year)?;
    let shared = object(&new, SHARED_FILE).unwrap_or_default();
    for (name, key) in OLD_SHARED {
        std::fs::write(profile.join(name), json!(shared[key]).to_string())?;
    }
    let yearly = object(&new, "2026.json").unwrap_or_default();
    for (name, key) in OLD_YEARLY {
        std::fs::write(year.join(name), json!(yearly[key]).to_string())?;
    }
    std::fs::write(year.join(MONTHLY), json!(yearly["months"]).to_string())?;
    std::fs::write(profile.join(CONFIG), &new[CONFIG])?;
    std::fs::write(year.join("last_sync.json"), "1\n{}")?;
    std::fs::write(year.join("seen_abc.json"), "{}")?;
    migrate(&cfg);
    assert!(profile.join(SHARED_FILE).is_file());
    assert!(profile.join("2026.json").is_file());
    assert!(dir.join("sync/default/2026/last_sync.json").is_file());
    assert!(!year.join("last_sync.json").exists());
    assert!(!year.join("seen_abc.json").exists());
    // The old files can be removed by hand
    for (name, _) in OLD_SHARED {
        std::fs::remove_file(profile.join(name))?;
    }
    std::fs::remove_dir_all(&year)?;
    let back = read(&cfg, "default");
    std::fs::remove_dir_all(dir)?;
    assert_eq!(value(back), value(Some(data.to_json())));
    Ok(())
}

#[test]
fn the_four_shared_files_become_one() {
    let data = budget();
    let mut files = split("home", &data.to_json()).unwrap_or_default();
    let shared = object(&files, SHARED_FILE).unwrap_or_default();
    files.remove(SHARED_FILE);
    for (name, key) in OLD_SHARED {
        files.insert(name.to_string(), json!(shared[key]).to_string());
    }
    assert_eq!(value(join("home", &files)), value(Some(data.to_json())));
    files.insert("dettes.json".into(), "{\"na".into());
    assert_eq!(join("home", &files), None);
}

#[test]
fn an_old_file_is_split_and_kept() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("oxycash-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        ..Config::default()
    };
    let old = budget().to_json();
    std::fs::write(dir.join("oxycash_default.json"), &old)?;
    migrate(&cfg);
    assert_eq!(value(read(&cfg, "default")), value(Some(old.clone())));
    assert_eq!(
        std::fs::read_to_string(dir.join("backup/oxycash_default_v1.json"))?,
        old
    );
    assert!(!dir.join("oxycash_default.json").exists());
    std::fs::remove_dir_all(dir)
}

#[test]
fn an_exported_folder_comes_back() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("oxycash-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let data = budget();
    let mut shared = data.clone();
    shared.set_year_part(AppData::default());
    let bundle = ProfileBundle {
        name: "Home".into(),
        shared,
        years: BTreeMap::from([(2027, data.year_part())]),
    };
    export(&dir, &bundle)?;
    assert!(is_profile_folder(&dir));
    assert!(!is_profile_folder(&dir.join("2027")));
    assert!(!dir.join("2026.json").exists());
    assert!(dir.join("2027.json").is_file());
    let folder = dir.join("2027");
    std::fs::create_dir_all(&folder)?;
    let months = json!({ "FEB": data.months["FEB"] }).to_string();
    std::fs::write(folder.join(MONTHLY), months)?;
    let year = import_year_folder(&folder)?;
    assert_eq!(year.months["FEB"].fixed.len(), 1);
    assert!(import_year_folder(&dir).is_err());
    let back = import(&dir)?;
    std::fs::remove_dir_all(dir)?;
    assert_eq!(back.name, "Home");
    assert_eq!(back.shared.categories, ["home"]);
    assert_eq!(back.years.keys().collect::<Vec<_>>(), [&2027]);
    Ok(())
}

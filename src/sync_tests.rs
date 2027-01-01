use crate::cloud::test_dav::Server;
use crate::cloud::webdav::{
    dav_adopt_folder, dav_backup_upload, dav_read, dav_read_index, dav_rename, dav_test_http,
    dav_write, dav_write_index, make_client, now_ts,
};
use crate::error::Error;
use crate::model::Line;
use crate::settings::{Config, DavProfile};
use crate::storage::{ProfileChange, Storage};
use crate::sync::{self, Remote, sync_profiles};
use crate::{cloud::remote::Expect, cloud::remote::Written, shared::sync_data};

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("oxycash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub(crate) fn config(server: &Server, name: &str) -> Config {
    Config {
        data_dir: folder(name).to_string_lossy().into_owned(),
        dav_url: server.url.clone(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
        ..Config::default()
    }
}

pub(crate) fn device(cfg: Config) -> Storage {
    let mut storage = Storage::new();
    storage.cfg = cfg;
    storage.load();
    storage
}

fn add_fixed(storage: &mut Storage, name: &str) {
    let month = storage.data.months.entry("JAN".into()).or_default();
    month.fixed.push(Line::new(name));
}

fn fixed(storage: &Storage) -> Vec<String> {
    storage
        .data
        .months
        .get("JAN")
        .map(|m| m.fixed.iter().map(|l| l.name.clone()).collect())
        .unwrap_or_default()
}

/// What the background worker does when a document is opened.
pub(crate) fn open(storage: &mut Storage) -> Result<bool, Box<dyn std::error::Error>> {
    let client = make_client()?;
    let mut synced = Vec::new();
    for (doc, json) in storage.local_documents() {
        let done = sync_data(&client, &storage.cfg, &doc, &json, true, now_ts());
        synced.push(done.map_err(|e| e.key())?);
    }
    Ok(storage.apply_remote(Remote::Synced(synced)))
}

/// Profile changes are ordered by their time in seconds.
fn next_second() {
    std::thread::sleep(std::time::Duration::from_millis(1100));
}

fn profile(server: &Server) -> DavProfile {
    DavProfile {
        slug: "default".into(),
        folder: "apps/oxycash_config".into(),
        dav_url: server.url.clone(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
    }
}

#[test]
fn a_line_saved_on_one_device_reaches_another() -> Outcome {
    let server = Server::start()?;
    let mut first = device(config(&server, "first"));
    add_fixed(&mut first, "Rent");
    first.save();
    sync::flush();
    assert!(
        server
            .paths()
            .iter()
            .any(|p| p.contains("/profiles/default/"))
    );

    let mut second = device(config(&server, "second"));
    assert!(open(&mut second)?);
    assert_eq!(fixed(&second), ["Rent"]);

    add_fixed(&mut second, "Water");
    second.save();
    sync::flush();
    assert!(open(&mut first)?);
    assert_eq!(fixed(&first), ["Rent", "Water"]);
    Ok(())
}

#[test]
fn only_the_files_that_changed_are_read_again() -> Outcome {
    let server = Server::start()?;
    let mut first = device(config(&server, "changed-first"));
    add_fixed(&mut first, "Rent");
    first.save();
    sync::flush();
    let mut second = device(config(&server, "changed-second"));
    open(&mut second)?;

    let targets = second.cfg.targets("default");
    let target = targets.first().ok_or("no server")?;
    let mut read = || -> Result<Vec<String>, Box<dyn std::error::Error>> {
        target.forget_memory();
        server.store().requests.clear();
        open(&mut second)?;
        let requests = server.store().requests.clone();
        Ok(requests
            .into_iter()
            .filter(|r| r.starts_with("GET ") && r.contains("/profiles/default/"))
            .collect())
    };
    assert_eq!(read()?, Vec::<String>::new());

    add_fixed(&mut first, "Water");
    first.save();
    sync::flush();
    let again = read()?;
    assert_eq!(again.len(), 1, "{again:?}");
    assert!(again.iter().all(|r| r.ends_with("2026.json")));
    assert_eq!(fixed(&second), ["Rent", "Water"]);
    Ok(())
}

#[test]
fn a_year_other_than_the_first_is_synchronised_too() -> Outcome {
    let server = Server::start()?;
    let mut first = device(config(&server, "year-first"));
    add_fixed(&mut first, "Rent");
    first.save();
    first.switch_year(2027);
    add_fixed(&mut first, "Water");
    first.save();
    sync::flush();

    let mut second = device(config(&server, "year-second"));
    second.switch_year(2027);
    assert!(open(&mut second)?);
    assert!(fixed(&second).contains(&"Water".to_string()));
    Ok(())
}

#[test]
fn a_new_profile_is_published_and_a_rename_follows() -> Outcome {
    let server = Server::start()?;
    let mut first = device(config(&server, "names-first"));
    let club = first.add_profile("Club");
    first.switch_profile(&club);
    add_fixed(&mut first, "Hall");
    first.save();
    sync::flush();

    let client = make_client()?;
    let found = sync_profiles(&client, &first.cfg).ok_or("no index")?;

    let mut second = device(config(&server, "names-second"));
    assert_eq!(second.apply_profiles(&found), ProfileChange::List);
    assert!(second.cfg.profiles.iter().any(|p| p.name == "Club"));
    second.switch_profile(&club);
    assert!(open(&mut second)?);

    next_second();
    let renamed = first.rename_profile(&club, "Choir");
    assert_eq!(renamed, "choir");
    let found = sync_profiles(&client, &first.cfg).ok_or("no index")?;
    assert_eq!(second.apply_profiles(&found), ProfileChange::Active);
    second.load();
    assert_eq!(fixed(&second), ["Hall"]);

    next_second();
    first.delete_profile(&renamed);
    let found = sync_profiles(&client, &first.cfg).ok_or("no index")?;
    second.apply_profiles(&found);
    assert!(second.cfg.profiles.iter().all(|p| p.slug != renamed));
    Ok(())
}

#[test]
fn a_second_server_receives_the_same_data() -> Outcome {
    let (main, extra) = (Server::start()?, Server::start()?);
    let mut cfg = config(&main, "two-servers");
    cfg.dav2_url = extra.url.clone();
    cfg.dav2_user = "u".into();
    cfg.dav2_pass = "p".into();
    cfg.dav2_enabled = true;
    let mut storage = device(cfg);
    add_fixed(&mut storage, "Rent");
    storage.save();
    sync::flush();
    assert!(!main.paths().is_empty());
    assert!(!extra.paths().is_empty());
    Ok(())
}

#[test]
fn a_refused_exchange_is_reported_and_keeps_the_local_data() -> Outcome {
    let server = Server::start()?;
    server.store().refuse = Some(401);
    let mut storage = device(config(&server, "refused"));
    add_fixed(&mut storage, "Rent");
    storage.save();
    sync::flush();
    let client = make_client()?;
    let (doc, json) = storage.local_documents().pop().ok_or("no document")?;
    let error = sync_data(&client, &storage.cfg, &doc, &json, true, now_ts()).err();
    let error = error.ok_or("accepted")?;
    assert!(!storage.apply_remote(Remote::Failed(error)));
    assert_eq!(fixed(&storage), ["Rent"]);
    Ok(())
}

#[test]
fn the_connection_test_tells_what_is_wrong() -> Outcome {
    let server = Server::start()?;
    let test = |dp: &DavProfile| -> Result<(bool, String), Error> {
        Ok(dav_test_http(dp, make_client()?, "en"))
    };
    let mut dp = profile(&server);
    assert!(test(&dp)?.0);
    server.store().refuse = Some(401);
    let (ok, message) = test(&dp)?;
    assert!(!ok && message.contains("401"));
    dp.dav_url = "http://cloud.example.com".into();
    assert!(!test(&dp)?.0);
    dp.dav_url.clear();
    assert!(!test(&dp)?.0);
    dp.dav_url = "http://127.0.0.1:1".into();
    assert!(test(&dp)?.1.starts_with("ERR"));
    Ok(())
}

#[test]
fn a_write_creates_the_folders_and_never_overwrites_a_newer_file() -> Outcome {
    let server = Server::start()?;
    let (client, dp, cfg) = (make_client()?, profile(&server), config(&server, "write"));
    let write =
        |body: &str, expect: &Expect| dav_write(&client, &dp, "a/b.json", body, expect, &cfg);
    assert_eq!(write("1", &Expect::Absent), Written::Done);
    let (_, version) = dav_read(&client, &dp, "a/b.json")?.ok_or("missing")?;
    let version = Expect::Version(version.ok_or("no tag")?);
    assert_eq!(write("2", &version), Written::Done);
    assert_eq!(write("3", &version), Written::Conflict);
    assert_eq!(write("3", &Expect::Absent), Written::Conflict);
    assert_eq!(dav_read(&client, &dp, "a/c.json")?, None);
    server.store().refuse = Some(500);
    assert_eq!(write("4", &Expect::Any), Written::Failed);
    assert!(dav_read(&client, &dp, "a/b.json").is_err());
    Ok(())
}

#[test]
fn only_the_thirty_newest_backups_stay_on_the_server() -> Outcome {
    let server = Server::start()?;
    let (client, dp, cfg) = (make_client()?, profile(&server), config(&server, "backups"));
    for day in 1..=31 {
        let path =
            format!("/apps/oxycash_config/backup/oxycash_default_2020-01-{day:02}_000000.json");
        server.store().put(&path, "{}");
    }
    dav_backup_upload(&client, &dp, "{}", &cfg);
    let paths = server.paths();
    assert_eq!(paths.len(), 30);
    assert!(paths.iter().all(|p| !p.ends_with("2020-01-01_000000.json")));
    Ok(())
}

#[test]
fn old_folders_and_files_are_moved_to_their_new_names() -> Outcome {
    let server = Server::start()?;
    let (client, dp, cfg) = (make_client()?, profile(&server), config(&server, "moves"));
    server
        .store()
        .put("/old/oxycash_config/oxycash_default.json", "{}");
    server.store().put("/apps/keep.txt", "");
    dav_adopt_folder(&client, &dp, "old/oxycash_config", &cfg)?;
    assert!(
        server
            .paths()
            .contains(&"/apps/oxycash_config/oxycash_default.json".to_string())
    );

    dav_rename(&dp, "club", &cfg);
    let paths = server.paths();
    assert!(paths.contains(&"/apps/oxycash_config/oxycash_club.json".to_string()));
    assert!(!paths.contains(&"/apps/oxycash_config/oxycash_default.json".to_string()));
    Ok(())
}

#[test]
fn the_profile_list_is_read_only_when_it_can_be_trusted() -> Outcome {
    let server = Server::start()?;
    let (client, dp, cfg) = (make_client()?, profile(&server), config(&server, "index"));
    assert!(matches!(dav_read_index(&client, &dp, &cfg), Ok(None)));
    server.store().put("/apps/keep.txt", "");
    dav_write_index(&client, &dp, "not a list", &cfg);
    assert!(dav_read_index(&client, &dp, &cfg).is_err());
    server.store().refuse = Some(500);
    assert!(dav_read_index(&client, &dp, &cfg).is_err());
    Ok(())
}

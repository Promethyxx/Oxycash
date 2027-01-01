// oxycash-rs - settings/store.rs
use std::sync::atomic::{AtomicBool, Ordering};

use super::backup::ts_filename;
use super::{Account, Config, Profile, ProfileLock, Service, default_conf_file};
use crate::security::crypt;
use crate::security::secrets;

/// Copy a file that can no longer be parsed, so that it is never silently overwritten.
pub fn keep_unreadable(cfg: &Config, path: &std::path::Path) {
    if already_kept(path) {
        return;
    }
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".corrupt-{}", ts_filename()));
    if let Err(e) = std::fs::copy(path, &name) {
        crate::cloud::webdav::log_dav(cfg, &format!("keep {:?} failed: {}", path, e));
    }
}

/// Whether a copy with the same content is already next to the file.
fn already_kept(path: &std::path::Path) -> bool {
    let (Some(dir), Some(name), Ok(content)) =
        (path.parent(), path.file_name(), std::fs::read(path))
    else {
        return false;
    };
    let prefix = format!("{}.corrupt-", name.to_string_lossy());
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix)
                && std::fs::read(entry.path()).is_ok_and(|kept| kept == content)
        })
    })
}

/// Read passwords from the vault, and move any still written in the config file into it.
fn unlock_passwords(cfg: &mut Config) {
    let legacy = !cfg.dav_pass.is_empty()
        || !cfg.dav2_pass.is_empty()
        || cfg.cloud.as_ref().is_some_and(|a| !a.token.is_empty())
        || !cfg.dropbox_token.is_empty()
        || !cfg.onedrive_token.is_empty()
        || !cfg.google_token.is_empty();
    let log = cfg.clone();
    for (account, password) in [
        (secrets::DAV, &mut cfg.dav_pass),
        (secrets::DAV2, &mut cfg.dav2_pass),
    ] {
        if !password.is_empty() {
            continue;
        }
        match secrets::load(account) {
            Ok(found) => *password = found.unwrap_or_default(),
            Err(e) => {
                crate::cloud::webdav::log_dav(&log, &format!("vault: read {account} failed: {e}"))
            }
        }
    }
    unlock_account(cfg, &log);
    for profile in &cfg.profiles {
        let account = secrets::sync_account(&profile.slug);
        if !cfg.sync_phrases.contains_key(&profile.slug) {
            match secrets::load(&account) {
                Ok(Some(phrase)) => {
                    cfg.sync_phrases.insert(profile.slug.clone(), phrase);
                }
                Ok(None) => {}
                Err(e) => crate::cloud::webdav::log_dav(
                    &log,
                    &format!("vault: read {account} failed: {e}"),
                ),
            }
        }
    }
    for (slug, phrase) in &cfg.sync_phrases {
        crate::security::seal::set(slug, Some(phrase));
    }
    if legacy {
        save_config(cfg);
    }
}

fn vault_token(log: &Config, service: Service) -> String {
    secrets::load(service.name())
        .inspect_err(|e| {
            let line = format!("vault: read {} failed: {e}", service.name());
            crate::cloud::webdav::log_dav(log, &line);
        })
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Read the token of the main service. Settings of 4.0.3 and earlier name no service: the
/// first that has a token is the main one.
fn unlock_account(cfg: &mut Config, log: &Config) {
    let written = [
        (Service::Dropbox, std::mem::take(&mut cfg.dropbox_token)),
        (Service::OneDrive, std::mem::take(&mut cfg.onedrive_token)),
        (Service::Google, std::mem::take(&mut cfg.google_token)),
    ];
    if let Some(account) = &mut cfg.cloud {
        if account.token.is_empty() {
            account.token = vault_token(log, account.service);
        }
        return;
    }
    cfg.cloud = written.into_iter().find_map(|(service, mut token)| {
        if token.is_empty() {
            token = vault_token(log, service);
        }
        (!token.is_empty()).then_some(Account { service, token })
    });
}

static VAULT_REFUSED: AtomicBool = AtomicBool::new(false);

/// True when the last save had to leave a password unencrypted in the config file.
pub fn vault_refused() -> bool {
    VAULT_REFUSED.load(Ordering::Relaxed)
}

/// The config as written to disk. A password stays in it only if the vault refused it.
fn lock_passwords(cfg: &Config) -> Config {
    let mut stored = cfg.clone();
    // OneDrive replaces its token as it is used: the latest one is the one to keep
    if let Some(account) = &mut stored.cloud
        && account.service == Service::OneDrive
    {
        account.token = crate::cloud::oauth::latest(&account.token);
    }
    let account = stored
        .cloud
        .as_mut()
        .map(|a| (a.service.name(), &mut a.token));
    let mut refused = false;
    for (account, password) in [
        (secrets::DAV, &mut stored.dav_pass),
        (secrets::DAV2, &mut stored.dav2_pass),
    ]
    .into_iter()
    .chain(account)
    {
        if password.is_empty() {
            continue;
        }
        match secrets::save(account, password) {
            Ok(()) => password.clear(),
            Err(e) => {
                crate::cloud::webdav::log_dav(cfg, &format!("vault: save {account} failed: {e}"));
                refused = true;
            }
        }
    }
    stored.sync_phrases.retain(|slug, phrase| {
        let account = secrets::sync_account(slug);
        secrets::save(&account, phrase)
            .inspect_err(|e| {
                crate::cloud::webdav::log_dav(cfg, &format!("vault: save {account} failed: {e}"));
                refused = true;
            })
            .is_err()
    });
    VAULT_REFUSED.store(refused, Ordering::Relaxed);
    stored
}

fn read_config(path: &std::path::Path) -> Config {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Config::default();
    };
    match serde_json::from_str::<Config>(&text) {
        Ok(mut cfg) => {
            if cfg.profiles.is_empty() {
                cfg.profiles.push(Profile::default_profile());
                cfg.active = "default".into();
            }
            cfg.share_master_password();
            unlock_passwords(&mut cfg);
            cfg
        }
        Err(e) => {
            let cfg = Config::default();
            crate::cloud::webdav::log_dav(&cfg, &format!("config unreadable: {e}"));
            keep_unreadable(&cfg, path);
            cfg
        }
    }
}

pub fn load_config() -> Config {
    read_config(&default_conf_file())
}

/// Copy the profile files that the new folder does not have yet.
pub fn copy_data_files(
    slugs: &[String],
    from: &std::path::Path,
    to: &std::path::Path,
) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for slug in slugs {
        let folder = std::path::Path::new(crate::layout::FOLDER).join(slug);
        let source = from.join(&folder);
        if source.is_dir() {
            copy_missing(&source, &to.join(folder))?;
        }
    }
    Ok(())
}

fn copy_missing(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_missing(&entry.path(), &target)?;
        // A reference copy only holds for the folder it was made in
        } else if !target.exists() && entry.file_name() != crate::shared::BASE_FILE {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn create_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn save_config(cfg: &Config) {
    if let Err(e) = write_config(&default_conf_file(), cfg) {
        crate::cloud::webdav::log_dav(cfg, &format!("config not saved: {e}"));
    }
}

fn write_config(path: &std::path::Path, cfg: &Config) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let json = serde_json::to_string_pretty(&lock_passwords(cfg))?;
    crypt::replace(path, &json)
}

/// Set or remove the password of a profile. Nothing changes unless the config is written,
/// as files must never be encrypted with a key that is not on disk.
pub fn save_lock(cfg: &mut Config, slug: &str, lock: Option<ProfileLock>) -> std::io::Result<()> {
    write_lock(&default_conf_file(), cfg, slug, lock)
}

fn write_lock(
    path: &std::path::Path,
    cfg: &mut Config,
    slug: &str,
    lock: Option<ProfileLock>,
) -> std::io::Result<()> {
    let before = match lock {
        Some(lock) => cfg.locks.insert(slug.to_string(), lock),
        None => cfg.locks.remove(slug),
    };
    write_config(path, cfg).inspect_err(|_| {
        match before {
            Some(lock) => cfg.locks.insert(slug.to_string(), lock),
            None => cfg.locks.remove(slug),
        };
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_not_written_to_the_config() {
        let cfg = Config {
            dav_pass: "s3cret".into(),
            ..Config::default()
        };
        let mut stored = lock_passwords(&cfg);
        assert!(stored.dav_pass.is_empty());
        unlock_passwords(&mut stored);
        assert_eq!(stored.dav_pass, "s3cret");
    }

    fn read(json: &str) -> serde_json::Result<Config> {
        let mut cfg: Config = serde_json::from_str(json)?;
        unlock_passwords(&mut cfg);
        Ok(cfg)
    }

    #[test]
    fn an_account_of_an_earlier_version_is_still_signed_in() -> serde_json::Result<()> {
        // 4.0.3 named no service: the token was in the vault, or in the file if it refused it
        let from_file = read(r#"{"profiles":[],"onedrive_token":"written"}"#)?;
        assert_eq!(from_file.service(), Some(Service::OneDrive));
        // The mock vault is shared by the tests: leave only the token wanted
        secrets::delete(secrets::DROPBOX).ok();
        secrets::delete(secrets::ONEDRIVE).ok();
        secrets::save(secrets::GOOGLE, "vaulted").ok();
        let from_vault = read(r#"{"profiles":[]}"#)?;
        assert_eq!(from_vault.service(), Some(Service::Google));

        let written = serde_json::to_string(&lock_passwords(&from_vault))?;
        assert!(written.contains(r#""cloud":{"service":"google"}"#));
        assert!(!written.contains("google_token") && !written.contains("vaulted"));
        assert_eq!(read(&written)?.cloud, from_vault.cloud);
        Ok(())
    }

    #[test]
    fn an_unknown_service_does_not_spoil_the_settings() -> serde_json::Result<()> {
        let cfg: Config =
            serde_json::from_str(r#"{"profiles":[],"currency":"EUR","cloud":{"service":"box"}}"#)?;
        assert_eq!((cfg.cloud, cfg.currency.as_str()), (None, "EUR"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn config_directories_are_private() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("oxycash-config-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("nested");
        create_private_dir(&nested)?;
        assert_eq!(
            std::fs::metadata(&nested)?.permissions().mode() & 0o777,
            0o700
        );
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o755))?;
        create_private_dir(&nested)?;
        assert_eq!(
            std::fs::metadata(&nested)?.permissions().mode() & 0o777,
            0o700
        );
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn data_files_follow_the_folder_without_overwriting() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("oxycash_dir_{}", std::process::id()));
        let (from, to) = (root.join("from"), root.join("to"));
        let (a, b) = ("profiles/a/2026/01.json", "profiles/b/config.json");
        std::fs::create_dir_all(from.join("profiles/a/2026"))?;
        std::fs::create_dir_all(from.join("profiles/b"))?;
        std::fs::create_dir_all(to.join("profiles/b"))?;
        std::fs::write(from.join(a), "old a")?;
        std::fs::write(from.join(b), "old b")?;
        std::fs::write(to.join(b), "kept")?;
        copy_data_files(&["a".into(), "b".into()], &from, &to)?;
        assert_eq!(std::fs::read_to_string(to.join(a))?, "old a");
        assert_eq!(std::fs::read_to_string(to.join(b))?, "kept");
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn keeps_a_copy_of_an_unreadable_config() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash_cfg_{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("config.json");
        std::fs::write(&path, "{broken")?;
        assert_eq!(read_config(&path).profiles.len(), 1);
        let kept = std::fs::read_dir(&dir)?
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().contains(".corrupt-"))
            .count();
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(kept, 1);
        Ok(())
    }

    #[test]
    fn a_password_that_cannot_be_saved_is_not_set() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let blocker = dir.join("file");
        std::fs::write(&blocker, "")?;
        let lock = ProfileLock {
            hash: "hash".into(),
            key: "key".into(),
        };
        let mut cfg = Config::default();
        let unwritable = blocker.join("config.json");
        assert!(write_lock(&unwritable, &mut cfg, "default", Some(lock.clone())).is_err());
        assert!(cfg.locks.is_empty());
        write_lock(
            &dir.join("config.json"),
            &mut cfg,
            "default",
            Some(lock.clone()),
        )?;
        assert!(write_lock(&unwritable, &mut cfg, "default", None).is_err());
        assert_eq!(cfg.locks.get("default"), Some(&lock));
        Ok(())
    }
}

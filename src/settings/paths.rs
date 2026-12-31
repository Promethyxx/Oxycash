// oxycash-rs - settings/paths.rs
use std::path::PathBuf;

use super::Config;
#[cfg(all(not(target_os = "android"), not(test)))]
use super::cloud::{DAV_FOLDER, OLD_DAV_FOLDER};

#[cfg(target_os = "android")]
static ANDROID_DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn set_android_data_dir(path: PathBuf) {
    let _ = ANDROID_DATA_DIR.set(path);
}

#[cfg(target_os = "android")]
pub fn app_dir() -> PathBuf {
    ANDROID_DATA_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."))
}

pub(super) const CONFIG_FILE: &str = "settings.json";

/// The name of the settings in earlier versions.
const OLD_CONFIG_FILE: &str = "config.json";

#[cfg(not(target_os = "android"))]
fn has_config(dir: &std::path::Path) -> bool {
    dir.join(CONFIG_FILE).exists() || dir.join(OLD_CONFIG_FILE).exists()
}

/// The settings of `dir`, renamed if they still have their old name.
fn adopt_config(dir: &std::path::Path) -> PathBuf {
    let (old, new) = (dir.join(OLD_CONFIG_FILE), dir.join(CONFIG_FILE));
    if !new.exists() && old.exists() && std::fs::rename(&old, &new).is_err() {
        old
    } else {
        new
    }
}

/// `Documents/oxycash` on Windows and Linux, or where earlier versions kept the
/// data when there is no usable documents folder.
/// macOS: `oxycash` next to the executable when it is writable, otherwise the
/// user's data directory.
#[cfg(not(target_os = "android"))]
pub fn app_dir() -> PathBuf {
    #[cfg(test)]
    {
        let dir = std::env::temp_dir().join(format!(
            "oxycash_test_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }
    #[cfg(not(test))]
    app_dir_once()
}

#[cfg(all(not(target_os = "android"), not(test)))]
fn app_dir_once() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if cfg!(feature = "screenshots") {
            let dir = std::env::temp_dir().join("oxycash_screenshots");
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            return dir;
        }
        let portable = std::env::current_exe()
            .ok()
            .filter(|exe| !in_app_bundle(exe))
            .and_then(|exe| {
                let parent = exe.parent()?;
                Some(renamed_folder(
                    parent.join(OLD_DAV_FOLDER),
                    parent.join(DAV_FOLDER),
                ))
            });
        let local = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("oxycash");
        if cfg!(target_os = "macos") {
            return portable.filter(|dir| is_writable(dir)).unwrap_or(local);
        }
        let old = portable.filter(|dir| has_config(dir)).unwrap_or(local);
        match dirs::document_dir() {
            Some(documents) => {
                // The Store package used a capital; only the case changes, which
                // the Windows file system accepts
                if cfg!(windows) {
                    let _ = std::fs::rename(documents.join("Oxycash"), documents.join(DAV_FOLDER));
                }
                move_to_documents(&old, documents.join(DAV_FOLDER))
            }
            None => old,
        }
    })
    .clone()
}

/// Give a data folder its new name, and stay in the old one if that cannot be done.
#[cfg(not(target_os = "android"))]
fn renamed_folder(old: PathBuf, new: PathBuf) -> PathBuf {
    let pending = has_config(&old) && !has_config(&new);
    if pending && std::fs::rename(&old, &new).is_err() {
        old
    } else {
        new
    }
}

/// Copy once what earlier versions kept in `old`, and stay there if that cannot be done.
#[cfg(not(target_os = "android"))]
fn move_to_documents(old: &std::path::Path, new: PathBuf) -> PathBuf {
    let moved = has_config(&new)
        || (is_writable(&new) && (!has_config(old) || copy_folder(old, &new).is_ok()));
    if moved { new } else { old.to_path_buf() }
}

/// The configuration goes last: its presence marks a complete copy.
#[cfg(not(target_os = "android"))]
fn copy_folder(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if entry.file_name() != CONFIG_FILE && entry.file_name() != OLD_CONFIG_FILE {
            std::fs::copy(entry.path(), target)?;
        }
    }
    for name in [OLD_CONFIG_FILE, CONFIG_FILE] {
        let config = from.join(name);
        if config.exists() {
            std::fs::copy(config, to.join(name))?;
        }
    }
    Ok(())
}

/// A macOS bundle is replaced by each update and removed with the app.
#[cfg(not(target_os = "android"))]
fn in_app_bundle(exe: &std::path::Path) -> bool {
    exe.ancestors()
        .any(|p| p.extension().is_some_and(|e| e == "app"))
}

#[cfg(not(target_os = "android"))]
fn is_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".write_test");
    let ok = std::fs::create_dir_all(dir).is_ok() && std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

pub fn base_dir(cfg: &Config) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let _ = cfg;
        app_dir()
    }
    #[cfg(not(target_os = "android"))]
    {
        if !cfg.data_dir.trim().is_empty() {
            return PathBuf::from(cfg.data_dir.trim());
        }
        app_dir()
    }
}

pub fn backup_dir(cfg: &Config) -> PathBuf {
    base_dir(cfg).join("backup")
}

pub fn default_conf_file() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        ANDROID_DATA_DIR
            .get()
            .map_or_else(|| PathBuf::from(CONFIG_FILE), |dir| adopt_config(dir))
    }
    #[cfg(not(target_os = "android"))]
    {
        adopt_config(&app_dir())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_never_kept_inside_a_macos_bundle() {
        let inside = "/Applications/Oxycash.app/Contents/MacOS/Oxycash";
        assert!(in_app_bundle(inside.as_ref()));
        assert!(!in_app_bundle("/opt/oxycash/Oxycash".as_ref()));
        assert!(!in_app_bundle("C:/Apps/Oxycash.exe".as_ref()));
    }

    #[test]
    fn earlier_data_is_copied_once_to_the_new_folder() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("oxycash_move_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("backup"))?;
        std::fs::write(old.join(CONFIG_FILE), "config")?;
        std::fs::write(old.join("backup").join("a.json"), "a")?;

        assert_eq!(move_to_documents(&old, new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join(CONFIG_FILE))?, "config");
        assert_eq!(
            std::fs::read_to_string(new.join("backup").join("a.json"))?,
            "a"
        );

        std::fs::write(old.join(CONFIG_FILE), "stale")?;
        assert_eq!(move_to_documents(&old, new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join(CONFIG_FILE))?, "config");
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn the_old_settings_are_renamed() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash_settings_{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("config.json"), "kept")?;
        let path = adopt_config(&dir);
        assert_eq!(path, dir.join("settings.json"));
        assert_eq!(std::fs::read_to_string(path)?, "kept");
        assert!(!dir.join("config.json").exists());
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn the_old_data_folder_is_renamed_once() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash_name_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (old, new) = (dir.join("oxycash_config"), dir.join("oxycash"));
        std::fs::create_dir_all(&old)?;
        std::fs::write(old.join("config.json"), "old")?;
        assert_eq!(renamed_folder(old.clone(), new.clone()), new);
        assert!(!old.exists());
        std::fs::create_dir_all(&old)?;
        std::fs::write(old.join("config.json"), "stale")?;
        assert_eq!(renamed_folder(old.clone(), new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join("config.json"))?, "old");
        assert!(old.exists());
        std::fs::remove_dir_all(dir)
    }
}

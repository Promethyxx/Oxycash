//! Encryption of the local data files of each profile that has a password.
//! A random key encrypts the files; the configuration keeps it wrapped by the password.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use argon2::Argon2;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};

pub type Key = [u8; 32];

const HEADER: &str = "OXYENC1\n";
/// Prefix of a key wrapped with the strengthened parameters. Without it, the defaults apply.
const WRAP_HEADER: &str = "OXYK2:";
const SALT: usize = 16;
const NONCE: usize = 24;

/// Stronger than the defaults: 64 MiB, three passes. Only used at unlock and when wrapping.
const STRONG_PARAMS: argon2::Params = match argon2::Params::new(65_536, 3, 1, None) {
    Ok(params) => params,
    Err(_) => argon2::Params::DEFAULT,
};

pub fn argon2_strong() -> Argon2<'static> {
    Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        STRONG_PARAMS,
    )
}

/// A profile protected by a password. Without a slot, its files are plain.
#[derive(Clone, Copy, Default)]
struct Slot {
    key: Option<Key>,
    /// False once another profile is shown: the password is asked again, while the key
    /// stays for the work still running in the background.
    open: bool,
}

static SLOTS: Mutex<BTreeMap<String, Slot>> = Mutex::new(BTreeMap::new());

fn slots() -> MutexGuard<'static, BTreeMap<String, Slot>> {
    SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called at startup, before any data file is touched.
pub fn protect(slug: &str) {
    slots().entry(slug.to_string()).or_default();
}

/// True when the profile asks for its password before being shown or handled.
pub fn locked(slug: &str) -> bool {
    slots().get(slug).is_some_and(|slot| !slot.open)
}

/// True while the files of the profile can neither be read nor written.
pub fn keyless(slug: &str) -> bool {
    slots().get(slug).is_some_and(|slot| slot.key.is_none())
}

pub fn enabled(slug: &str) -> bool {
    slots().contains_key(slug)
}

pub fn unlock(slug: &str, key: Key) {
    let slot = Slot {
        key: Some(key),
        open: true,
    };
    slots().insert(slug.to_string(), slot);
}

/// Ask for the password again the next time.
pub fn close(slug: &str) {
    if let Some(slot) = slots().get_mut(slug) {
        slot.open = false;
    }
}

/// The profile has no password any more.
pub fn forget(slug: &str) {
    slots().remove(slug);
}

/// A renamed profile keeps its password.
pub fn rename(from: &str, to: &str) {
    let mut slots = slots();
    if let Some(slot) = slots.remove(from) {
        slots.insert(to.to_string(), slot);
    }
}

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}

pub fn new_key() -> Option<Key> {
    random()
}

fn seal_bytes(key: &Key, data: &[u8]) -> Option<Vec<u8>> {
    let nonce = random::<NONCE>()?;
    let sealed = XChaCha20Poly1305::new(&(*key).into())
        .encrypt(&XNonce::from(nonce), data)
        .ok()?;
    Some([nonce.as_slice(), &sealed].concat())
}

fn open_bytes(key: &Key, data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = data.split_first_chunk::<NONCE>()?;
    XChaCha20Poly1305::new(&(*key).into())
        .decrypt(&XNonce::from(*nonce), sealed)
        .ok()
}

fn password_key(password: &str, salt: &[u8], argon2: &Argon2<'static>) -> Option<Key> {
    let mut key = [0; 32];
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .ok()?;
    Some(key)
}

/// The key as kept in the configuration, readable only with the password.
pub fn wrap(password: &str, key: &Key) -> Option<String> {
    let salt = random::<SALT>()?;
    let argon2 = argon2_strong();
    let sealed = seal_bytes(&password_key(password, &salt, &argon2)?, key)?;
    Some(format!(
        "{WRAP_HEADER}{}",
        STANDARD.encode([salt.as_slice(), &sealed].concat())
    ))
}

pub fn unwrap_key(password: &str, wrapped: &str) -> Option<Key> {
    let (wrapped, argon2) = match wrapped.strip_prefix(WRAP_HEADER) {
        Some(rest) => (rest, argon2_strong()),
        None => (wrapped, Argon2::default()),
    };
    let data = STANDARD.decode(wrapped).ok()?;
    let (salt, sealed) = data.split_first_chunk::<SALT>()?;
    open_bytes(&password_key(password, salt, &argon2)?, sealed)?
        .try_into()
        .ok()
}

fn seal(key: &Key, text: &str) -> Option<String> {
    let sealed = seal_bytes(key, text.as_bytes())?;
    Some(format!("{HEADER}{}", STANDARD.encode(sealed)))
}

/// Plain text is returned as it is.
fn open(key: Option<&Key>, content: String) -> io::Result<String> {
    let Some(body) = content.strip_prefix(HEADER) else {
        return Ok(content);
    };
    STANDARD
        .decode(body.trim())
        .ok()
        .and_then(|data| open_bytes(key?, &data))
        .and_then(|data| String::from_utf8(data).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "cannot decrypt"))
}

/// Never leaves a half written file behind.
pub fn replace(path: &Path, content: &str) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let written =
        write_synced(&temporary, content).and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written?;
    #[cfg(unix)]
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        let _ = std::fs::File::open(dir).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

fn write_synced(path: &Path, content: &str) -> io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

/// No budget or bank statement comes close: anything beyond this is a mistake or an attack.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The content of a file, refusing oversized ones.
pub fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    read_at_most(path, MAX_FILE_BYTES)
}

fn read_at_most(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file too large"));
    }
    Ok(bytes)
}

/// Plain files are returned as they are, the others with whichever key opens them.
pub fn read(path: &Path) -> io::Result<String> {
    let content = String::from_utf8(read_bounded(path)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if content.starts_with(crate::security::seal::HEADER) {
        return crate::security::seal::open_any(&content)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "cannot decrypt"));
    }
    if !content.starts_with(HEADER) {
        return Ok(content);
    }
    let keys: Vec<Key> = slots().values().filter_map(|slot| slot.key).collect();
    keys.iter()
        .find_map(|key| open(Some(key), content.clone()).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "cannot decrypt"))
}

/// Write a file of the profile, encrypted when it has a password.
pub fn write(slug: &str, path: &Path, text: &str) -> io::Result<()> {
    let slot = slots().get(slug).copied();
    match slot {
        None => replace(path, text),
        Some(Slot { key: None, .. }) => {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked"))
        }
        Some(Slot { key: Some(key), .. }) => {
            let sealed = seal(&key, text).ok_or_else(|| io::Error::other("cannot encrypt"))?;
            replace(path, &sealed)
        }
    }
}

fn is_data_file(name: &str) -> bool {
    let data = name.starts_with("oxycash_")
        && (name.ends_with(".json") || name.contains(".json.corrupt-"));
    data || (name.starts_with(".oxycash_") && name.ends_with(".base.json"))
}

fn data_files(folder: &Path, any_json: bool) -> io::Result<Vec<PathBuf>> {
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let data = is_data_file(&name)
            || (any_json && (name.ends_with(".json") || name.contains(".json.corrupt-")));
        if entry.file_type()?.is_file() && data {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// Encrypt, or decrypt, the data files of this folder whose name is wanted. Decrypting fails
/// on a file that cannot be opened with this key, except a copy already set aside as corrupt,
/// or unless such files are to be left alone.
pub fn convert(
    folder: &Path,
    wanted: &dyn Fn(&str) -> bool,
    key: &Key,
    encrypt: bool,
    skip_foreign: bool,
) -> io::Result<()> {
    for path in data_files(folder, false)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !wanted(&name) {
            continue;
        }
        match convert_file(&path, key, encrypt) {
            Err(e) if skip_foreign && e.kind() == io::ErrorKind::InvalidData => {}
            other => other?,
        }
    }
    Ok(())
}

/// The same for a folder holding nothing but data, and its subfolders.
pub fn convert_tree(folder: &Path, key: &Key, encrypt: bool) -> io::Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    for path in data_files(folder, true)? {
        convert_file(&path, key, encrypt)?;
    }
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            convert_tree(&entry.path(), key, encrypt)?;
        }
    }
    Ok(())
}

fn convert_file(path: &Path, key: &Key, encrypt: bool) -> io::Result<()> {
    let content = std::fs::read_to_string(path)?;
    if content.starts_with(HEADER) == encrypt {
        return Ok(());
    }
    if encrypt {
        let sealed = seal(key, &content).ok_or_else(|| io::Error::other("cannot encrypt"))?;
        replace(path, &sealed)?;
    } else {
        match open(Some(key), content) {
            Ok(text) => replace(path, &text)?,
            Err(_) if path.to_string_lossy().contains(".json.corrupt-") => {}
            Err(e) => {
                let text = format!("{}: {e}", path.display());
                return Err(io::Error::new(e.kind(), text));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_password_gives_the_key_back() {
        let key = [7; 32];
        let wrapped = wrap("open sesame", &key).unwrap_or_default();
        assert!(wrapped.starts_with(WRAP_HEADER));
        assert_eq!(unwrap_key("open sesame", &wrapped), Some(key));
        assert_eq!(unwrap_key("open sesame ", &wrapped), None);
        assert_eq!(unwrap_key("open sesame", "garbage"), None);
    }

    #[test]
    fn a_key_wrapped_by_an_earlier_version_still_opens() {
        let salt = random::<SALT>().unwrap();
        let mut derived = [0; 32];
        Argon2::default()
            .hash_password_into(b"old pass", &salt, &mut derived)
            .unwrap();
        let key = [9; 32];
        let sealed = seal_bytes(&derived, &key).unwrap();
        let legacy = STANDARD.encode([salt.as_slice(), &sealed].concat());
        assert_eq!(unwrap_key("old pass", &legacy), Some(key));
        assert_eq!(unwrap_key("wrong pass", &legacy), None);
    }

    #[test]
    fn data_files_are_encrypted_and_restored() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-crypt-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let data = dir.join("oxycash_a.json");
        let other = dir.join("config.json");
        std::fs::write(&data, "rent 1200")?;
        std::fs::write(&other, "kept")?;
        let key = [1; 32];

        let all = |_: &str| true;
        convert(&dir, &all, &key, true, false)?;
        let sealed = std::fs::read_to_string(&data)?;
        assert!(sealed.starts_with(HEADER) && !sealed.contains("rent"));
        assert!(open(Some(&[2; 32]), sealed.clone()).is_err());
        assert!(open(None, sealed.clone()).is_err());
        assert_eq!(open(Some(&key), sealed)?, "rent 1200");
        assert_eq!(std::fs::read_to_string(&other)?, "kept");

        convert(&dir, &all, &key, false, false)?;
        assert_eq!(std::fs::read_to_string(&data)?, "rent 1200");
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn a_file_that_cannot_be_decrypted_stops_the_removal() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-foreign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let copy = dir.join("oxycash_a.json.corrupt-1");
        std::fs::write(&copy, "rent 1200")?;
        let all = |_: &str| true;
        convert(&dir, &all, &[2; 32], true, false)?;
        convert(&dir, &all, &[1; 32], false, false)?;

        let data = dir.join("oxycash_a.json");
        std::fs::write(&data, "rent 1200")?;
        convert(&dir, &all, &[2; 32], true, false)?;
        let sealed = std::fs::read_to_string(&data)?;
        assert!(convert(&dir, &all, &[1; 32], false, false).is_err());
        convert(&dir, &all, &[1; 32], false, true)?;
        assert_eq!(std::fs::read_to_string(&data)?, sealed);
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn each_profile_has_its_own_lock() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-slots-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("oxycash_a.json");
        protect("slots-a");
        assert!(locked("slots-a") && keyless("slots-a") && !locked("slots-b"));
        assert!(write("slots-a", &file, "rent").is_err());

        unlock("slots-a", [3; 32]);
        write("slots-a", &file, "rent")?;
        assert!(std::fs::read_to_string(&file)?.starts_with(HEADER));
        write("slots-b", &dir.join("oxycash_b.json"), "plain")?;
        assert_eq!(
            std::fs::read_to_string(dir.join("oxycash_b.json"))?,
            "plain"
        );

        close("slots-a");
        assert!(locked("slots-a") && !keyless("slots-a"));
        assert_eq!(read(&file)?, "rent");
        rename("slots-a", "slots-c");
        assert!(locked("slots-c") && !enabled("slots-a"));
        forget("slots-c");
        assert!(read(&file).is_err());
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn replacing_a_file_leaves_no_temporary_behind() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("oxycash-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let target = dir.join("oxycash_a.json");
        replace(&target, "first")?;
        replace(&target, "second")?;
        assert_eq!(std::fs::read_to_string(&target)?, "second");
        assert!(!dir.join("oxycash_a.json.tmp").exists());
        assert!(replace(&dir.join("missing").join("oxycash_b.json"), "x").is_err());
        std::fs::remove_dir_all(&dir)
    }

    #[cfg(unix)]
    #[test]
    fn private_files_keep_restrictive_permissions() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oxycash-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let target = dir.join("oxycash_a.json");
        let temporary = dir.join("oxycash_a.json.tmp");
        std::fs::write(&temporary, "old")?;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o644))?;
        replace(&target, "secret")?;
        assert_eq!(
            std::fs::metadata(&target)?.permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644))?;
        replace(&target, "updated")?;
        assert_eq!(
            std::fs::metadata(&target)?.permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn an_oversized_file_is_refused() -> std::io::Result<()> {
        let path = std::env::temp_dir().join(format!("oxycash-big-{}", std::process::id()));
        std::fs::write(&path, "12345")?;
        assert_eq!(read_at_most(&path, 5)?, b"12345");
        assert!(read_at_most(&path, 4).is_err());
        std::fs::remove_file(&path)
    }
}

//! Encryption of the local data files, tied to the master password.
//! A random key encrypts the files; the configuration keeps it wrapped by the password.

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

#[derive(Clone, Copy)]
enum State {
    Off,
    Locked,
    Open(Key),
}

static STATE: Mutex<State> = Mutex::new(State::Off);

#[derive(Clone, Copy)]
struct RemoteState {
    key: Option<Key>,
    encrypt: bool,
}

static REMOTE_STATE: Mutex<RemoteState> = Mutex::new(RemoteState {
    key: None,
    encrypt: false,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn remote_state() -> MutexGuard<'static, RemoteState> {
    REMOTE_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called at startup, before any data file is touched.
pub fn start(encrypted: bool) {
    let mut state = state();
    if encrypted && matches!(*state, State::Off) {
        *state = State::Locked;
    }
}

/// True while the data cannot be read or written: the password has not been typed yet.
pub fn locked() -> bool {
    matches!(*state(), State::Locked)
}

pub fn enabled() -> bool {
    !matches!(*state(), State::Off)
}

/// `Some` opens the files with this key, `None` turns encryption off.
pub fn set_key(key: Option<Key>) {
    *state() = key.map_or(State::Off, State::Open);
}

pub fn start_remote(encrypted: bool) {
    *remote_state() = RemoteState {
        key: None,
        encrypt: encrypted,
    };
}

pub fn set_remote_key(key: Option<Key>) {
    remote_state().key = key;
}

pub fn set_remote_encrypt(encrypt: bool) {
    remote_state().encrypt = encrypt;
}

pub fn remote_locked() -> bool {
    let state = *remote_state();
    state.encrypt && state.key.is_none()
}

pub fn remote_encrypt() -> bool {
    remote_state().encrypt
}

pub fn is_encrypted(content: &str) -> bool {
    content.starts_with(HEADER)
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

pub fn seal_with_key(key: &Key, text: &str) -> io::Result<String> {
    if text.starts_with(HEADER) {
        return Ok(text.to_string());
    }
    seal(key, text).ok_or_else(|| io::Error::other("cannot encrypt"))
}

pub fn open_with_key(key: &Key, content: String) -> io::Result<String> {
    open(Some(key), content)
}

pub fn convert_with_key(key: &Key, content: String, encrypt: bool) -> io::Result<String> {
    if encrypt {
        if is_encrypted(&content) {
            open_with_key(key, content.clone())?;
            Ok(content)
        } else {
            seal_with_key(key, &content)
        }
    } else {
        open_with_key(key, content)
    }
}

fn seal_remote_with(state: RemoteState, text: &str) -> io::Result<String> {
    if !state.encrypt || text.starts_with(HEADER) {
        return Ok(text.to_string());
    }
    let key = state
        .key
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "locked"))?;
    seal_with_key(&key, text)
}

fn open_remote_with(state: RemoteState, content: String) -> io::Result<String> {
    open(state.key.as_ref(), content)
}

pub fn seal_remote(text: &str) -> io::Result<String> {
    seal_remote_with(*remote_state(), text)
}

pub fn open_remote(content: String) -> io::Result<String> {
    open_remote_with(*remote_state(), content)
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
    let mut file = std::fs::File::create(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

pub fn read(path: &Path) -> io::Result<String> {
    let state = *state();
    let key = match &state {
        State::Open(key) => Some(key),
        _ => None,
    };
    open(key, std::fs::read_to_string(path)?)
}

pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let state = *state();
    match state {
        State::Off => replace(path, text),
        State::Locked => Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked")),
        State::Open(key) => {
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

/// Encrypt, or decrypt, every data file of these folders.
/// A file written with another key is left as it is.
pub fn convert(folders: &[PathBuf], key: &Key, encrypt: bool) -> io::Result<()> {
    for folder in folders {
        for path in data_files(folder, false)? {
            convert_file(&path, key, encrypt)?;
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
    } else if let Ok(text) = open(Some(key), content) {
        replace(path, &text)?;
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

        convert(std::slice::from_ref(&dir), &key, true)?;
        let sealed = std::fs::read_to_string(&data)?;
        assert!(sealed.starts_with(HEADER) && !sealed.contains("rent"));
        assert!(open(Some(&[2; 32]), sealed.clone()).is_err());
        assert!(open(None, sealed.clone()).is_err());
        assert_eq!(open(Some(&key), sealed)?, "rent 1200");
        assert_eq!(std::fs::read_to_string(&other)?, "kept");

        convert(std::slice::from_ref(&dir), &key, false)?;
        assert_eq!(std::fs::read_to_string(&data)?, "rent 1200");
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

    #[test]
    fn remote_encryption_requires_the_open_key() {
        let key = [23; 32];
        let opened = RemoteState {
            key: Some(key),
            encrypt: true,
        };
        let sealed = seal_remote_with(opened, "private").unwrap();
        assert!(is_encrypted(&sealed));
        assert_eq!(open_remote_with(opened, sealed.clone()).unwrap(), "private");

        let locked = RemoteState {
            key: None,
            encrypt: true,
        };
        assert!(seal_remote_with(locked, "private").is_err());
        assert!(open_remote_with(locked, sealed).is_err());

        let plain = RemoteState {
            key: None,
            encrypt: false,
        };
        assert_eq!(seal_remote_with(plain, "private").unwrap(), "private");
        assert_eq!(open_remote_with(plain, "plain".into()).unwrap(), "plain");
    }
}

//! WebDAV passwords and the Dropbox, OneDrive and Google Drive tokens live in the system vault: Windows Credential Manager,
//! Secret Service (KWallet, GNOME Keyring), the macOS Keychain or the Android Keystore.

use std::sync::OnceLock;

use keyring_core::{Entry, Error, Result};

const SERVICE: &str = "io.github.promethyxx.oxycash";

pub const DAV: &str = "webdav";
pub const DAV2: &str = "webdav2";
pub const DROPBOX: &str = "dropbox";
pub const ONEDRIVE: &str = "onedrive";
pub const GOOGLE: &str = "google";

#[cfg(all(not(test), target_os = "windows"))]
fn open_store() -> Result<()> {
    keyring_core::set_default_store(windows_native_keyring_store::Store::new()?);
    Ok(())
}

#[cfg(all(not(test), target_os = "linux"))]
fn open_store() -> Result<()> {
    keyring_core::set_default_store(zbus_secret_service_keyring_store::Store::new()?);
    Ok(())
}

#[cfg(all(not(test), target_os = "macos"))]
fn open_store() -> Result<()> {
    keyring_core::set_default_store(apple_native_keyring_store::keychain::Store::new()?);
    Ok(())
}

#[cfg(all(not(test), target_os = "android"))]
fn open_store() -> Result<()> {
    keyring_core::set_default_store(android_native_keyring_store::Store::new()?);
    Ok(())
}

#[cfg(all(
    not(test),
    not(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "macos",
        target_os = "android"
    ))
))]
fn open_store() -> Result<()> {
    Err(Error::NoDefaultStore)
}

#[cfg(test)]
fn open_store() -> Result<()> {
    keyring_core::set_default_store(keyring_core::mock::Store::new()?);
    Ok(())
}

pub fn sync_account(slug: &str) -> String {
    format!("sync:{slug}")
}

fn entry(account: &str) -> Result<Entry> {
    // Only a success is kept: a vault still locked or starting is tried again
    static STORE: OnceLock<()> = OnceLock::new();
    if STORE.get().is_none() {
        open_store()?;
        let _ = STORE.set(());
    }
    Entry::new(SERVICE, account)
}

pub fn load(account: &str) -> Result<Option<String>> {
    match entry(account)?.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn save(account: &str, password: &str) -> Result<()> {
    if load(account)?.as_deref() == Some(password) {
        return Ok(());
    }
    entry(account)?.set_password(password)
}

pub fn delete(account: &str) -> Result<()> {
    match entry(account)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_deletes() -> Result<()> {
        assert_eq!(load("unit")?, None);
        save("unit", "s3cret")?;
        assert_eq!(load("unit")?.as_deref(), Some("s3cret"));
        delete("unit")?;
        delete("unit")?;
        assert_eq!(load("unit")?, None);
        Ok(())
    }
}

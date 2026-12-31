//! Encryption of the files sent to the cloud, with a passphrase per profile
//! that every device and every member of a shared budget types once.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};

use crate::security::crypt::{Key, argon2_strong};

pub const HEADER: &str = "OXYSYNC1\n";
pub const MIN_LENGTH: usize = 8;
const SALT: usize = 16;
const NONCE: usize = 24;

type Salt = [u8; SALT];

#[derive(Default)]
struct Phrases {
    current: Option<String>,
    /// Replaced during this run, still needed to rewrite what they sealed
    former: Vec<String>,
    /// Reused so that the key is derived only once
    salt: Option<Salt>,
}

static PHRASES: Mutex<BTreeMap<String, Phrases>> = Mutex::new(BTreeMap::new());
static KEYS: Mutex<BTreeMap<(String, Salt), Key>> = Mutex::new(BTreeMap::new());

fn guard<T>(mutex: &'static Mutex<T>) -> MutexGuard<'static, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set(slug: &str, phrase: Option<&str>) {
    let mut all = guard(&PHRASES);
    let entry = all.entry(slug.to_string()).or_default();
    if entry.current.as_deref() == phrase {
        return;
    }
    entry.former.extend(entry.current.take());
    entry.current = phrase.map(str::to_string);
    entry.salt = None;
}

fn key(phrase: &str, salt: Salt) -> Option<Key> {
    let id = (phrase.to_string(), salt);
    if let Some(key) = guard(&KEYS).get(&id) {
        return Some(*key);
    }
    let mut key = [0; 32];
    argon2_strong()
        .hash_password_into(phrase.as_bytes(), &salt, &mut key)
        .ok()?;
    guard(&KEYS).insert(id, key);
    Some(key)
}

/// What is sent: sealed when the profile has a passphrase, else as it is.
pub fn seal(slug: &str, text: &str) -> Option<String> {
    let (phrase, known) = {
        let all = guard(&PHRASES);
        let entry = all.get(slug);
        match entry.and_then(|e| e.current.clone()) {
            Some(phrase) => (phrase, entry.and_then(|e| e.salt)),
            None => return Some(text.to_string()),
        }
    };
    let mut salt = [0; SALT];
    match known {
        Some(known) => salt = known,
        None => getrandom::fill(&mut salt).ok()?,
    }
    let mut nonce = [0; NONCE];
    getrandom::fill(&mut nonce).ok()?;
    let sealed = XChaCha20Poly1305::new(&key(&phrase, salt)?.into())
        .encrypt(&XNonce::from(nonce), text.as_bytes())
        .ok()?;
    if let Some(entry) = guard(&PHRASES).get_mut(slug) {
        entry.salt = Some(salt);
    }
    let data = [salt.as_slice(), &nonce, &sealed].concat();
    Some(format!("{HEADER}{}", STANDARD.encode(data)))
}

fn unseal(phrase: &str, body: &str) -> Option<(String, Salt)> {
    let data = STANDARD.decode(body.trim()).ok()?;
    let (salt, rest) = data.split_first_chunk::<SALT>()?;
    let (nonce, sealed) = rest.split_first_chunk::<NONCE>()?;
    let plain = XChaCha20Poly1305::new(&key(phrase, *salt)?.into())
        .decrypt(&XNonce::from(*nonce), sealed)
        .ok()?;
    Some((String::from_utf8(plain).ok()?, *salt))
}

pub struct Opened {
    pub text: String,
    /// Not in the form it would be sent in now
    pub stale: bool,
}

/// `None` when the passphrase is missing or is another one.
pub fn open(slug: &str, content: &str) -> Option<Opened> {
    let (current, former) = {
        let all = guard(&PHRASES);
        all.get(slug)
            .map_or_else(Default::default, |e| (e.current.clone(), e.former.clone()))
    };
    let Some(body) = content.strip_prefix(HEADER) else {
        return Some(Opened {
            text: content.to_string(),
            stale: current.is_some(),
        });
    };
    if let Some((text, salt)) = current.as_deref().and_then(|p| unseal(p, body)) {
        if let Some(entry) = guard(&PHRASES).get_mut(slug) {
            entry.salt = Some(salt);
        }
        return Some(Opened { text, stale: false });
    }
    former
        .iter()
        .find_map(|p| unseal(p, body))
        .map(|(text, _)| Opened { text, stale: true })
}

/// A sealed file picked by hand, opened with any known passphrase.
pub fn open_any(content: &str) -> Option<String> {
    let body = content.strip_prefix(HEADER)?;
    let phrases: Vec<String> = guard(&PHRASES)
        .values()
        .flat_map(|e| e.current.iter().chain(&e.former).cloned())
        .collect();
    phrases
        .iter()
        .find_map(|p| unseal(p, body))
        .map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(slug: &str, content: &str) -> Option<(String, bool)> {
        open(slug, content).map(|o| (o.text, o.stale))
    }

    #[test]
    fn only_the_passphrase_opens_what_it_sealed() {
        assert_eq!(seal("seal-a", "rent").as_deref(), Some("rent"));
        set("seal-a", Some("first passphrase"));
        let sealed = seal("seal-a", "rent").unwrap_or_default();
        assert!(sealed.starts_with(HEADER) && !sealed.contains("rent"));
        assert_eq!(text("seal-a", &sealed), Some(("rent".into(), false)));
        assert_eq!(text("seal-a", "rent"), Some(("rent".into(), true)));
        assert_eq!(text("seal-b", &sealed), None);
        set("seal-b", Some("other passphrase"));
        assert_eq!(text("seal-b", &sealed), None);
        set("seal-a", Some("second passphrase"));
        assert_eq!(text("seal-a", &sealed), Some(("rent".into(), true)));
        set("seal-a", None);
        assert_eq!(text("seal-a", &sealed), Some(("rent".into(), true)));
        assert_eq!(seal("seal-a", "rent").as_deref(), Some("rent"));
        assert_eq!(open_any(&sealed).as_deref(), Some("rent"));
    }
}

//! Master password of the application. It locks the screen; `crypt` protects the data files.

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};

use crate::crypt;

/// PHC string to keep in the configuration. The parameters travel inside the string,
/// so hashes made with the earlier defaults keep verifying.
pub fn hash(password: &str) -> Option<String> {
    crypt::argon2_strong()
        .hash_password(password.as_bytes())
        .ok()
        .map(|hash| hash.to_string())
}

pub fn verify(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_password_opens() {
        let stored = hash("open sesame").unwrap_or_default();
        assert!(verify("open sesame", &stored));
        assert!(!verify("open sesame ", &stored));
        assert!(!verify("open sesame", "garbage"));
    }
}

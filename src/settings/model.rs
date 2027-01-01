// oxycash-rs - settings/model.rs
use serde::{Deserialize, Serialize};

use crate::model::Tabs;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileEntry {
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub updated: u64,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_to: Option<String>,
}

impl ProfileEntry {
    pub fn tombstone(slug: &str, updated: u64, renamed_to: Option<String>) -> Self {
        Self {
            slug: slug.into(),
            name: String::new(),
            updated,
            deleted: true,
            renamed_to,
        }
    }

    pub fn live(profile: &Profile) -> Self {
        Self {
            slug: profile.slug.clone(),
            name: profile.name.clone(),
            updated: profile.updated,
            deleted: false,
            renamed_to: None,
        }
    }
}

/// A service that can replace WebDAV as the main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Dropbox,
    OneDrive,
    Google,
}

impl Service {
    pub const ALL: [Self; 3] = [Self::Dropbox, Self::OneDrive, Self::Google];

    /// Its name in the vault, and in the mark of a reference copy.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dropbox => crate::security::secrets::DROPBOX,
            Self::OneDrive => crate::security::secrets::ONEDRIVE,
            Self::Google => crate::security::secrets::GOOGLE,
        }
    }
}

/// The account signed in to the main service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub service: Service,
    /// In the vault, unless it refused it
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
}

/// A service this version does not know is left out rather than making the settings unreadable.
fn known_account<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Account>, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(serde_json::from_value(value).ok())
}

// A profile is just a named data slot. DAV credentials are global (in Config).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub slug: String,
    #[serde(default)]
    pub updated: u64,
}

impl Profile {
    pub fn default_profile() -> Self {
        Self {
            name: "Default".into(),
            slug: "default".into(),
            updated: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub removed: Vec<ProfileEntry>,
    #[serde(default = "default_slug")]
    pub active: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default)]
    pub font_scale: i32,
    // Year shown, each one having its own months
    #[serde(default = "default_year")]
    pub year: i16,
    #[serde(default = "default_currency")]
    pub currency: String,
    /// Day of the calendar month on which a budget month opens
    #[serde(default = "default_month_start")]
    pub month_start: u8,
    /// The columns chosen for the statements of each bank
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub import_columns: std::collections::BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub data_dir: String,
    #[serde(default = "default_true")]
    pub backup_local: bool,
    #[serde(default = "default_true")]
    pub backup_webdav: bool,
    // WebDAV1 — global, shared by all profiles
    #[serde(default)]
    pub dav_url: String,
    #[serde(default)]
    pub dav_user: String,
    #[serde(default)]
    pub dav_pass: String,
    // WebDAV2 — optional secondary, global
    #[serde(default)]
    pub dav2_url: String,
    #[serde(default)]
    pub dav2_user: String,
    #[serde(default)]
    pub dav2_pass: String,
    #[serde(default)]
    pub dav2_enabled: bool,
    /// Dropbox, OneDrive or Google Drive, replacing WebDAV1 as the main service
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "known_account"
    )]
    pub cloud: Option<Account>,
    // Where 4.0.3 and earlier left a token the vault refused: read, never written
    #[serde(default, skip_serializing)]
    pub dropbox_token: String,
    #[serde(default, skip_serializing)]
    pub onedrive_token: String,
    #[serde(default, skip_serializing)]
    pub google_token: String,
    // Where the main service keeps `oxycash`, empty for its root
    #[serde(default)]
    pub folder: String,
    #[serde(default = "default_true")]
    pub show_debts: bool,
    #[serde(default = "default_true")]
    pub show_savings: bool,
    #[serde(default = "default_true")]
    pub show_expenses: bool,
    #[serde(default = "default_true", rename = "show_viability")]
    pub show_projection: bool,
    #[serde(default = "default_true")]
    pub show_rebates: bool,
    #[serde(default = "default_true")]
    pub show_categories: bool,
    #[serde(default = "default_true")]
    pub show_charts: bool,
    // How long before its due date a payment is announced
    #[serde(default = "default_reminder_days")]
    pub reminder_days: u32,
    #[serde(default = "default_true")]
    pub notify_enabled: bool,
    // Hour of the day the reminder is shown at
    #[serde(default = "default_reminder_hour")]
    pub reminder_hour: u32,
    /// The password of each protected profile, by slug. Kept on this device only.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub locks: std::collections::BTreeMap<String, ProfileLock>,
    // The password of the whole application in earlier versions, handed to every profile
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub master_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub master_key: String,
    /// Passphrase of each profile whose cloud files are encrypted
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sync_phrases: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileLock {
    /// PHC string of the password
    #[serde(default)]
    pub hash: String,
    /// Key of the encrypted files, wrapped by the password. Empty before the first unlock
    /// of a password set before the files were encrypted.
    #[serde(default)]
    pub key: String,
}

fn default_slug() -> String {
    "default".into()
}

fn default_lang() -> String {
    crate::i18n::AUTO.into()
}

fn default_year() -> i16 {
    crate::model::BASE_YEAR
}

fn default_month_start() -> u8 {
    25
}

fn default_currency() -> String {
    "CHF".into()
}

fn default_true() -> bool {
    true
}

fn default_reminder_days() -> u32 {
    7
}

fn default_reminder_hour() -> u32 {
    9
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profiles: vec![Profile::default_profile()],
            removed: Vec::new(),
            active: "default".into(),
            lang: default_lang(),
            font_scale: 0,
            year: default_year(),
            currency: "CHF".into(),
            month_start: default_month_start(),
            import_columns: Default::default(),
            data_dir: String::new(),
            backup_local: true,
            backup_webdav: true,
            dav_url: String::new(),
            dav_user: String::new(),
            dav_pass: String::new(),
            dav2_url: String::new(),
            dav2_user: String::new(),
            dav2_pass: String::new(),
            dav2_enabled: false,
            cloud: None,
            dropbox_token: String::new(),
            onedrive_token: String::new(),
            google_token: String::new(),
            folder: String::new(),
            show_debts: true,
            show_savings: true,
            show_expenses: true,
            show_projection: true,
            show_rebates: true,
            show_categories: true,
            show_charts: true,
            reminder_days: default_reminder_days(),
            notify_enabled: true,
            reminder_hour: default_reminder_hour(),
            locks: Default::default(),
            master_hash: String::new(),
            master_key: String::new(),
            sync_phrases: Default::default(),
        }
    }
}

impl Config {
    /// Whether the profile asks for a password.
    pub fn has_password(&self, slug: &str) -> bool {
        self.locks.contains_key(slug)
    }

    /// Give every profile the password that used to protect the whole application.
    pub(super) fn share_master_password(&mut self) {
        let lock = ProfileLock {
            hash: std::mem::take(&mut self.master_hash),
            key: std::mem::take(&mut self.master_key),
        };
        if lock == ProfileLock::default() {
            return;
        }
        for profile in &self.profiles {
            self.locks
                .entry(profile.slug.clone())
                .or_insert_with(|| lock.clone());
        }
    }

    /// The tabs shown before they became a setting of each profile.
    pub fn legacy_tabs(&self) -> Tabs {
        Tabs {
            debts: self.show_debts,
            savings: self.show_savings,
            expenses: self.show_expenses,
            projection: self.show_projection,
            rebates: self.show_rebates,
            rates: true,
            categories: self.show_categories,
            charts: self.show_charts,
            exercise: true,
            invoices: false,
            journal: false,
        }
    }
}

pub fn slugify(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    s.trim_matches('_').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_former_master_password_goes_to_every_profile() {
        let mut cfg = Config::default();
        cfg.profiles.push(Profile {
            name: "Ann".into(),
            slug: "ann".into(),
            updated: 0,
        });
        cfg.share_master_password();
        assert!(cfg.locks.is_empty());
        cfg.master_hash = "hash".into();
        cfg.master_key = "key".into();
        cfg.share_master_password();
        assert!(cfg.has_password("default") && cfg.has_password("ann"));
        assert_eq!(cfg.locks["ann"].key, "key");
        assert!(cfg.master_hash.is_empty() && cfg.master_key.is_empty());
    }
}

// oxycash-rs - settings/cloud.rs
use super::Config;
use crate::cloud::drive::Service;
use crate::cloud::remote::Target;

pub const DAV_FOLDER: &str = "oxycash";

/// The name used before 3.0.0, renamed on first use.
pub(super) const OLD_DAV_FOLDER: &str = "oxycash_config";

/// A relative path without empty, `.` or `..` parts.
pub fn clean_folder(input: &str) -> String {
    input
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .collect::<Vec<_>>()
        .join("/")
}

/// The folders a WebDAV address already points into, inside the account.
fn url_folders(url: &str) -> Vec<String> {
    let url = url.trim();
    let url = if url.contains("://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    let Ok(url) = url::Url::parse(&url) else {
        return Vec::new();
    };
    let mut parts: Vec<String> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .map(|part| {
            let pair = format!("k={}", part.replace('+', "%2B").replace('&', "%26"));
            url::form_urlencoded::parse(pair.as_bytes())
                .next()
                .map_or_else(String::new, |(_, value)| value.into_owned())
        })
        .collect();
    // Nextcloud: what precedes the account is not a folder of the user
    if let Some(at) = parts.windows(2).position(|p| p == ["dav", "files"]) {
        parts.drain(..parts.len().min(at + 3));
    }
    parts
}

/// The chosen folder, left empty when the address already leads there.
pub fn folder_within(url: &str, chosen: &str) -> String {
    let folder = clean_folder(chosen);
    let mut parts: Vec<&str> = folder.split('/').collect();
    if matches!(parts.last(), Some(&DAV_FOLDER | &OLD_DAV_FOLDER)) {
        parts.pop();
    }
    let base = url_folders(url);
    let repeated = !parts.is_empty()
        && base.len() >= parts.len()
        && base[base.len() - parts.len()..] == parts[..];
    if repeated { String::new() } else { folder }
}

/// Where the data goes, as shown in the settings. A folder `in_use` is shown as
/// it is, any other as saving it would leave it.
pub fn cloud_path(url: &str, folder: &str, in_use: bool) -> String {
    let folder = if in_use {
        folder.to_string()
    } else {
        folder_within(url, folder)
    };
    let mut parts = url_folders(url);
    parts.push(data_folder(&folder));
    parts.join("/")
}

/// `oxycash` inside the chosen folder.
pub(super) fn data_folder(chosen: &str) -> String {
    let folder = clean_folder(chosen);
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    if matches!(parts.last(), Some(&DAV_FOLDER | &OLD_DAV_FOLDER)) {
        parts.pop();
    }
    parts.push(DAV_FOLDER);
    parts.join("/")
}

/// Where a data folder was before 3.0.0.
pub fn old_folder(folder: &str) -> String {
    folder.strip_suffix(DAV_FOLDER).map_or_else(
        || folder.to_string(),
        |parent| format!("{parent}{OLD_DAV_FOLDER}"),
    )
}

impl Config {
    pub fn has_dav(&self) -> bool {
        !self.dav_url.trim().is_empty()
            && !self.dav_user.trim().is_empty()
            && !self.dav_pass.trim().is_empty()
    }

    pub fn has_dav2(&self) -> bool {
        self.dav2_enabled
            && !self.dav2_url.trim().is_empty()
            && !self.dav2_user.trim().is_empty()
            && !self.dav2_pass.trim().is_empty()
    }

    pub fn has_dropbox(&self) -> bool {
        !self.dropbox_token.is_empty()
    }

    pub fn has_onedrive(&self) -> bool {
        !self.onedrive_token.is_empty()
    }

    pub fn has_google(&self) -> bool {
        !self.google_token.is_empty()
    }

    /// Where a profile is synchronised: the main service first, then WebDAV 2.
    pub fn targets(&self, slug: &str) -> Vec<Target> {
        let mut targets = Vec::new();
        if self.has_dropbox() {
            targets.push(Target::Cloud {
                service: Service::Dropbox,
                token: self.dropbox_token.clone(),
                slug: slug.to_string(),
                folder: data_folder(&self.folder),
            });
        } else if self.has_onedrive() {
            targets.push(Target::Cloud {
                service: Service::OneDrive,
                token: self.onedrive_token.clone(),
                slug: slug.to_string(),
                folder: data_folder(&self.folder),
            });
        } else if self.has_google() {
            targets.push(Target::Cloud {
                service: Service::Google,
                token: self.google_token.clone(),
                slug: slug.to_string(),
                folder: data_folder(&self.folder),
            });
        } else if self.has_dav() {
            targets.push(Target::Dav(self.dav_profile(slug)));
        }
        if self.has_dav2() {
            targets.push(Target::Dav(self.dav2_profile(slug)));
        }
        targets
    }

    /// Build a Profile-shaped struct for dav functions that expect credentials + slug.
    pub fn dav_profile(&self, slug: &str) -> DavProfile {
        DavProfile {
            slug: slug.to_string(),
            folder: data_folder(&self.folder),
            dav_url: self.dav_url.clone(),
            dav_user: self.dav_user.clone(),
            dav_pass: self.dav_pass.clone(),
        }
    }

    pub fn dav2_profile(&self, slug: &str) -> DavProfile {
        DavProfile {
            slug: slug.to_string(),
            folder: DAV_FOLDER.into(),
            dav_url: self.dav2_url.clone(),
            dav_user: self.dav2_user.clone(),
            dav_pass: self.dav2_pass.clone(),
        }
    }
}

/// Lightweight credential+slug bundle used by webdav functions.
/// Replaces the old per-profile DAV fields.
#[derive(Debug, Clone)]
pub struct DavProfile {
    pub slug: String,
    pub folder: String,
    pub dav_url: String,
    pub dav_user: String,
    pub dav_pass: String,
}

impl DavProfile {
    #[allow(dead_code)]
    pub fn has_dav(&self) -> bool {
        !self.dav_url.trim().is_empty()
            && !self.dav_user.trim().is_empty()
            && !self.dav_pass.trim().is_empty()
    }
}

pub fn dav_filename(slug: &str) -> String {
    format!("oxycash_{}.json", slug)
}

pub fn dav_marker_filename(slug: &str) -> String {
    format!("oxycash_{}.sync.json", slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_is_cleaned_and_only_moves_the_main_service() {
        assert_eq!(clean_folder(" /Apps\\ Budget/../x/ "), "Apps/Budget/x");
        let cfg = Config {
            folder: "Budget".into(),
            ..Config::default()
        };
        assert_eq!(cfg.dav_profile("a").folder, "Budget/oxycash");
        assert_eq!(data_folder("x/oxycash_config/"), "x/oxycash");
        assert_eq!(old_folder("x/oxycash"), "x/oxycash_config");
        assert_eq!(cfg.dav2_profile("a").folder, DAV_FOLDER);
        assert_eq!(Config::default().dav_profile("a").folder, DAV_FOLDER);
    }

    #[test]
    fn a_folder_of_the_address_is_not_repeated() {
        let url = "https://x/remote.php/dav/files/me/My%20Money";
        assert_eq!(folder_within(url, "My Money"), "");
        assert_eq!(folder_within(url, "My Money/oxycash_config"), "");
        assert_eq!(folder_within(url, "Other"), "Other");
        assert_eq!(
            folder_within("https://x/remote.php/dav/files/me", "me"),
            "me"
        );
        assert_eq!(cloud_path(url, "My Money", false), "My Money/oxycash");
        assert_eq!(
            cloud_path(url, "My Money", true),
            "My Money/My Money/oxycash"
        );
        assert_eq!(cloud_path("", "", false), "oxycash");
    }
}

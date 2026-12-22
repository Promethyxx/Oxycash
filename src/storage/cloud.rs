use super::profiles::forget_password;
use super::*;

impl Storage {
    pub fn save_dav_config(&mut self, url: &str, user: &str, pw: &str) {
        self.cfg.dav_url = url.to_string();
        self.cfg.dav_user = user.to_string();
        self.cfg.dav_pass = pw.to_string();
        if pw.is_empty() {
            forget_password(&self.cfg, secrets::DAV);
        }
        self.drop_repeated_folder();
        save_config(&self.cfg);
    }

    /// Dropbox, OneDrive and Google Drive do not use the address, so their folder is left alone.
    pub fn drop_repeated_folder(&mut self) {
        if !self.cfg.has_dropbox() && !self.cfg.has_onedrive() && !self.cfg.has_google() {
            self.cfg.folder = folder_within(&self.cfg.dav_url, &self.cfg.folder);
            save_config(&self.cfg);
        }
    }

    pub fn save_dav2_config(&mut self, url: &str, user: &str, pw: &str, enabled: bool) {
        self.cfg.dav2_url = url.to_string();
        self.cfg.dav2_user = user.to_string();
        self.cfg.dav2_pass = pw.to_string();
        if pw.is_empty() {
            forget_password(&self.cfg, secrets::DAV2);
        }
        self.cfg.dav2_enabled = enabled;
        save_config(&self.cfg);
    }

    pub fn save_folder(&mut self, folder: &str) {
        self.cfg.folder = clean_folder(folder);
        save_config(&self.cfg);
    }

    /// An empty token signs out of Dropbox.
    pub fn save_dropbox_token(&mut self, token: &str) {
        if self.cfg.dropbox_token != token {
            self.forget_references();
        }
        self.cfg.dropbox_token = token.to_string();
        if token.is_empty() {
            forget_password(&self.cfg, secrets::DROPBOX);
        }
        save_config(&self.cfg);
    }

    /// An empty token signs out of OneDrive.
    pub fn save_onedrive_token(&mut self, token: &str) {
        if self.cfg.onedrive_token != token {
            self.forget_references();
        }
        self.cfg.onedrive_token = token.to_string();
        if token.is_empty() {
            forget_password(&self.cfg, secrets::ONEDRIVE);
        }
        save_config(&self.cfg);
    }

    /// An empty token signs out of Google Drive.
    pub fn save_google_token(&mut self, token: &str) {
        if self.cfg.google_token != token {
            self.forget_references();
        }
        self.cfg.google_token = token.to_string();
        if token.is_empty() {
            forget_password(&self.cfg, secrets::GOOGLE);
        }
        save_config(&self.cfg);
    }

    /// A sign-in or sign-out may change the account behind a service.
    fn forget_references(&self) {
        for profile in &self.cfg.profiles {
            for doc in years::docs(&self.cfg, &profile.slug) {
                shared::forget_base(&self.cfg, &doc);
            }
        }
    }

    // ── Load ──────────────────────────────────────────────────────────────────
}

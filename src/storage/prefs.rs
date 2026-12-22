use super::*;

impl Storage {
    pub fn set_currency(&mut self, cur: &str) {
        self.cfg.currency = if cur.trim().is_empty() {
            "CHF".into()
        } else {
            cur.trim().into()
        };
        save_config(&self.cfg);
    }

    /// Anything else than a day of a month is ignored.
    pub fn set_month_start(&mut self, text: &str) {
        if let Ok(day @ 1..=31) = text.trim().parse::<u8>() {
            self.cfg.month_start = day;
            save_config(&self.cfg);
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn remember_columns(&mut self, bank: String, columns: serde_json::Value) {
        self.cfg.import_columns.insert(bank, columns);
        save_config(&self.cfg);
    }

    pub fn set_lang(&mut self, lang: &str) {
        self.cfg.lang = lang.to_string();
        save_config(&self.cfg);
    }

    pub fn set_data_dir(&mut self, path: &str) {
        let from = base_dir(&self.cfg);
        let mut next = self.cfg.clone();
        next.data_dir = path.trim().to_string();
        let slugs: Vec<String> = next.profiles.iter().map(|p| p.slug.clone()).collect();
        if let Err(e) = copy_data_files(&slugs, &from, &base_dir(&next)) {
            log_dav(&self.cfg, &format!("data folder: {e}"));
            return;
        }
        self.cfg = next;
        save_config(&self.cfg);
        self.load();
    }

    pub fn set_backup_local(&mut self, val: bool) {
        self.cfg.backup_local = val;
        save_config(&self.cfg);
    }
    pub fn set_backup_webdav(&mut self, val: bool) {
        self.cfg.backup_webdav = val;
        save_config(&self.cfg);
    }

    pub fn data_dir_display(&self) -> String {
        if self.cfg.data_dir.trim().is_empty() {
            base_dir(&self.cfg).to_string_lossy().to_string()
        } else {
            self.cfg.data_dir.clone()
        }
    }

    pub fn backup_dir_display(&self) -> String {
        backup_dir(&self.cfg).to_string_lossy().to_string()
    }
}

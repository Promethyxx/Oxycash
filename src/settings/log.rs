//! The journal of the exchanges and of what could not be done.
use super::{Config, base_dir};

const MAX_LOG_BYTES: u64 = 1024 * 1024;

pub fn log_dav(cfg: &Config, msg: &str) {
    let path = base_dir(cfg).join("dav.log");
    let ts = jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string();
    let line = format!("[{}] {}\n", ts, msg);
    let _ = std::fs::create_dir_all(base_dir(cfg));
    // One rotation keeps the log from growing forever
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut f) = options.open(&path) {
        // A log written by an earlier version may be readable by others
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}

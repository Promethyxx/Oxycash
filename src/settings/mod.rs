// oxycash-rs - settings/mod.rs

mod backup;
mod cloud;
mod log;
mod model;
mod paths;
mod store;

pub use backup::{backup_local, excess_backups, local_backups};
pub use cloud::{
    DavProfile, clean_folder, cloud_path, data_folder, dav_filename, dav_marker_filename,
    folder_within, old_folder,
};
pub use log::log_dav;
pub use model::{Account, Config, Profile, ProfileEntry, ProfileLock, Service, slugify};
#[cfg(target_os = "android")]
pub use paths::set_android_data_dir;
pub use paths::{app_dir, backup_dir, base_dir, default_conf_file};
pub use store::{keep_unreadable, load_config, save_config, save_lock, vault_refused};

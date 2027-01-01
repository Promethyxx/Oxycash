pub mod drive;
pub mod dropbox;
pub mod google;
pub mod merge;
pub mod nextcloud;
pub mod oauth;
pub mod onedrive;
pub mod remote;
#[cfg(test)]
pub mod test_dav;
pub mod webdav;

/// A folder never holds that many pages: a server that keeps announcing one more is broken.
const MAX_PAGES: usize = if cfg!(test) { 3 } else { 1000 };
const TOO_MANY_PAGES: &str = "too many pages";

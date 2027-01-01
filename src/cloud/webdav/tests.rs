use super::*;
use crate::cloud::webdav::backup::listed_names;
#[cfg(unix)]
use crate::settings::base_dir;

#[test]
fn file_names_are_read_from_a_listing() {
    let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">
        <d:response><d:href>/dav/oxycash/backup/</d:href></d:response>
        <d:response><d:href>/dav/oxycash/backup/oxycash_ren%C3%A9_a.json</d:href></d:response>
        <D:response><D:href>https://c.example.com/b.json</D:href></D:response>
    </d:multistatus>"#;
    assert_eq!(listed_names(xml), ["oxycash_rené_a.json", "b.json"]);
}

#[test]
fn nested_folders_are_listed_outermost_first_and_encoded() {
    let dp = DavProfile {
        slug: "a".into(),
        folder: "Apps/My budget#1".into(),
        dav_url: "cloud.example.com/dav".into(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
    };
    assert_eq!(
        folder_urls(&dp),
        [
            "https://cloud.example.com/dav/Apps/",
            "https://cloud.example.com/dav/Apps/My%20budget%231/",
        ]
    );
}

#[test]
fn an_oversized_body_is_refused_not_truncated() {
    assert!(read_limited("abcd".as_bytes(), 4).is_ok_and(|text| text == "abcd"));
    assert!(read_limited("abcde".as_bytes(), 4).is_err());
}

#[cfg(unix)]
#[test]
fn the_log_is_private() -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("oxycash-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        ..Config::default()
    };
    log_dav(&cfg, "first");
    let path = base_dir(&cfg).join("dav.log");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    log_dav(&cfg, "second");
    assert_eq!(
        std::fs::metadata(&path)?.permissions().mode() & 0o777,
        0o600
    );
    std::fs::remove_dir_all(&dir)
}

#[test]
fn plain_http_is_refused_even_on_the_local_machine() {
    assert!(unencrypted("http://127.0.0.1:8080/dav", false));
    assert!(unencrypted("http://localhost/dav", false));
    assert!(same_origin("https://x.org/a", "https://x.org:443/b"));
    assert!(!same_origin("https://x.org/a", "https://x.org.evil.net/a"));
    assert!(!same_origin("https://x.org/a", "http://x.org/a"));
    assert!(plain_http("http://cloud.example.com/dav"));
    assert!(plain_http(" HTTP://192.168.1.2/dav"));
    assert!(!plain_http("http://127.0.0.1:8080/dav"));
    assert!(!plain_http("http://localhost/dav"));
    assert!(!plain_http("https://cloud.example.com/dav"));
    assert!(!plain_http("cloud.example.com/dav"));
}

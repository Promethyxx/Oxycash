use super::*;
use crate::cloud::drive::Service;

#[test]
fn dropbox_replaces_the_main_webdav_but_not_the_second() {
    let mut cfg = Config {
        dav_url: "https://a".into(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
        dav2_url: "https://b".into(),
        dav2_user: "u".into(),
        dav2_pass: "p".into(),
        dav2_enabled: true,
        ..Config::default()
    };
    assert!(matches!(
        cfg.targets("x")[..],
        [Target::Dav(_), Target::Dav(_)]
    ));
    cfg.dropbox_token = "t".into();
    assert!(matches!(
        cfg.targets("x")[..],
        [
            Target::Cloud {
                service: Service::Dropbox,
                ..
            },
            Target::Dav(_)
        ]
    ));
    assert!(Config::default().targets("x").is_empty());
}

#[test]
fn onedrive_replaces_the_main_webdav_unless_dropbox_is_set() {
    let mut cfg = Config {
        dav_url: "https://a".into(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
        onedrive_token: "t".into(),
        ..Config::default()
    };
    assert!(matches!(
        cfg.targets("x")[..],
        [Target::Cloud {
            service: Service::OneDrive,
            ..
        }]
    ));
    cfg.dropbox_token = "t".into();
    assert!(matches!(
        cfg.targets("x")[..],
        [Target::Cloud {
            service: Service::Dropbox,
            ..
        }]
    ));
}

#[test]
fn google_comes_after_onedrive_and_replaces_the_main_webdav() {
    let mut cfg = Config {
        dav_url: "https://a".into(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
        google_token: "t".into(),
        ..Config::default()
    };
    assert!(matches!(
        cfg.targets("x")[..],
        [Target::Cloud {
            service: Service::Google,
            ..
        }]
    ));
    cfg.onedrive_token = "t".into();
    assert!(matches!(
        cfg.targets("x")[..],
        [Target::Cloud {
            service: Service::OneDrive,
            ..
        }]
    ));
}

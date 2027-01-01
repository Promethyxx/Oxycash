use super::*;
use crate::settings::{Account, Service};

fn account(service: Service) -> Option<Account> {
    Some(Account {
        service,
        token: "t".into(),
    })
}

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
    cfg.cloud = account(Service::Dropbox);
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
fn each_service_replaces_the_main_webdav() {
    let mut cfg = Config {
        dav_url: "https://a".into(),
        dav_user: "u".into(),
        dav_pass: "p".into(),
        ..Config::default()
    };
    for wanted in Service::ALL {
        cfg.cloud = account(wanted);
        assert!(matches!(
            cfg.targets("x")[..],
            [Target::Cloud { service, .. }] if service == wanted
        ));
    }
    // A token the vault could not give back leaves the WebDAV address in use
    cfg.cloud = cfg.cloud.map(|a| Account {
        token: String::new(),
        ..a
    });
    assert!(matches!(cfg.targets("x")[..], [Target::Dav(_)]));
}

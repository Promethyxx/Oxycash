//! Linux and macOS: notifications are only shown while the app runs.

use crate::reminders::{Message, Snapshot};
use std::path::Path;

pub fn schedule(_dir: &Path, _snapshot: &Snapshot) {}

pub fn show(message: &Message, _tag: Option<&str>) {
    let (title, body) = (message.title.clone(), message.body.clone());
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .appname("Oxycash")
            .summary(&title)
            .body(&body)
            .show();
        if let Err(e) = shown {
            eprintln!("notification: {e}");
        }
    });
}

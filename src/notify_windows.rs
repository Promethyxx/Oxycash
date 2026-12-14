//! Windows: toasts are handed to the system ahead of time, so they show with the app closed.

use crate::reminders::{Message, Snapshot};
use jiff::Span;
use std::path::Path;
use windows::ApplicationModel::Package;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::DateTime;
use windows::UI::Notifications::{
    ScheduledToastNotification, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::HSTRING;

const APP_ID: &str = "io.github.promethyxx.Oxycash";
const HORIZON_DAYS: i64 = 30;
const FILETIME_EPOCH_OFFSET_SECS: i64 = 11_644_473_600;
const TICKS_PER_SEC: i64 = 10_000_000;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

pub fn schedule(_dir: &Path, snapshot: &Snapshot) {
    report(reschedule(snapshot));
}

/// A tagged toast is skipped when the scheduled one is already in the action center.
pub fn show(message: &Message, tag: Option<&str>) {
    if tag.is_some_and(|tag| in_action_center(tag).unwrap_or(false)) {
        return;
    }
    report(toast(message, tag));
}

fn report(outcome: Outcome<()>) {
    if let Err(e) = outcome {
        eprintln!("notifications: {e}");
    }
}

fn is_packaged() -> bool {
    Package::Current().is_ok()
}

fn notifier() -> Outcome<ToastNotifier> {
    if is_packaged() {
        return Ok(ToastNotificationManager::CreateToastNotifier()?);
    }
    let key = windows_registry::CURRENT_USER
        .create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
    key.set_string("DisplayName", "Oxycash")?;
    // SAFETY: the pointer comes from an HSTRING that lives until the call returns.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID))? };
    Ok(ToastNotificationManager::CreateToastNotifierWithId(
        &HSTRING::from(APP_ID),
    )?)
}

fn in_action_center(tag: &str) -> Outcome<bool> {
    let history = ToastNotificationManager::History()?;
    let toasts = if is_packaged() {
        history.GetHistory()?
    } else {
        history.GetHistoryWithId(&HSTRING::from(APP_ID))?
    };
    for index in 0..toasts.Size()? {
        if toasts.GetAt(index)?.Tag()? == tag {
            return Ok(true);
        }
    }
    Ok(false)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn toast_xml(message: &Message) -> Outcome<XmlDocument> {
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape(&message.title),
        escape(&message.body)
    )))?;
    Ok(xml)
}

fn toast(message: &Message, tag: Option<&str>) -> Outcome<()> {
    let toast = ToastNotification::CreateToastNotification(&toast_xml(message)?)?;
    if let Some(tag) = tag {
        toast.SetTag(&HSTRING::from(tag))?;
    }
    notifier()?.Show(&toast)?;
    Ok(())
}

fn reschedule(snapshot: &Snapshot) -> Outcome<()> {
    let notifier = notifier()?;
    let pending = notifier.GetScheduledToastNotifications()?;
    for index in 0..pending.Size()? {
        notifier.RemoveFromSchedule(&pending.GetAt(index)?)?;
    }
    if !snapshot.enabled {
        return Ok(());
    }
    let now = jiff::ZonedDateTime::now();
    let hour = i8::try_from(snapshot.hour)?;
    for offset in 0..HORIZON_DAYS {
        let date = now.date().checked_add(Span::new().days(offset))?;
        if offset == 0 && now.hour() >= hour {
            continue;
        }
        let Some(message) = snapshot.message(date) else {
            continue;
        };
        let at = date
            .at(hour, 0, 0, 0)
            .to_zoned_datetime(now.time_zone().clone())?
            .timestamp()
            .as_second();
        let delivery = DateTime {
            universal_time: (at + FILETIME_EPOCH_OFFSET_SECS) * TICKS_PER_SEC,
        };
        let toast = ScheduledToastNotification::CreateScheduledToastNotification(
            &toast_xml(&message)?,
            delivery,
        )?;
        toast.SetTag(&HSTRING::from(date.to_string()))?;
        notifier.AddToSchedule(&toast)?;
    }
    Ok(())
}

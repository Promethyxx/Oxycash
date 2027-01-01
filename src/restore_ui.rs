// The summary of what an exported workbook would change, before it replaces the data.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, Global, ModelRc, VecModel};

use crate::files::workbook_read::{self, Error};
use crate::i18n::tr;
use crate::model::AppData;
use crate::state::{AppState, lock};
use crate::ui_helpers::show_toast;
use crate::{AppWindow, Restore, RestoreRow};

/// The data read, and the profile and year it was compared to
struct Pending {
    data: AppData,
    slug: String,
    year: i16,
}

fn open(window: &AppWindow, state: &AppState) -> Option<Pending> {
    let cfg = &state.storage.cfg;
    let lang = &cfg.lang;
    let path = rfd::FileDialog::new()
        .add_filter("XLSX", &["xlsx"])
        .pick_file()?;
    let book = crate::security::crypt::read_bounded(&path)
        .map_err(|_| Error::Unreadable)
        .and_then(|bytes| workbook_read::read(&bytes));
    let read = book.and_then(|book| Ok((workbook_read::apply(&book)?, book)));
    let (data, book) = match read {
        Ok(read) => read,
        Err(Error::Unreadable) => {
            show_toast(window, &tr(lang, "imp_unreadable"));
            return None;
        }
        Err(Error::Cell { sheet, row }) => {
            show_toast(window, &format!("{}: {sheet} {row}", tr(lang, "wb_bad")));
            return None;
        }
    };
    if book.meta.year != cfg.year {
        let text = format!("{}: {}", tr(lang, "wb_other_year"), book.meta.year);
        show_toast(window, &text);
        return None;
    }
    let rows: Vec<RestoreRow> = workbook_read::changes(&state.storage.data, &data, &book)
        .into_iter()
        .map(|change| RestoreRow {
            sheet: change.sheet.into(),
            added: change.added as i32,
            changed: change.changed as i32,
            removed: change.removed as i32,
        })
        .collect();
    let global = Restore::get(window);
    let title = format!("{} · {}", state.storage.active_profile().name, cfg.year);
    global.set_title(title.into());
    global.set_rows(ModelRc::new(VecModel::from(rows)));
    global.set_open(true);
    Some(Pending {
        data,
        slug: cfg.active.clone(),
        year: cfg.year,
    })
}

fn run(window: &AppWindow, state: &mut AppState, pending: &Pending) {
    let lang = state.storage.cfg.lang.clone();
    let cfg = &state.storage.cfg;
    if cfg.active != pending.slug
        || cfg.year != pending.year
        || !state.storage.restore(&pending.data)
    {
        show_toast(window, &tr(&lang, "t_error"));
        return;
    }
    for section in 0..4 {
        state.collapse_lines(section);
    }
    state.ensure_expanded();
    show_toast(window, &tr(&lang, "t_import_ok"));
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let global = Restore::get(window);
    let pending = Rc::new(RefCell::new(None));
    {
        let (state, pending, weak) = (state.clone(), pending.clone(), window.as_weak());
        global.on_pick(move || {
            let Some(w) = weak.upgrade() else { return };
            let st = lock(&state);
            if !st.storage.syncing {
                *pending.borrow_mut() = open(&w, &st);
            }
        });
    }
    {
        let (state, pending, weak) = (state.clone(), pending.clone(), window.as_weak());
        global.on_run(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            if st.storage.syncing {
                return;
            }
            if let Some(pending) = pending.borrow_mut().take() {
                run(&w, &mut st, &pending);
            }
            drop(st);
            crate::callbacks::sync::refresh(&w, &state, None);
            Restore::get(&w).set_open(false);
        });
    }
    {
        let weak = window.as_weak();
        global.on_cancel(move || {
            let Some(w) = weak.upgrade() else { return };
            *pending.borrow_mut() = None;
            Restore::get(&w).set_open(false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Line;
    use crate::ui_tests::App;

    #[test]
    fn a_workbook_replaces_only_the_profile_and_year_it_was_compared_to()
    -> Result<(), Box<dyn std::error::Error>> {
        let app = App::start()?;
        let mut st = lock(&app.state);
        let mut data = st.storage.data.clone();
        let month = data.months.entry("JAN".into()).or_default();
        month.fixed.push(Line::new("Rent"));
        let mut pending = Pending {
            data,
            slug: "other".into(),
            year: st.storage.cfg.year,
        };
        let rent = |st: &AppState| {
            let january = st.storage.data.months.get("JAN");
            january.is_some_and(|m| m.fixed.iter().any(|l| l.name == "Rent"))
        };
        run(&app.window, &mut st, &pending);
        assert!(!rent(&st));
        pending.slug = st.storage.cfg.active.clone();
        run(&app.window, &mut st, &pending);
        assert!(rent(&st));
        drop(st);
        let global = Restore::get(&app.window);
        global.invoke_run();
        global.invoke_cancel();
        assert!(!global.get_open());
        Ok(())
    }
}

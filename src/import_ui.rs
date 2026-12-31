// The preview of a bank statement, where the columns and the operations are chosen.
use crate::model::Section;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, Global, ModelRc, SharedString, VecModel};

use crate::files::import::{self, Columns, Operation, Outcome, Statement, Table};
use crate::i18n::tr;
use crate::state::{AppState, lock};
use crate::ui_helpers::show_toast;
use crate::{AppWindow, Import, ImportRow};

#[derive(Default)]
struct Pending {
    table: Option<Table>,
    columns: Columns,
    operations: Vec<Operation>,
    chosen: Vec<bool>,
    locked: Vec<bool>,
    details: Vec<String>,
}

fn month_name(lang: &str, key: &str) -> String {
    let key = match key {
        "MAI" => "mai".to_string(),
        other => other.to_lowercase(),
    };
    tr(lang, &key)
}

fn detail(lang: &str, outcome: &Outcome) -> String {
    match outcome {
        Outcome::Duplicate => tr(lang, "imp_dup"),
        Outcome::OtherYear => tr(lang, "imp_year"),
        Outcome::Pays { month, line } => {
            format!(
                "{} · {} {line}",
                month_name(lang, month),
                tr(lang, "imp_pays")
            )
        }
        Outcome::Adds { month, section } => {
            let section = if *section == Section::Income {
                "sec_income"
            } else {
                "sec_variable"
            };
            format!("{} · {}", month_name(lang, month), tr(lang, section))
        }
    }
}

/// Say what each operation would do, and tick those that would change something.
fn plan(pending: &mut Pending, state: &AppState) {
    let cfg = &state.storage.cfg;
    let mut trial = state.storage.data.clone();
    let outcomes = import::apply(
        &mut trial,
        &pending.operations,
        None,
        cfg.month_start,
        cfg.year,
    );
    pending.locked = outcomes
        .iter()
        .map(|o| matches!(o, Outcome::Duplicate | Outcome::OtherYear))
        .collect();
    pending.chosen = pending.locked.iter().map(|locked| !locked).collect();
    pending.details = outcomes.iter().map(|o| detail(&cfg.lang, o)).collect();
}

fn show(window: &AppWindow, pending: &Pending) {
    let global = Import::get(window);
    let rows: Vec<ImportRow> = pending
        .operations
        .iter()
        .zip(&pending.chosen)
        .zip(&pending.locked)
        .zip(&pending.details)
        .map(|(((op, chosen), locked), detail)| ImportRow {
            label: format!("{}  {}", op.date.strftime("%d.%m.%Y"), op.label).into(),
            detail: detail.into(),
            amount: format!("{:.2}", op.amount.to_f64()).into(),
            selected: *chosen,
            locked: *locked,
        })
        .collect();
    global.set_selected(pending.chosen.iter().filter(|c| **c).count() as i32);
    global.set_rows(ModelRc::new(VecModel::from(rows)));
    global.set_needs_columns(pending.table.is_some());
    if let Some(table) = &pending.table {
        let headers: Vec<SharedString> = std::iter::once("—".into())
            .chain(table.headers.iter().map(SharedString::from))
            .collect();
        global.set_headers(ModelRc::new(VecModel::from(headers)));
        // The first choice of each list is "no column"
        let at = |column: Option<usize>| column.map_or(0, |i| i as i32 + 1);
        global.set_date(at(pending.columns.date));
        global.set_label(at(pending.columns.label));
        global.set_amount(at(pending.columns.amount));
        global.set_debit(at(pending.columns.debit));
        global.set_credit(at(pending.columns.credit));
    }
}

fn open(window: &AppWindow, state: &AppState, pending: &mut Pending) {
    let lang = &state.storage.cfg.lang;
    let Some(path) = rfd::FileDialog::new()
        .add_filter(
            "camt.053, OFX, CSV, XLSX",
            &["xml", "ofx", "qfx", "csv", "txt", "xlsx", "xlsm"],
        )
        .pick_file()
    else {
        return;
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let statement = crate::security::crypt::read_bounded(&path)
        .ok()
        .and_then(|bytes| import::read(&name, &bytes));
    *pending = Pending::default();
    match statement {
        Some(Statement::Operations(list)) => pending.operations = list,
        Some(Statement::Table(table)) => {
            pending.columns = state
                .storage
                .cfg
                .import_columns
                .get(&import::signature(&table))
                .and_then(|saved| serde_json::from_value(saved.clone()).ok())
                .unwrap_or_else(|| import::guess(&table));
            pending.operations = import::operations(&table, &pending.columns);
            pending.table = Some(table);
        }
        None => {
            show_toast(window, &tr(lang, "imp_unreadable"));
            return;
        }
    }
    plan(pending, state);
    show(window, pending);
    Import::get(window).set_open(true);
}

fn run(window: &AppWindow, state: &mut AppState, pending: &Pending) {
    let (month_start, year) = (state.storage.cfg.month_start, state.storage.cfg.year);
    let done = import::apply(
        &mut state.storage.data,
        &pending.operations,
        Some(&pending.chosen),
        month_start,
        year,
    )
    .iter()
    .filter(|o| matches!(o, Outcome::Pays { .. } | Outcome::Adds { .. }))
    .count();
    if let Some(table) = &pending.table
        && let Ok(columns) = serde_json::to_value(&pending.columns)
    {
        state
            .storage
            .remember_columns(import::signature(table), columns);
    }
    for section in 0..4 {
        state.collapse_lines(section);
    }
    state.ensure_expanded();
    state.storage.save();
    crate::cloud::sync::push_data(window, state);
    let lang = state.storage.cfg.lang.clone();
    show_toast(window, &format!("{}: {done}", tr(&lang, "imp_done")));
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let global = Import::get(window);
    global.set_available(true);
    let pending = Rc::new(RefCell::new(Pending::default()));
    {
        let (state, pending, weak) = (state.clone(), pending.clone(), window.as_weak());
        global.on_pick(move || {
            let Some(w) = weak.upgrade() else { return };
            let st = lock(&state);
            if !st.storage.syncing {
                open(&w, &st, &mut pending.borrow_mut());
            }
        });
    }
    {
        let (pending, weak) = (pending.clone(), window.as_weak());
        global.on_toggle(move |index| {
            let Some(w) = weak.upgrade() else { return };
            let mut pending = pending.borrow_mut();
            if let Ok(i) = usize::try_from(index)
                && let Some(chosen) = pending.chosen.get_mut(i)
            {
                *chosen = !*chosen;
            }
            show(&w, &pending);
        });
    }
    {
        let (state, pending, weak) = (state.clone(), pending.clone(), window.as_weak());
        global.on_set_column(move |field, choice| {
            let Some(w) = weak.upgrade() else { return };
            let mut pending = pending.borrow_mut();
            let column = usize::try_from(choice - 1).ok();
            match field {
                0 => pending.columns.date = column,
                1 => pending.columns.label = column,
                2 => pending.columns.amount = column,
                3 => pending.columns.debit = column,
                _ => pending.columns.credit = column,
            }
            if let Some(table) = &pending.table {
                pending.operations = import::operations(table, &pending.columns);
            }
            plan(&mut pending, &lock(&state));
            show(&w, &pending);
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
            run(&w, &mut st, &pending.borrow());
            *pending.borrow_mut() = Pending::default();
            Import::get(&w).set_open(false);
        });
    }
    {
        let weak = window.as_weak();
        global.on_cancel(move || {
            let Some(w) = weak.upgrade() else { return };
            *pending.borrow_mut() = Pending::default();
            Import::get(&w).set_open(false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_tests::App;

    #[test]
    fn chosen_operations_are_added_once() -> Result<(), Box<dyn std::error::Error>> {
        let app = App::start()?;
        let csv = b"Date;Description;Amount\n05.03.2026;Shop;-20.00\n06.04.2026;Pay;100.00\n";
        let Some(Statement::Table(table)) = import::read("bank.csv", csv) else {
            return Err("not read as a table".into());
        };
        let columns = import::guess(&table);
        let mut pending = Pending {
            operations: import::operations(&table, &columns),
            columns,
            table: Some(table),
            ..Pending::default()
        };
        let mut st = lock(&app.state);
        plan(&mut pending, &st);
        show(&app.window, &pending);
        let global = Import::get(&app.window);
        assert_eq!(global.get_selected(), 2);

        run(&app.window, &mut st, &pending);
        let mut spent = st.storage.data.months.values().flat_map(|m| &m.variables);
        assert!(spent.any(|l| l.name.contains("Shop")));
        assert_eq!(st.storage.cfg.import_columns.len(), 1);

        plan(&mut pending, &st);
        assert!(pending.chosen.iter().all(|chosen| !chosen));
        drop(st);
        global.invoke_toggle(0);
        global.invoke_set_column(0, 1);
        global.invoke_run();
        global.invoke_cancel();
        assert!(!global.get_open());
        Ok(())
    }
}

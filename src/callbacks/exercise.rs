use slint::{ComponentHandle, Global};

use crate::accounting::annual_report;
use crate::accounting::members;
use crate::accounting::qr_bill::{self, Bill, Problem};
use crate::callbacks::settings::save_file;
use crate::i18n::tr;
use crate::model::{MONTHS, Member};
use crate::money;
use crate::push::push_exercise;
use crate::state::{AppState, Shared, lock};
use crate::ui_helpers::show_toast;
use crate::{AppWindow, Exercise, Members};

pub fn register(window: &AppWindow, state: &Shared) {
    let view = Exercise::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_set_start_month(move |month| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            // Moving the start would redraw what has been closed
            if !st.storage.data.books.closed.is_empty() {
                return;
            }
            st.storage.data.books.fiscal_start = u8::try_from(month.clamp(1, 12)).unwrap_or(1);
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_set_opening(move |bank, cash| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            let exercise = shown_exercise(&st);
            let books = &mut st.storage.data.books;
            if books.closed_on(exercise).is_some() {
                return;
            }
            books.opening_exercise = exercise;
            books.opening_bank = money::parse(&bank).unwrap_or_default();
            books.opening_cash = money::parse(&cash).unwrap_or_default();
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_toggle_closed(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            let exercise = shown_exercise(&st);
            let today = jiff::ZonedDateTime::now().date().to_string();
            let books = &mut st.storage.data.books;
            if books.closed_on(exercise).is_some() {
                books.reopen(exercise, &today);
            } else {
                books.close(exercise, today);
            }
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_export_report(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let st = lock(&state);
            let exercise = shown_exercise(&st);
            let lang = st.storage.cfg.lang.clone();
            let profile = st.storage.active_profile();
            let file = format!("Oxycash_{}_{exercise}.pdf", profile.slug);
            let bytes = annual_report::build(
                &st.storage.data,
                &lang,
                &profile.name,
                st.storage.cfg.year,
                exercise,
            );
            drop(st);
            match bytes {
                Ok(bytes) => save_file(&w, &lang, &file, "pdf", &bytes),
                Err(e) => show_toast(&w, &format!("{}: {e}", tr(&lang, "t_error"))),
            }
        });
    }
    register_members(window, state);
}

fn register_members(window: &AppWindow, state: &Shared) {
    let view = Members::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_add(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            st.storage.data.members.push(Member {
                country: "CH".to_string(),
                ..Member::default()
            });
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_delete(move |index| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            let members = &mut st.storage.data.members;
            if let Ok(index) = usize::try_from(index)
                && index < members.len()
            {
                members.remove(index);
                st.storage.save();
                push_exercise(&w, &st);
            }
        });
    }
    {
        let state = state.clone();
        // The list is not pushed back, so that the next field keeps the focus
        view.on_edit(move |index, field, value| {
            let mut st = lock(&state);
            let member = usize::try_from(index)
                .ok()
                .and_then(|i| st.storage.data.members.get_mut(i));
            if let Some(member) = member {
                let before = member.clone();
                member.set(&field, &value);
                if *member != before {
                    st.storage.save();
                }
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_create_fees(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            let exercise = shown_exercise(&st);
            let label = format!(
                "{} {}",
                tr(&st.storage.cfg.lang, "ex_fee_label"),
                st.storage.data.books.exercise_label(exercise)
            );
            let today = jiff::ZonedDateTime::now().date();
            if members::create_fees(&mut st.storage.data, exercise, &label, today) > 0 {
                st.storage.save();
                push_exercise(&w, &st);
            }
        });
    }
    {
        let state = state.clone();
        view.on_edit_payee(move |field, value| {
            let mut st = lock(&state);
            let books = &mut st.storage.data.books;
            let before = books.clone();
            if field == "iban" {
                books.iban = qr_bill::compact(&value);
            } else {
                if books.payee.country.is_empty() {
                    books.payee.country = "CH".to_string();
                }
                books.payee.set(&field, &value);
            }
            if *books != before {
                st.storage.save();
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_qr_bill(move |id| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let st = lock(&state);
            let lang = st.storage.cfg.lang.clone();
            let result = bill_of(&st, &id);
            drop(st);
            match result {
                Ok((file, bytes)) => save_file(&w, &lang, &file, "pdf", &bytes),
                Err(problem) => show_toast(&w, &tr(&lang, problem)),
            }
        });
    }
}

/// The file of the QR-bill of an invoice, or the key of what is missing for it.
fn bill_of(state: &AppState, id: &str) -> Result<(String, Vec<u8>), &'static str> {
    let data = &state.storage.data;
    let (debt, left) = members::open_invoices(data)
        .into_iter()
        .find(|(d, _)| d.id == id)
        .ok_or("ex_qr_amount")?;
    let debtor = members::client_of(&data.members, debt).ok_or("ex_qr_address")?;
    let today = jiff::ZonedDateTime::now().date().to_string();
    let bill = Bill {
        iban: &data.books.iban,
        creditor: &data.books.payee,
        debtor,
        amount: left,
        currency: &state.storage.cfg.currency,
        invoice: &debt.id,
        message: &debt.rep,
        date: &today,
        due: &debt.date,
    };
    bill.check().map_err(|problem| match problem {
        Problem::Iban => "ex_qr_iban",
        Problem::Currency => "ex_qr_currency",
        Problem::Address => "ex_qr_address",
        Problem::Amount => "ex_qr_amount",
    })?;
    let name: String = debtor
        .name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let bytes = qr_bill::document(&bill, &state.storage.cfg.lang).map_err(|_| "t_error")?;
    Ok((format!("QR_{name}_{today}.pdf"), bytes))
}

fn shown_exercise(state: &AppState) -> i16 {
    let month = MONTHS
        .iter()
        .position(|&m| m == state.current_month)
        .unwrap_or(0);
    state
        .storage
        .data
        .books
        .exercise_of(state.storage.cfg.year, month)
}

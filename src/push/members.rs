use slint::{Global, ModelRc, VecModel};

use crate::accounting::members::{fee_of, open_invoices};
use crate::compute::debt_stats;
use crate::model::fmt;
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, InvoiceRow, MemberRow, Members};

pub fn push_members(window: &AppWindow, state: &AppState, exercise: i16) {
    let data = &state.storage.data;
    let rows: Vec<MemberRow> = data
        .members
        .iter()
        .map(|m| MemberRow {
            name: m.name.as_str().into(),
            street: m.street.as_str().into(),
            number: m.number.as_str().into(),
            zip: m.zip.as_str().into(),
            city: m.city.as_str().into(),
            country: m.country.as_str().into(),
            fee: if m.fee.is_zero() {
                "".into()
            } else {
                fmt(m.fee).into()
            },
            // 0 not invoiced, 1 waiting, 2 paid
            state: fee_of(&data.debts, &m.id, exercise).map_or(0, |debt| {
                let paid = debt_stats(data, &debt.id).paid;
                if paid > Money::ZERO && paid >= debt.balance {
                    2
                } else {
                    1
                }
            }),
        })
        .collect();
    let view = Members::get(window);
    view.set_rows(ModelRc::new(VecModel::from(rows)));
    let invoices: Vec<InvoiceRow> = open_invoices(data)
        .into_iter()
        .map(|(d, left)| InvoiceRow {
            id: d.id.as_str().into(),
            name: format!("{} · {}", d.creditor, d.rep).into(),
            amount: fmt(left).into(),
        })
        .collect();
    view.set_invoices(ModelRc::new(VecModel::from(invoices)));
    let payee = &data.books.payee;
    view.set_payee(MemberRow {
        name: payee.name.as_str().into(),
        street: payee.street.as_str().into(),
        number: payee.number.as_str().into(),
        zip: payee.zip.as_str().into(),
        city: payee.city.as_str().into(),
        country: if payee.country.is_empty() {
            "CH".into()
        } else {
            payee.country.as_str().into()
        },
        ..MemberRow::default()
    });
    view.set_iban(data.books.iban.as_str().into());
}

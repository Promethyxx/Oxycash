// oxycash-rs - callbacks/budget.rs
// Callbacks: tab navigation, section/line toggles, budget line mutations,
// payment mutations, recurring setup, register sort.
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

use crate::compute::{rename_debt, sync_expenses_from_months};
use crate::model::today;
use crate::model::{Line, MONTHS, Mode, Payment, Recurring, Section, shift_due};
use crate::money::{self, Money};
use crate::push::{
    push_categories, push_charts, push_debts, push_exercise, push_expenses, push_journal,
    push_month, push_projection, push_rates, push_rebates, push_register, push_savings,
    push_settings,
};
use crate::state::{AppState, lock};
use crate::ui_helpers::tab_to_month_key;
use crate::{AppWindow, Tab};

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    // Tab change
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_tab_changed(move |tab| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            w.set_current_tab(tab);
            if let Some(key) = tab_to_month_key(tab) {
                let mut st = lock(&state_ref);
                st.current_month = key.to_string();
                st.sections_open = [false; 4];
                st.lines_expanded = [vec![], vec![], vec![], vec![]];
                st.ensure_expanded();
                push_month(&w, &st);
            }
            {
                let st = lock(&state_ref);
                match tab {
                    Tab::Charts => push_charts(&w, &st),
                    Tab::Debts | Tab::Invoices => push_debts(&w, &st),
                    Tab::Savings => push_savings(&w, &st),
                    Tab::Expenses => push_expenses(&w, &st),
                    Tab::Projection => push_projection(&w, &st),
                    Tab::Rebates => push_rebates(&w, &st),
                    Tab::Rates => push_rates(&w, &st),
                    Tab::Categories => push_categories(&w, &st),
                    Tab::Journal => push_journal(&w, &st, "", true, true),
                    Tab::Config => push_settings(&w, &st),
                    Tab::Exercise => push_exercise(&w, &st),
                    _ => {}
                }
            }
            if tab == Tab::Rates {
                crate::callbacks::rates::refresh(&w, &state_ref, false);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_journal_filter(move |query, income, expenses| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            push_journal(&w, &st, &query, income, expenses);
        });
    }

    // Toggle section
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_toggle_section(move |si| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = si as usize;
            if let Some(open) = st.sections_open.get_mut(i) {
                *open = !*open;
            }
            st.ensure_expanded();
            push_month(&w, &st);
        });
    }

    // Toggle line
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_toggle_line(move |si, key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.ensure_expanded();
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            if let Some(v) = st
                .lines_expanded
                .get_mut(si as usize)
                .and_then(|e| e.get_mut(li as usize))
            {
                *v = !*v;
            }
            push_month(&w, &st);
        });
    }

    // Update banque
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_update_bank(move |si, key, val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            if let Some(v) = money::parse(&val) {
                // Confirming the discounted amount shown must not discount it again
                if let Some(line) = st.line_mut(si, li)
                    && v != line.bank
                {
                    line.bank = v;
                    line.off_bank = Money::ZERO;
                }
                sync_expenses_from_months(&mut st);
                st.storage.save();
                push_month(&w, &st);
            }
        });
    }

    // Update cash
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_update_cash(move |si, key, val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            if let Some(v) = money::parse(&val) {
                if let Some(line) = st.line_mut(si, li)
                    && v != line.cash
                {
                    line.cash = v;
                    line.off_cash = Money::ZERO;
                }
                sync_expenses_from_months(&mut st);
                st.storage.save();
                push_month(&w, &st);
            }
        });
    }

    // Update name
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_update_name(move |si, key, val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let debt_id = st
                .sec_lines(si as usize)
                .get(li as usize)
                .and_then(|l| l.debt_id.clone());
            if let Some(line) = st.line_mut(si, li) {
                line.name = val.to_string();
            }
            if let Some(id) = debt_id {
                rename_debt(&mut st.storage.data, &id, val.as_str());
            }
            st.sec_lines_mut(si as usize)
                .sort_by_key(|a| a.name.to_lowercase());
            st.collapse_lines(si as usize);
            st.ensure_expanded();
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
        });
    }

    // Delete line
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_line(move |si, key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let mk = st.current_month.clone();
            let src_mi = MONTHS.iter().position(|&m| m == mk.as_str()).unwrap_or(0);
            let section = Section::at(si);

            // Remove recurring copies from other months if line has recurring
            let recurring_info = st.sec_lines(si as usize).get(li as usize).and_then(|l| {
                l.recurring
                    .as_ref()
                    .map(|r| (l.name.clone(), r.freq as usize, r.start.clone()))
            });
            if let Some((name, old_freq, start)) = recurring_info {
                let start_mi = MONTHS
                    .iter()
                    .position(|&m| m == start.as_str())
                    .unwrap_or(src_mi);
                if start_mi != src_mi {
                    let origin_key = MONTHS[start_mi].to_string();
                    if let Some(om) = st.storage.data.months.get_mut(&origin_key) {
                        let sec = om.section_mut(section);
                        if start_mi < src_mi {
                            for l in sec.iter_mut() {
                                if l.name == name {
                                    l.recurring = None;
                                }
                            }
                        } else {
                            sec.retain(|l| !(l.name == name && l.recurring.is_some()));
                        }
                    }
                }
                for step in 1..13 {
                    let target_mi = (start_mi + step * old_freq) % 12;
                    if target_mi == start_mi {
                        break;
                    }
                    if target_mi == src_mi {
                        continue;
                    }
                    let target_key = MONTHS[target_mi].to_string();
                    if let Some(tm) = st.storage.data.months.get_mut(&target_key) {
                        let sec = tm.section_mut(section);
                        if target_mi < src_mi {
                            for l in sec.iter_mut() {
                                if l.name == name {
                                    l.recurring = None;
                                }
                            }
                        } else {
                            sec.retain(|l| !(l.name == name && l.recurring.is_some()));
                        }
                    }
                }
            }

            let sec = st.sec_lines_mut(si as usize);
            let removed = ((li as usize) < sec.len()).then(|| sec.remove(li as usize));
            if let Some(line) = removed
                && st.storage.data.mode() == Mode::Accounting
                && let Some(month) = st.storage.data.months.get_mut(&mk)
            {
                let today = jiff::ZonedDateTime::now().date().to_string();
                month.cancel(section, line, today);
            }
            st.collapse_lines(si as usize);
            st.ensure_expanded();
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
        });
    }

    // Add line
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_line(move |si, name| {
            let Some(w) = ww.upgrade() else {
                return false;
            };
            let name = name.trim();
            let mut st = lock(&state_ref);
            if name.is_empty() || st.sec_lines(si as usize).iter().any(|l| l.name == name) {
                return false;
            }
            st.sec_lines_mut(si as usize).push(Line::new(name));
            st.sec_lines_mut(si as usize)
                .sort_by_key(|a| a.name.to_lowercase());
            st.sections_open[si as usize] = true;
            st.collapse_lines(si as usize);
            st.ensure_expanded();
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
            true
        });
    }

    // Delete payment
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_pay(move |si, key, pi| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let Some(line) = st.line_mut(si, li) else {
                return;
            };
            if (pi as usize) < line.payments.len() {
                line.payments.remove(pi as usize);
            }
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
        });
    }

    // Add payment
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_pay(move |si, key, date, amt| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            if let Some(amount) = money::parse(&amt) {
                let d = if date.is_empty() {
                    today()
                } else {
                    date.to_string()
                };
                if let Some(line) = st.line_mut(si, li) {
                    line.payments.push(Payment {
                        date: d,
                        amount,
                        quick: false,
                        bank_id: String::new(),
                    });
                }
                sync_expenses_from_months(&mut st);
                st.storage.save();
                push_month(&w, &st);
            }
        });
    }

    // Toggle quick-pay check
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_toggle_check(move |si, key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            {
                let Some(line) = st.sec_lines_mut(si as usize).get_mut(li as usize) else {
                    return;
                };
                if line.payments.iter().any(|p| p.quick) {
                    line.payments.retain(|p| !p.quick);
                } else {
                    let rest = line.remaining();
                    if rest <= Money::ZERO {
                        return;
                    }
                    line.payments.push(Payment {
                        date: today(),
                        amount: rest,
                        quick: true,
                        bank_id: String::new(),
                    });
                }
            }
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
        });
    }

    // Set recurring
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_recurring(move |si, key, freq, include_past| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let mk = st.current_month.clone();
            let src_mi = MONTHS.iter().position(|&m| m == mk.as_str()).unwrap_or(0);

            if freq <= 0 {
                // Disable recurring
                let Some(line) = st.sec_lines(si as usize).get(li as usize) else {
                    return;
                };
                let name = line.name.clone();
                let old_freq = line
                    .recurring
                    .as_ref()
                    .map(|r| r.freq as usize)
                    .unwrap_or(3);
                let start = line
                    .recurring
                    .as_ref()
                    .map(|r| r.start.clone())
                    .unwrap_or(mk.clone());
                let section = Section::at(si);
                let start_mi = MONTHS
                    .iter()
                    .position(|&m| m == start.as_str())
                    .unwrap_or(src_mi);

                if let Some(line) = st.line_mut(si, li) {
                    line.recurring = None;
                }

                if start_mi != src_mi {
                    let origin_key = MONTHS[start_mi].to_string();
                    if let Some(om) = st.storage.data.months.get_mut(&origin_key) {
                        let sec = om.section_mut(section);
                        if !include_past && start_mi < src_mi {
                            for l in sec.iter_mut() {
                                if l.name == name {
                                    l.recurring = None;
                                }
                            }
                        } else {
                            sec.retain(|l| !(l.name == name && l.recurring.is_some()));
                        }
                    }
                }
                for step in 1..13 {
                    let target_mi = (start_mi + step * old_freq) % 12;
                    if target_mi == start_mi {
                        break;
                    }
                    if target_mi == src_mi {
                        continue;
                    }
                    let target_key = MONTHS[target_mi].to_string();
                    if let Some(target_month) = st.storage.data.months.get_mut(&target_key) {
                        let sec = target_month.section_mut(section);
                        if !include_past && target_mi < src_mi {
                            for l in sec.iter_mut() {
                                if l.name == name {
                                    l.recurring = None;
                                }
                            }
                        } else {
                            sec.retain(|l| !(l.name == name && l.recurring.is_some()));
                        }
                    }
                }
            } else {
                // Enable recurring
                let Some(line) = st.sec_lines(si as usize).get(li as usize) else {
                    return;
                };
                let (bank, cash) = line.gross();
                let name = line.name.clone();
                let due = line.due.clone();
                let category = line.category.clone();
                let section = Section::at(si);

                if let Some(line) = st.line_mut(si, li) {
                    line.recurring = Some(Recurring {
                        freq: freq as u32,
                        start: mk.clone(),
                    });
                }

                let f = freq as usize;
                for step in 1..13 {
                    let target_mi = (src_mi + step * f) % 12;
                    if target_mi == src_mi {
                        break;
                    }
                    if !include_past && target_mi < src_mi {
                        continue;
                    }
                    let target_key = MONTHS[target_mi].to_string();
                    let target_due = shift_due(&due, target_mi as i32 - src_mi as i32);
                    if let Some(target_month) = st.storage.data.months.get_mut(&target_key) {
                        let sec = target_month.section_mut(section);
                        if let Some(existing) = sec.iter_mut().find(|l| l.name == name) {
                            existing.bank = bank;
                            existing.cash = cash;
                            existing.off_bank = Money::ZERO;
                            existing.off_cash = Money::ZERO;
                            if existing.due.is_empty() {
                                existing.due = target_due;
                            }
                            if existing.category.is_empty() {
                                existing.category = category.clone();
                            }
                            existing.recurring = Some(Recurring {
                                freq: freq as u32,
                                start: mk.clone(),
                            });
                        } else {
                            sec.push(Line {
                                id: String::new(),
                                name: name.clone(),
                                bank,
                                cash,
                                payments: vec![],
                                recurring: Some(Recurring {
                                    freq: freq as u32,
                                    start: mk.clone(),
                                }),
                                debt_id: None,
                                due: target_due,
                                doc_number: String::new(),
                                category: category.clone(),
                                vat: String::new(),
                                off_bank: Money::ZERO,
                                off_cash: Money::ZERO,
                                rebate_id: String::new(),
                                modified: 0,
                            });
                            sec.sort_by_key(|a| a.name.to_lowercase());
                        }
                    }
                }
            }

            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
        });
    }

    // Toggle register sort
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_toggle_register_sort(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.register_asc = !st.register_asc;
            push_register(&w, &st);
        });
    }
}

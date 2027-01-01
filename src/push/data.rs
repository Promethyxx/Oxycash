// Everything the window shows of the data and of its synchronisation.
use super::{
    push_charts, push_conflicts, push_debts, push_expenses, push_last_success, push_month,
    push_projection, push_rates, push_rebates, push_savings,
};
use crate::AppWindow;
use crate::compute::sync_expenses_from_months;
use crate::state::AppState;
use crate::ui_helpers::status_str;

pub fn push_data(w: &AppWindow, st: &mut AppState) {
    sync_expenses_from_months(&mut st.storage.data);
    push_month(w, st);
    push_charts(w, st);
    push_debts(w, st);
    push_savings(w, st);
    push_expenses(w, st);
    push_projection(w, st);
    push_rebates(w, st);
    push_rates(w, st);
    push_conflicts(w, st);
}

pub fn push_status(w: &AppWindow, st: &AppState) {
    push_last_success(w, st);
    w.set_syncing(st.storage.syncing);
    w.set_sync_status(
        if st.storage.syncing {
            "syncing"
        } else {
            status_str(st.storage.status())
        }
        .into(),
    );
}

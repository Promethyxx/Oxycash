// The choice between the two values of a conflict.
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, Global};

use crate::push::{conflict_entries, push_conflicts, push_data};
use crate::state::{AppState, lock};
use crate::{AppWindow, Conflicts};

fn settle(
    window: &AppWindow,
    state: &Arc<Mutex<AppState>>,
    index: Option<usize>,
    from_server: bool,
) {
    let mut st = lock(state);
    if st.storage.syncing {
        return;
    }
    let picked: Vec<_> = conflict_entries(&st)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| index.is_none_or(|wanted| wanted == *i))
        .map(|(_, e)| (e.doc, e.conflict))
        .collect();
    st.storage.settle(&picked, from_server);
    push_data(window, &mut st);
    push_conflicts(window, &st);
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let global = Conflicts::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_settle(move |index, from_server| {
            if let (Some(w), Ok(index)) = (weak.upgrade(), usize::try_from(index)) {
                settle(&w, &state, Some(index), from_server);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_settle_all(move |from_server| {
            if let Some(w) = weak.upgrade() {
                settle(&w, &state, None, from_server);
            }
        });
    }
}

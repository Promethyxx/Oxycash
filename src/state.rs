// oxycash-rs - state.rs
// AppState: shared application state wrapped in Arc<Mutex<AppState>>.
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::model::{Line, Month};
use crate::storage::Storage;
use crate::webdav::log_dav;

pub type Shared = Arc<Mutex<AppState>>;

pub fn lock(state: &Shared) -> MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

// Static empty vec returned when a month key is missing — avoids panic.
static EMPTY_LINES: Vec<Line> = Vec::new();

pub struct AppState {
    pub storage: Storage,
    pub current_month: String,
    pub sections_open: [bool; 4],
    pub lines_expanded: [Vec<bool>; 4],
    pub register_asc: bool,
}

impl AppState {
    pub fn new() -> Self {
        let mut storage = Storage::new();
        storage.load();
        let current_month = crate::model::detect_budget_month(storage.cfg.month_start).to_string();
        Self {
            storage,
            current_month,
            sections_open: [false; 4],
            lines_expanded: [vec![], vec![], vec![], vec![]],
            register_asc: false,
        }
    }

    pub fn month(&self) -> Option<&Month> {
        self.storage.data.months.get(&self.current_month)
    }

    #[allow(dead_code)]
    pub fn month_mut(&mut self) -> Option<&mut Month> {
        self.storage.data.months.get_mut(&self.current_month)
    }

    pub fn sec_lines(&self, si: usize) -> &Vec<Line> {
        match self.month() {
            Some(m) => match si {
                0 => &m.income,
                1 => &m.withdrawals,
                2 => &m.fixed,
                _ => &m.variables,
            },
            None => {
                log_dav(
                    &self.storage.cfg,
                    &format!(
                        "sec_lines: month '{}' not found in data",
                        self.current_month
                    ),
                );
                &EMPTY_LINES
            }
        }
    }

    pub fn sec_lines_mut(&mut self, si: usize) -> &mut Vec<Line> {
        let mk = self.current_month.clone();
        if !self.storage.data.months.contains_key(&mk) {
            log_dav(
                &self.storage.cfg,
                &format!(
                    "sec_lines_mut: month '{}' not found — inserting empty month",
                    mk
                ),
            );
        }
        let m = self.storage.data.months.entry(mk).or_default();
        match si {
            0 => &mut m.income,
            1 => &mut m.withdrawals,
            2 => &mut m.fixed,
            _ => &mut m.variables,
        }
    }

    pub fn ensure_expanded(&mut self) {
        for si in 0..4 {
            let n = self.sec_lines(si).len();
            if let Some(exp) = self.lines_expanded.get_mut(si) {
                exp.resize(n, false);
            }
        }
    }
}

impl AppState {
    pub fn collapse_lines(&mut self, si: usize) {
        if let Some(lines) = self.lines_expanded.get_mut(si) {
            lines.clear();
        }
    }

    pub fn line_mut(&mut self, si: i32, li: i32) -> Option<&mut Line> {
        self.sec_lines_mut(si as usize).get_mut(li as usize)
    }
}

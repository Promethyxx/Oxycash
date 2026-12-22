// oxycash-rs - callbacks_rates.rs
// Callbacks: add, change and delete holdings, and download their rates.
use slint::{ComponentHandle, Global};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::model::Holding;
use crate::money;
use crate::push::push_rates;
use crate::rates::{Cache, iso_code};
use crate::state::{Shared, lock};
use crate::{AppWindow, Rates};

static BUSY: AtomicBool = AtomicBool::new(false);

/// Download the rates that are not from today, or all of them when `force` is set.
pub fn refresh(window: &AppWindow, state: &Shared, force: bool) {
    let (base, mut assets) = {
        let st = lock(state);
        let Some(base) = iso_code(&st.storage.cfg.currency) else {
            return;
        };
        let holdings = &st.storage.data.holdings;
        let assets: Vec<String> = holdings.iter().map(|h| h.asset.clone()).collect();
        (base, assets)
    };
    let today = jiff::ZonedDateTime::now().date();
    let mut cache = Cache::load(&base);
    assets.sort();
    assets.dedup();
    assets.retain(|a| *a != base && (force || cache.is_stale(a, today)));
    // The tests never reach the network
    if cfg!(test) || assets.is_empty() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let global = Rates::get(window);
    global.set_loading(true);
    global.set_failed(false);
    let weak = window.as_weak();
    let state = state.clone();
    std::thread::spawn(move || {
        let mut failed = false;
        for asset in assets {
            match crate::rates::fetch(&base, &asset, today) {
                Ok(series) => {
                    cache.series.insert(asset.clone(), series);
                    cache.fetched.insert(asset, today.to_string());
                }
                Err(e) => {
                    failed = true;
                    eprintln!("rates {asset}: {e}");
                }
            }
        }
        if let Err(e) = cache.save() {
            eprintln!("rates cache: {e}");
        }
        BUSY.store(false, Ordering::SeqCst);
        if let Err(e) = weak.upgrade_in_event_loop(move |w| {
            let global = Rates::get(&w);
            global.set_loading(false);
            global.set_failed(failed);
            push_rates(&w, &lock(&state));
            // Entries added during the download are still missing
            if !failed {
                refresh(&w, &state, false);
            }
        }) {
            eprintln!("rates: {e}");
        }
    });
}

/// Change the holdings, save them and show the result.
fn edit(window: &AppWindow, state: &Shared, change: impl FnOnce(&mut Vec<Holding>)) {
    {
        let mut st = lock(state);
        change(&mut st.storage.data.holdings);
        st.storage.data.assign_ids();
        st.storage.save();
        push_rates(window, &st);
    }
    refresh(window, state, false);
}

fn typed(text: &str) -> Option<f64> {
    money::parse_number(text).filter(|v| *v > 0.0)
}

pub fn register(window: &AppWindow, state: &Shared) {
    let global = Rates::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_add(move |code, amount| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            let (Some(asset), Some(amount)) = (iso_code(&code), typed(&amount)) else {
                return false;
            };
            edit(&w, &state, |holdings| {
                holdings.push(Holding {
                    asset,
                    amount,
                    ..Holding::default()
                });
            });
            true
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_set_amount(move |row, amount| {
            let (Some(w), Some(amount)) = (weak.upgrade(), typed(&amount)) else {
                return;
            };
            edit(&w, &state, |holdings| {
                if let Some(holding) = holdings.get_mut(row as usize) {
                    holding.amount = amount;
                }
            });
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_delete(move |row| {
            let Some(w) = weak.upgrade() else { return };
            edit(&w, &state, |holdings| {
                if (row as usize) < holdings.len() {
                    holdings.remove(row as usize);
                }
            });
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_refresh(move || {
            if let Some(w) = weak.upgrade() {
                refresh(&w, &state, true);
            }
        });
    }
}

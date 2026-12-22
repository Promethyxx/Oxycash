use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};

use serde_json::json;

use crate::compute::sync_expenses_from_months;
use crate::model::{MNAMES, MONTHS, Month};
use crate::push::{
    push_charts, push_debts, push_expenses, push_i18n, push_month, push_projection, push_savings,
    push_settings,
};
use crate::state::{Shared, lock};
use crate::ui_helpers::{apply_theme, month_key_to_tab};
use crate::{AppWindow, Tab, fonts, i18n};

const SETTLE_TICKS: u32 = 6;

fn demo_months(year: i16) -> std::collections::HashMap<String, Month> {
    MONTHS
        .iter()
        .zip(MNAMES)
        .enumerate()
        .filter_map(|(i, (key, name))| {
            let mm = i + 1;
            let day = |d: u32| format!("{year}-{mm:02}-{d:02}");
            let wobble = |base: f64| base + ((i * 37) % 11) as f64 * 6.0;
            let month = json!({
                "name": name,
                "revenus": [
                    {"name": "Salary", "banque": 5200.0, "payments": [{"date": day(25), "amount": 5200.0}]},
                    {"name": "Freelance", "banque": wobble(450.0)},
                ],
                "retraits": [
                    {"name": "Cash withdrawal", "banque": 300.0},
                ],
                "fixes": [
                    {"name": "Rent", "banque": 1450.0, "payments": [{"date": day(1), "amount": 1450.0}]},
                    {"name": "Health insurance", "banque": 320.0, "payments": [{"date": day(5), "amount": 320.0}]},
                    {"name": "Phone and internet", "banque": 89.0},
                    {"name": "Electricity", "banque": 95.0},
                    {"name": "Streaming", "banque": 22.0},
                ],
                "variables": [
                    {"name": "Groceries", "banque": wobble(480.0), "cash": 120.0},
                    {"name": "Fuel", "banque": wobble(110.0)},
                    {"name": "Restaurants", "banque": wobble(160.0), "cash": 40.0},
                    {"name": "Leisure", "banque": wobble(140.0)},
                ],
            });
            Some((key.to_string(), serde_json::from_value(month).ok()?))
        })
        .collect()
}

fn load_demo(st: &mut crate::state::AppState) {
    let year = st.storage.cfg.year;
    let data = &mut st.storage.data;
    data.months = demo_months(year);
    data.debts = serde_json::from_value(json!([
        {"id": "d1", "creancier": "Credit card", "solde": 2400.0, "soldeOk": 600.0, "kind": "credit_card", "rate": 14.9},
        {"id": "d2", "creancier": "Car loan", "solde": 8200.0, "soldeOk": 3800.0, "date": "2029-06-30", "rate": 3.2},
        {"id": "d3", "creancier": "Alex", "solde": 300.0, "receivable": true},
    ]))
    .unwrap_or_default();
    data.savings = serde_json::from_value(json!({
        "savings": [
            {"label": "Holidays", "montant": 1800.0, "cible": 3000.0, "open": true, "rows": [
                {"name": "Flights", "montant": 600.0, "cible": 900.0},
                {"name": "Hotel", "montant": 1200.0, "cible": 2100.0},
            ]},
            {"label": "Emergency fund", "montant": 4200.0, "cible": 6000.0, "rows": []},
            {"label": "New laptop", "montant": 600.0, "cible": 1500.0, "rows": []},
        ],
        "wishlists": [
            {"label": "Home", "items": [
                {"name": "Desk lamp", "prix": 79.0, "url": ""},
                {"name": "Bookshelf", "prix": 240.0, "url": ""},
            ]},
        ],
    }))
    .unwrap_or_default();
    data.projection = serde_json::from_value(json!({
        "colonnes": [
            {"name": "Salary", "valeur": 5200.0, "is_income": true, "delta_type": "pct", "delta_val": 2.0},
            {"name": "Rent", "valeur": 1450.0, "is_income": false, "delta_type": "pct", "delta_val": 1.5},
            {"name": "Groceries", "valeur": 600.0, "is_income": false, "delta_type": "fixed", "delta_val": 20.0},
        ],
        "paliers": [
            {"valeurs": [5200.0, 1450.0, 600.0]},
            {"valeurs": [5304.0, 1472.0, 620.0]},
            {"valeurs": [5410.0, 1494.0, 640.0]},
            {"valeurs": [5518.0, 1516.0, 660.0]},
            {"valeurs": [5629.0, 1539.0, 680.0]},
        ],
        "n_paliers": 5,
    }))
    .unwrap_or_else(|_| data.projection.clone());
    data.holdings = serde_json::from_value(json!([
        { "label": "XAU", "amount": 2.5 },
        { "label": "USD", "amount": 1200 }
    ]))
    .unwrap_or_default();
    data.rebates = serde_json::from_value(json!([
        {"id": "r1", "name": "Phone and internet", "section": "fixed", "value": 10.0, "percent": true, "freq": 1, "start": "JAN"},
    ]))
    .unwrap_or_default();
    data.tutorial = Some(false);
    sync_expenses_from_months(st);
}

const TABS: [Option<Tab>; 10] = [
    None,
    Some(Tab::Debts),
    Some(Tab::Savings),
    Some(Tab::Expenses),
    Some(Tab::Projection),
    Some(Tab::Rebates),
    Some(Tab::Categories),
    Some(Tab::Charts),
    Some(Tab::Config),
    Some(Tab::Rates),
];

fn save(dir: &std::path::Path, name: &str, width: u32, height: u32, bytes: &[u8]) {
    let result = std::fs::File::create(dir.join(name))
        .map_err(|e| e.to_string())
        .and_then(|file| {
            let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(bytes).map_err(|e| e.to_string())
        });
    match result {
        Ok(()) => println!("{name}"),
        Err(e) => eprintln!("{name}: {e}"),
    }
}

pub fn start(window: &AppWindow, state: &Shared) -> Timer {
    let dir = std::env::var_os("OXYCASH_SHOTS_DIR")
        .map_or_else(|| PathBuf::from("screenshots"), PathBuf::from);
    let _ = std::fs::create_dir_all(&dir);
    window
        .window()
        .set_size(slint::LogicalSize::new(1000.0, 800.0));

    let languages = i18n::languages();
    load_demo(&mut lock(state));
    let original = lock(state).storage.cfg.lang.clone();
    let weak = window.as_weak();
    let state = state.clone();
    let mut step = 0usize;
    let mut ticks = 0u32;

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(150), move || {
        let Some(w) = weak.upgrade() else {
            return;
        };
        if step >= languages.len() * TABS.len() {
            lock(&state).storage.cfg.lang.clone_from(&original);
            let _ = slint::quit_event_loop();
            return;
        }
        let code = languages[step / TABS.len()].0;
        let index = step % TABS.len();
        let light = index % 2 == 1;

        if ticks == 0 {
            let mut st = lock(&state);
            st.storage.cfg.lang = code.to_string();
            fonts::prefer(i18n::resolve(code));
            push_i18n(&w, code);
            push_month(&w, &st);
            push_charts(&w, &st);
            push_debts(&w, &st);
            push_savings(&w, &st);
            crate::push::push_rates(&w, &st);
            push_expenses(&w, &st);
            push_projection(&w, &st);
            push_settings(&w, &st);
            w.set_tutorial_open(false);
            w.set_is_dark(!light);
            apply_theme(&w, !light);
            w.set_current_tab(TABS[index].unwrap_or_else(|| month_key_to_tab(&st.current_month)));
        }
        ticks += 1;

        if ticks == SETTLE_TICKS {
            match w.window().take_snapshot() {
                Ok(buffer) => {
                    let name = format!("Oxycash_{code}_{}.png", index + 1);
                    save(
                        &dir,
                        &name,
                        buffer.width(),
                        buffer.height(),
                        buffer.as_bytes(),
                    );
                }
                Err(e) => eprintln!("{code}: {e}"),
            }
            step += 1;
            ticks = 0;
        }
    });
    timer
}

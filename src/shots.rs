use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};

use crate::push::{
    push_charts, push_debts, push_expenses, push_i18n, push_month, push_projection, push_savings,
    push_settings,
};
use crate::state::{Shared, lock};
use crate::ui_helpers::{apply_theme, month_key_to_tab};
use crate::{AppWindow, Tab, fonts, i18n};

const SETTLE_TICKS: u32 = 6;

const TABS: [Option<Tab>; 9] = [
    None,
    Some(Tab::Debts),
    Some(Tab::Savings),
    Some(Tab::Expenses),
    Some(Tab::Projection),
    Some(Tab::Rebates),
    Some(Tab::Categories),
    Some(Tab::Charts),
    Some(Tab::Config),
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

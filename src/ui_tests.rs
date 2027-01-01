use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use i_slint_backend_testing::{ElementHandle, init_no_event_loop};
use slint::ComponentHandle;
use slint::platform::PointerEventButton;

use crate::money::Money;
use crate::state::{AppState, Shared, lock};
use crate::{AppWindow, setup};

static DATA_DIR: Mutex<()> = Mutex::new(());

pub(crate) struct App {
    pub(crate) window: AppWindow,
    pub(crate) state: Shared,
    _guard: MutexGuard<'static, ()>,
}

impl App {
    pub(crate) fn start() -> Result<Self, slint::PlatformError> {
        let guard = DATA_DIR.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_dir_all(crate::settings::app_dir());
        let _ = std::fs::create_dir_all(crate::settings::app_dir());
        init_no_event_loop();
        let state = Arc::new(Mutex::new(AppState::new()));
        lock(&state).storage.data.tutorial = Some(false);
        let window = AppWindow::new()?;
        window
            .window()
            .set_size(slint::LogicalSize::new(1200.0, 6000.0));
        setup(&window, &state);
        window.set_tutorial_open(false);
        window.show()?;
        Ok(Self {
            window,
            state,
            _guard: guard,
        })
    }

    fn all(&self, id: &str) -> Vec<ElementHandle> {
        ElementHandle::find_by_element_id(&self.window, id).collect()
    }

    fn click(&self, id: &str, index: usize) {
        let found = self.all(id);
        assert!(index < found.len(), "{id} #{index} not found");
        if let Some(element) = found.get(index) {
            element.mock_single_click(PointerEventButton::Left);
        }
    }

    fn type_in(&self, id: &str, index: usize, text: &str) {
        let found = self.all(id);
        assert!(index < found.len(), "{id} #{index} not found");
        if let Some(element) = found.get(index) {
            element.set_accessible_value(text);
        }
    }

    fn pick_year(&self, year: &str) {
        self.click("TabDropdown::open-list", 1);
        let label = ElementHandle::find_by_accessible_label(&self.window, year).last();
        assert!(label.is_some(), "{year} not listed");
        if let Some(element) = label {
            element.mock_single_click(PointerEventButton::Left);
        }
    }

    fn add_fixed_line(&self, name: &str) {
        if !lock(&self.state).sections_open[2] {
            self.click("Section::header", 2);
        }
        self.type_in("Section::name-input", 0, name);
        self.click("Section::add", 0);
    }

    fn fixed_lines(&self) -> Vec<String> {
        lock(&self.state)
            .sec_lines(2)
            .iter()
            .map(|line| line.name.clone())
            .collect()
    }
}

#[test]
fn adding_a_line_shows_it_and_saves_it() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    app.add_fixed_line("Rent");
    assert_eq!(app.fixed_lines(), ["Rent"]);
    assert_eq!(app.all("LineRow::check").len(), 1);
    assert_eq!(AppState::new().sec_lines(2).len(), 1);
    Ok(())
}

#[test]
fn ticking_a_line_pays_it_and_unticking_removes_the_payment() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    app.add_fixed_line("Rent");
    app.window.invoke_update_bank(2, "#0".into(), "1450".into());
    let paid = || lock(&app.state).sec_lines(2).first().map(|l| l.paid());

    app.click("LineRow::check", 0);
    assert_eq!(paid(), Some(Money::from(1450.0)));
    app.click("LineRow::check", 0);
    assert_eq!(paid(), Some(Money::ZERO));
    Ok(())
}

#[test]
fn each_profile_and_year_has_its_own_months() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    app.add_fixed_line("Rent");

    app.pick_year("2027");
    assert_eq!(lock(&app.state).storage.cfg.year, 2027);
    assert_eq!(app.fixed_lines(), ["Rent"]);
    app.add_fixed_line("Water");
    app.pick_year("2026");
    assert_eq!(app.fixed_lines(), ["Rent"]);

    app.window.invoke_tab_changed(crate::Tab::Config);
    app.type_in("SettingsView::new-name-input", 0, "Second");
    app.click("SettingsView::add-profile-button", 0);
    assert!(app.fixed_lines().is_empty());
    app.click("SettingsView::use-profile", 0);
    assert_eq!(app.fixed_lines(), ["Rent"]);
    Ok(())
}

#[test]
fn deleting_a_profile_asks_first_and_keeps_a_copy() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    app.window.invoke_add_profile("Club".into(), "".into());
    app.add_fixed_line("Hall");
    app.window.invoke_tab_changed(crate::Tab::Config);
    let count = || crate::state::lock(&app.state).storage.cfg.profiles.len();

    app.click("SettingsView::delete-profile-button", 1);
    app.click("SettingsView::cancel-delete", 0);
    assert!(app.all("SettingsView::confirm-delete-button").is_empty());
    assert_eq!(count(), 2);

    app.click("SettingsView::delete-profile-button", 1);
    app.click("SettingsView::confirm-delete-button", 0);
    assert_eq!(count(), 1);

    let backups = crate::settings::backup_dir(&crate::state::lock(&app.state).storage.cfg);
    let copy = std::fs::read_dir(backups)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("oxycash_club_deleted_")
        })
        .and_then(|entry| std::fs::read_to_string(entry.path()).ok());
    assert!(copy.is_some_and(|text| text.contains("Hall")));
    Ok(())
}

#[test]
fn reset_asks_before_erasing() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    app.add_fixed_line("Rent");
    app.window.invoke_tab_changed(crate::Tab::Config);

    app.click("SettingsView::reset-button", 0);
    assert_eq!(app.fixed_lines(), ["Rent"]);
    app.click("SettingsView::cancel-reset", 0);
    assert!(app.all("SettingsView::confirm-reset-button").is_empty());
    assert_eq!(app.fixed_lines(), ["Rent"]);

    app.click("SettingsView::reset-button", 0);
    app.click("SettingsView::confirm-reset-button", 0);
    assert!(app.fixed_lines().is_empty());
    Ok(())
}

use slint::{Global, Model};

use crate::cloud::sync_tests::{config, device, open};
use crate::cloud::test_dav::Server;
use crate::model::{Line, Mode};
use crate::money::{self, Money};
use crate::state::lock;
use crate::ui_tests::App;
use crate::{
    AppLock, ColumnField, Conflicts, DebtExtra, DebtField, Details, Rates, Rebates, SavingField,
    Tab,
};

type Outcome = Result<(), Box<dyn std::error::Error>>;

const FIXED: i32 = 2;

fn amount(text: &str) -> Money {
    money::parse(text).unwrap_or(Money::ZERO)
}

fn line(app: &App, month: &str, index: usize) -> Option<Line> {
    let st = lock(&app.state);
    st.storage.data.months.get(month)?.fixed.get(index).cloned()
}

fn march_with(name: &str) -> Result<App, slint::PlatformError> {
    let app = App::start()?;
    app.window.invoke_tab_changed(Tab::MAR);
    assert!(app.window.invoke_add_line(FIXED, name.into()));
    Ok(app)
}

#[test]
fn a_line_takes_amounts_and_payments() -> Outcome {
    let app = march_with("Rent")?;
    let w = &app.window;
    assert!(!w.invoke_add_line(FIXED, "Rent".into()));
    assert!(!w.invoke_add_line(FIXED, "  ".into()));

    w.invoke_update_bank(FIXED, "#0".into(), "1200".into());
    w.invoke_update_cash(FIXED, "#0".into(), "50".into());
    w.invoke_add_pay(FIXED, "#0".into(), "2026-03-01".into(), "1000".into());
    w.invoke_add_pay(FIXED, "#0".into(), "".into(), "not a number".into());
    let rent = line(&app, "MAR", 0).ok_or("no line")?;
    assert_eq!((rent.bank, rent.cash), (amount("1200"), amount("50")));
    assert_eq!(rent.payments.len(), 1);

    w.invoke_toggle_check(FIXED, "#0".into());
    let rent = line(&app, "MAR", 0).ok_or("no line")?;
    assert_eq!(rent.remaining(), Money::ZERO);
    w.invoke_toggle_check(FIXED, "#0".into());
    w.invoke_delete_pay(FIXED, "#0".into(), 0);
    let rent = line(&app, "MAR", 0).ok_or("no line")?;
    assert!(rent.payments.is_empty());

    w.invoke_update_name(FIXED, "#0".into(), "Flat".into());
    w.invoke_toggle_line(FIXED, "#0".into());
    w.invoke_toggle_section(FIXED);
    w.invoke_toggle_register_sort();
    w.invoke_journal_filter("Fl".into(), true, true);
    assert_eq!(line(&app, "MAR", 0).ok_or("no line")?.name, "Flat");
    w.invoke_delete_line(FIXED, "#0".into());
    assert!(line(&app, "MAR", 0).is_none());
    Ok(())
}

#[test]
fn an_action_follows_its_line_when_another_one_moves_it() -> Outcome {
    let app = march_with("Rent")?;
    let w = &app.window;
    let rent = w.get_sec2_lines().row_data(0).ok_or("no row")?.key;
    // As a synchronisation would, while the recurrence window is open
    assert!(w.invoke_add_line(FIXED, "Electricity".into()));
    w.invoke_set_recurring(FIXED, rent, 1, false);
    assert!(line(&app, "MAR", 0).ok_or("MAR")?.recurring.is_none());
    assert_eq!(line(&app, "APR", 0).ok_or("APR")?.name, "Rent");
    Ok(())
}

#[test]
fn a_recurring_line_is_copied_forward_and_removed() -> Outcome {
    let app = march_with("Rent")?;
    let w = &app.window;
    w.invoke_update_bank(FIXED, "#0".into(), "900".into());
    w.invoke_set_recurring(FIXED, "#0".into(), 3, false);
    for month in ["JUN", "SEP", "DEC"] {
        assert_eq!(line(&app, month, 0).ok_or(month)?.bank, amount("900"));
    }
    assert!(line(&app, "APR", 0).is_none());
    assert!(line(&app, "JAN", 0).is_none());

    w.invoke_set_recurring(FIXED, "#0".into(), 0, false);
    assert!(line(&app, "MAR", 0).ok_or("MAR")?.recurring.is_none());
    assert!(line(&app, "JUN", 0).is_none());

    w.invoke_set_recurring(FIXED, "#0".into(), 1, true);
    assert!(line(&app, "JAN", 0).is_some());
    w.invoke_tab_changed(Tab::MAI);
    w.invoke_delete_line(FIXED, "#0".into());
    assert!(line(&app, "MAI", 0).is_none());
    assert!(line(&app, "JUN", 0).is_none());
    assert!(line(&app, "APR", 0).ok_or("APR")?.recurring.is_none());
    Ok(())
}

#[test]
fn line_details_and_categories_are_stored() -> Outcome {
    let app = march_with("Power")?;
    let details = Details::get(&app.window);
    app.window
        .invoke_set_recurring(FIXED, "#0".into(), 1, false);
    details.invoke_add_category("Energy".into());
    let id = {
        let st = lock(&app.state);
        let found = st
            .storage
            .data
            .categories
            .iter()
            .find(|c| c.name == "Energy");
        found.ok_or("no category")?.id.clone()
    };
    details.invoke_save(FIXED, "#0".into(), "bad date".into(), "".into(), "".into());
    details.invoke_save(
        FIXED,
        "#0".into(),
        "2026-03-15".into(),
        " F-1 ".into(),
        id.as_str().into(),
    );
    let march = line(&app, "MAR", 0).ok_or("MAR")?;
    assert_eq!(
        (march.doc_number.as_str(), march.category.as_str()),
        ("F-1", id.as_str())
    );
    assert!(line(&app, "APR", 0).ok_or("APR")?.due.contains("04"));

    details.invoke_set_line_category(FIXED, "#0".into(), "".into());
    assert!(line(&app, "APR", 0).ok_or("APR")?.category.is_empty());
    details.invoke_rename_category(id.as_str().into(), "Power".into());
    details.invoke_set_category_budget(id.as_str().into(), "80".into());
    details.invoke_set_category_budget(id.as_str().into(), "nonsense".into());
    {
        let st = lock(&app.state);
        let found = st.storage.data.categories.iter().find(|c| c.id == id);
        assert_eq!(found.ok_or("renamed")?.name, "Power");
    }
    details.invoke_delete_category(id.as_str().into());
    let st = lock(&app.state);
    assert!(st.storage.data.categories.iter().all(|c| c.id != id));
    Ok(())
}

#[test]
fn vat_rates_and_reminder_settings_are_stored() -> Outcome {
    let app = march_with("Power")?;
    let details = Details::get(&app.window);
    details.invoke_add_vat_rate("Test".into(), "7.7".into());
    let id = {
        let st = lock(&app.state);
        let found = st.storage.data.vat_rates.iter().find(|r| r.name == "Test");
        found.ok_or("no rate")?.id.clone()
    };
    details.invoke_update_vat_rate(id.as_str().into(), "Test".into(), "8.1".into());
    details.invoke_cycle_line_vat(FIXED, "#0".into());
    assert!(!line(&app, "MAR", 0).ok_or("MAR")?.vat.is_empty());
    details.invoke_delete_vat_rate(id.as_str().into());

    details.invoke_set_reminder_days(500);
    details.invoke_set_reminder_hour(25);
    details.invoke_set_notify_enabled(false);
    let st = lock(&app.state);
    assert!(st.storage.data.vat_rates.iter().all(|r| r.id != id));
    assert_eq!(st.storage.cfg.reminder_days, 60);
    assert_eq!(st.storage.cfg.reminder_hour, 1);
    Ok(())
}

#[test]
fn a_debt_is_edited_and_spread_over_months() -> Outcome {
    let app = App::start()?;
    let w = &app.window;
    w.invoke_tab_changed(Tab::Debts);
    w.invoke_add_debt();
    w.invoke_add_invoice();
    for (field, value) in [
        (DebtField::Creditor, "Bank"),
        (DebtField::Balance, "600"),
        (DebtField::BalanceOk, "500"),
        (DebtField::Rep, "R"),
        (DebtField::Pursuit, "P"),
        (DebtField::Status, "S"),
        (DebtField::Rate, "5"),
        (DebtField::Fee, "2"),
        (DebtField::Kind, "1"),
        (DebtField::Date, "2026-01-01"),
        (DebtField::AddNote, ""),
        (DebtField::NoteLabel, "Ref"),
        (DebtField::NoteValue, "42"),
    ] {
        w.invoke_update_debt_field("#0".into(), field, 0, value.into());
    }
    w.invoke_toggle_debt_extra("#0".into(), DebtExtra::Rate, true);
    {
        let st = lock(&app.state);
        let debt = st.storage.data.debts.first().ok_or("no debt")?;
        assert_eq!(debt.balance, amount("600"));
        assert_eq!(debt.extras, ["rate"]);
        assert_eq!(debt.notes.first().ok_or("note")?.value, "42");
    }
    w.invoke_toggle_debt_extra("#0".into(), DebtExtra::Rate, false);
    w.invoke_update_debt_field("#0".into(), DebtField::DeleteNote, 0, "".into());
    w.invoke_update_debt_field("#9".into(), DebtField::Rep, 0, "x".into());
    w.invoke_commit_debt_field("#0".into(), DebtField::Rep, 0, "Agent".into());

    w.invoke_add_debt_to_month("#0".into(), "Bank".into(), "100;100;100".into());
    {
        let st = lock(&app.state);
        assert!(
            st.storage
                .data
                .debts
                .first()
                .ok_or("debt")?
                .notes
                .is_empty()
        );
        let jan = st.storage.data.months.get("JAN").ok_or("JAN")?;
        let mut spent = jan
            .fixed
            .iter()
            .chain(&jan.variables)
            .chain(&jan.withdrawals);
        assert!(spent.any(|l| l.debt_id.is_some()));
    }
    w.invoke_apply_debt_recurrence("#0".into(), "Bank".into(), "nothing".into(), 1, 0);
    w.invoke_apply_debt_recurrence("#0".into(), "Bank".into(), "50".into(), 1, 0);
    w.invoke_update_debt_field("#0".into(), DebtField::Receivable, 0, "1".into());
    {
        let st = lock(&app.state);
        let jan = st.storage.data.months.get("JAN").ok_or("JAN")?;
        assert!(jan.income.iter().any(|l| l.debt_id.is_some()));
    }
    w.invoke_delete_debt("#0".into());
    let st = lock(&app.state);
    assert_eq!(st.storage.data.debts.len(), 1);
    let jan = st.storage.data.months.get("JAN").ok_or("JAN")?;
    assert!(jan.income.iter().all(|l| l.debt_id.is_none()));
    Ok(())
}

#[test]
fn exports_with_nothing_to_write_open_no_dialog() -> Outcome {
    let app = App::start()?;
    app.window.invoke_export_debts();
    app.window.invoke_export_savings();
    assert!(lock(&app.state).storage.data.debts.is_empty());
    Ok(())
}

#[test]
fn savings_projects_and_their_rows_are_edited() -> Outcome {
    let app = App::start()?;
    let w = &app.window;
    w.invoke_tab_changed(Tab::Savings);
    w.invoke_add_saving();
    w.invoke_update_saving_field("#0".into(), SavingField::Label, "Trip".into());
    w.invoke_update_saving_field("#0".into(), SavingField::Saved, "100".into());
    w.invoke_update_saving_field("#0".into(), SavingField::Target, "900".into());
    w.invoke_toggle_saving("#0".into());
    w.invoke_add_saving_row("#0".into());
    w.invoke_update_saving_row_field("#0".into(), "#0".into(), SavingField::Name, "Train".into());
    w.invoke_update_saving_row_field("#0".into(), "#0".into(), SavingField::Saved, "10".into());
    w.invoke_update_saving_row_field("#0".into(), "#0".into(), SavingField::Target, "80".into());
    {
        let st = lock(&app.state);
        let project = st.storage.data.savings.savings.first().ok_or("project")?;
        assert_eq!(
            (project.saved, project.target),
            (amount("100"), amount("900"))
        );
        let row = project.rows.first().ok_or("row")?;
        assert_eq!((row.name.as_str(), row.target), ("Train", amount("80")));
    }
    w.invoke_delete_saving_row("#0".into(), "#0".into());
    w.invoke_delete_saving("#0".into());
    assert!(lock(&app.state).storage.data.savings.savings.is_empty());
    Ok(())
}

#[test]
fn a_projection_is_built_and_cleared() -> Outcome {
    let app = App::start()?;
    let w = &app.window;
    w.invoke_tab_changed(Tab::Projection);
    let before = lock(&app.state).storage.data.projection.columns.len();
    w.invoke_add_proj_column();
    let at = before as i32;
    w.invoke_edit_proj_column(at, ColumnField::Name, "Salary".into());
    w.invoke_edit_proj_column(at, ColumnField::Value, "1000".into());
    w.invoke_edit_proj_column(at, ColumnField::Step, "100".into());
    w.invoke_set_proj_column_type(at, "fixed".into());
    w.invoke_toggle_proj_column_income(at);
    w.invoke_clear_via();
    w.invoke_add_proj_bracket();
    w.invoke_add_proj_bracket();
    {
        let st = lock(&app.state);
        let projection = &st.storage.data.projection;
        let second = projection.brackets.get(1).ok_or("bracket")?;
        assert_eq!(second.values.get(before), Some(&amount("1100")));
    }
    w.invoke_edit_proj_cell(0, at, "2000".into());
    w.invoke_generate_via();
    w.invoke_commit_projection();
    w.invoke_delete_proj_bracket(0);
    w.invoke_delete_proj_column(at);
    let st = lock(&app.state);
    assert_eq!(st.storage.data.projection.columns.len(), before);
    assert_eq!(st.storage.data.projection.brackets.len(), 1);
    Ok(())
}

#[test]
fn a_discount_is_added_changed_and_removed() -> Outcome {
    let app = march_with("Rent")?;
    app.window
        .invoke_update_bank(FIXED, "#0".into(), "1000".into());
    let rebates = Rebates::get(&app.window);
    rebates.invoke_save(-1, false, 0, "0".into(), true, 0, 0);
    rebates.invoke_save(-1, false, 0, "10".into(), true, 0, 0);
    rebates.invoke_save(0, false, -1, "20".into(), true, 0, 0);
    {
        let st = lock(&app.state);
        assert_eq!(st.storage.data.rebates.len(), 1);
        assert_eq!(st.storage.data.rebates.first().map(|r| r.value), Some(20.0));
    }
    rebates.invoke_delete(0);
    rebates.invoke_delete(5);
    assert!(lock(&app.state).storage.data.rebates.is_empty());
    Ok(())
}

#[test]
fn display_settings_are_kept() -> Outcome {
    let app = App::start()?;
    let w = &app.window;
    w.invoke_tab_changed(Tab::Config);
    w.set_settings_currency_edit("EUR".into());
    w.invoke_save_currency();
    w.set_settings_month_start_edit("25".into());
    w.invoke_save_month_start();
    w.invoke_set_lang("fr".into());
    let dark = w.get_is_dark();
    w.invoke_toggle_theme();
    assert_ne!(w.get_is_dark(), dark);
    w.invoke_font_scale_up();
    w.invoke_font_scale_up();
    w.invoke_font_scale_down();
    w.invoke_set_backup_local(false);
    w.invoke_set_backup_webdav(false);
    w.invoke_set_tab_visible(Tab::Charts, false);
    w.invoke_set_tab_visible(Tab::Config, false);
    w.invoke_set_mode(Mode::Accounting.code().into());
    w.invoke_tutorial_closed(true);
    w.invoke_save_requested();
    w.invoke_go_config();
    for tab in [
        Tab::Charts,
        Tab::Invoices,
        Tab::Expenses,
        Tab::Rebates,
        Tab::Categories,
        Tab::Journal,
    ] {
        w.invoke_tab_changed(tab);
    }
    let st = lock(&app.state);
    assert_eq!(st.storage.cfg.currency, "EUR");
    assert_eq!(st.storage.cfg.month_start, 25);
    assert_eq!(st.storage.cfg.lang, "fr");
    assert_eq!(st.storage.cfg.font_scale, 2);
    assert!(!st.storage.cfg.backup_local);
    assert_eq!(st.storage.data.mode, Some(Mode::Accounting));
    assert_eq!(st.storage.data.tutorial, Some(false));
    Ok(())
}

#[test]
fn profiles_years_and_the_data_folder_change() -> Outcome {
    let app = march_with("Rent")?;
    let w = &app.window;
    let names = || -> Vec<String> {
        let st = lock(&app.state);
        st.storage
            .cfg
            .profiles
            .iter()
            .map(|p| p.name.clone())
            .collect()
    };
    w.invoke_add_profile("  ".into(), "".into());
    w.invoke_add_profile("Club".into(), Mode::Budget.code().into());
    w.invoke_rename_profile("Choir".into());
    assert_eq!(names(), ["Default", "Choir"]);
    w.invoke_switch_profile(0);
    w.invoke_delete_profile(1);
    w.invoke_delete_profile(0);
    assert_eq!(names(), ["Default"]);

    w.invoke_set_year("next".into());
    w.invoke_set_year("2027".into());
    assert_eq!(lock(&app.state).storage.cfg.year, 2027);
    w.invoke_set_year("2026".into());

    let folder = crate::settings::app_dir().join("elsewhere");
    w.invoke_set_data_dir(folder.to_string_lossy().as_ref().into());
    assert!(line(&app, "MAR", 0).is_some());
    assert!(folder.join(crate::layout::FOLDER).exists());

    w.invoke_do_reset();
    assert!(line(&app, "MAR", 0).is_none());
    Ok(())
}

#[test]
fn a_server_is_saved_then_forgotten() -> Outcome {
    let (main, extra) = (Server::start()?, Server::start()?);
    let app = march_with("Rent")?;
    let w = &app.window;
    w.set_settings_dav_url(main.url.as_str().into());
    w.set_settings_dav_user("u".into());
    w.set_settings_dav_pass("p".into());
    w.invoke_save_dav();
    w.set_settings_dav2_url(extra.url.as_str().into());
    w.set_settings_dav2_user("u".into());
    w.set_settings_dav2_pass("p".into());
    w.set_settings_dav2_enabled(true);
    w.invoke_save_dav2();
    w.invoke_save_requested();
    crate::cloud::sync::flush();
    assert!(!main.paths().is_empty());
    assert!(!extra.paths().is_empty());

    w.invoke_clear_dav2();
    w.invoke_clear_dav();
    w.invoke_cloud_disconnect();
    w.invoke_cloud_save_folder();
    let st = lock(&app.state);
    assert!(st.storage.cfg.dav_url.is_empty());
    assert!(st.storage.cfg.targets("default").is_empty());
    Ok(())
}

/// A new profile, open. Its name must be unique: the keys are shared by the whole process.
fn profile_named(app: &App, name: &str) -> String {
    app.window.invoke_add_profile(name.into(), "".into());
    lock(&app.state).storage.cfg.active.clone()
}

fn profile_index(app: &App, slug: &str) -> Option<i32> {
    let st = lock(&app.state);
    let found = st
        .storage
        .cfg
        .profiles
        .iter()
        .position(|p| p.slug == slug)?;
    i32::try_from(found).ok()
}

fn files_of(app: &App, slug: &str) -> std::io::Result<Vec<String>> {
    let dir = crate::layout::profile_dir(&lock(&app.state).storage.cfg, slug);
    std::fs::read_to_string(dir.join("2026.json")).map(|text| vec![text])
}

#[test]
fn a_wrong_password_keeps_the_screen_locked() -> Outcome {
    let app = App::start()?;
    let slug = profile_named(&app, "Wrong Pass");
    let lock_screen = AppLock::get(&app.window);
    let hash = crate::security::applock::hash("secret").ok_or("hash")?;
    lock(&app.state).storage.cfg.locks.insert(
        slug.clone(),
        crate::settings::ProfileLock {
            hash,
            key: String::new(),
        },
    );
    crate::security::crypt::protect(&slug);
    lock_screen.set_locked(true);
    lock_screen.invoke_unlock("wrong".into());
    assert!(lock_screen.get_locked());
    assert!(!lock_screen.get_error().is_empty());
    lock_screen.invoke_set_password("wrong".into(), "other".into());
    assert!(lock(&app.state).storage.cfg.locks[&slug].key.is_empty());

    // The password set before the files were encrypted opens, and encrypts them
    lock_screen.invoke_unlock("secret".into());
    assert!(!lock_screen.get_locked());
    assert!(!lock(&app.state).storage.cfg.locks[&slug].key.is_empty());
    assert!(
        files_of(&app, &slug)?
            .iter()
            .all(|t| t.starts_with("OXYENC1"))
    );
    Ok(())
}

#[test]
fn a_profile_password_is_asked_at_each_switch() -> Outcome {
    let app = App::start()?;
    let w = &app.window;
    let lock_screen = AppLock::get(w);
    let slug = profile_named(&app, "Vault");
    w.invoke_tab_changed(Tab::MAR);
    assert!(w.invoke_add_line(FIXED, "Rent".into()));
    lock_screen.invoke_set_password("".into(), "secret".into());
    assert!(
        files_of(&app, &slug)?
            .iter()
            .all(|t| t.starts_with("OXYENC1"))
    );
    assert!(
        files_of(&app, "default")?
            .iter()
            .all(|t| !t.starts_with("OXYENC1"))
    );
    let index = profile_index(&app, &slug).ok_or("index")?;

    // Another profile is free, and cannot handle the protected one
    w.invoke_switch_profile(0);
    assert!(!lock_screen.get_locked());
    assert!(lock(&app.state).storage.export_profile(&slug).is_none());
    w.invoke_delete_profile(index);
    assert!(profile_index(&app, &slug).is_some());

    w.invoke_switch_profile(index);
    assert!(lock_screen.get_locked());
    assert!(line(&app, "MAR", 0).is_none());
    lock_screen.invoke_choose(0);
    assert!(!lock_screen.get_locked());
    w.invoke_switch_profile(index);
    lock_screen.invoke_unlock("secret".into());
    assert!(!lock_screen.get_locked());
    assert_eq!(line(&app, "MAR", 0).ok_or("line")?.name, "Rent");

    // A new name keeps the password and the data
    w.invoke_rename_profile("Vault Two".into());
    let renamed = lock(&app.state).storage.cfg.active.clone();
    assert_eq!(renamed, "vault_two");
    assert!(!lock(&app.state).storage.cfg.has_password(&slug));
    assert!(
        files_of(&app, &renamed)?
            .iter()
            .all(|t| t.starts_with("OXYENC1"))
    );
    assert_eq!(line(&app, "MAR", 0).ok_or("line")?.name, "Rent");

    lock_screen.invoke_set_password("wrong".into(), "".into());
    assert!(lock(&app.state).storage.cfg.has_password(&renamed));
    lock_screen.invoke_set_password("secret".into(), "".into());
    assert!(!lock(&app.state).storage.cfg.has_password(&renamed));
    assert!(
        files_of(&app, &renamed)?
            .iter()
            .all(|t| !t.starts_with("OXYENC1"))
    );
    Ok(())
}

#[test]
fn the_files_of_a_locked_profile_are_left_alone() -> Outcome {
    let app = App::start()?;
    let lock_screen = AppLock::get(&app.window);
    let slug = profile_named(&app, "Closed");
    lock_screen.invoke_set_password("".into(), "secret".into());
    app.window.invoke_switch_profile(0);
    // As at the next start: nothing has been typed yet
    crate::security::crypt::forget(&slug);
    crate::security::crypt::protect(&slug);

    let cfg = lock(&app.state).storage.cfg.clone();
    let before = files_of(&app, &slug)?;
    assert!(crate::layout::read(&cfg, &slug).is_none());
    crate::layout::migrate(&cfg);
    let exit = lock(&app.state).storage.exit_backup();
    exit();
    assert_eq!(files_of(&app, &slug)?, before);
    Ok(())
}

#[test]
fn backups_are_told_apart_between_names_alike() -> Outcome {
    let app = App::start()?;
    let lock_screen = AppLock::get(&app.window);
    let short = profile_named(&app, "Twin");
    let long = profile_named(&app, "Twin 2");
    let backups = crate::settings::backup_dir(&lock(&app.state).storage.cfg);
    std::fs::create_dir_all(&backups)?;
    let ours = backups.join(format!("oxycash_{short}_2026-01-01_120000.json"));
    let theirs = backups.join(format!("oxycash_{long}_2026-01-01_120000.json"));
    std::fs::write(&ours, "{}")?;
    std::fs::write(&theirs, "{}")?;

    let index = profile_index(&app, &short).ok_or("index")?;
    app.window.invoke_switch_profile(index);
    lock_screen.invoke_set_password("".into(), "secret".into());
    assert!(std::fs::read_to_string(&ours)?.starts_with("OXYENC1"));
    assert_eq!(std::fs::read_to_string(&theirs)?, "{}");
    Ok(())
}

#[test]
fn two_different_values_are_settled_from_the_screen() -> Outcome {
    let server = Server::start()?;
    let app = march_with("Rent")?;
    let w = &app.window;
    w.set_settings_dav_url(server.url.as_str().into());
    w.set_settings_dav_user("u".into());
    w.set_settings_dav_pass("p".into());
    w.invoke_save_dav();
    w.invoke_update_bank(FIXED, "#0".into(), "100".into());
    crate::cloud::sync::flush();
    open(&mut lock(&app.state).storage)?;

    let mut other = device(config(&server, "conflict-other"));
    open(&mut other)?;
    let month = other.data.months.get_mut("MAR").ok_or("MAR")?;
    month.fixed.first_mut().ok_or("line")?.bank = amount("200");
    other.save();
    crate::cloud::sync::flush();
    server.store().refuse = Some(500);
    w.invoke_update_bank(FIXED, "#0".into(), "300".into());
    crate::cloud::sync::flush();
    server.store().refuse = None;
    {
        let mut st = lock(&app.state);
        open(&mut st.storage)?;
        assert!(!st.storage.pending_conflicts().is_empty());
        crate::cloud::conflicts::push(w, &st);
    }
    let screen = Conflicts::get(w);
    screen.invoke_settle(0, true);
    screen.invoke_settle_all(true);
    assert!(lock(&app.state).storage.pending_conflicts().is_empty());
    assert_eq!(line(&app, "MAR", 0).ok_or("MAR")?.bank, amount("200"));
    Ok(())
}

#[test]
fn holdings_are_added_changed_and_removed() -> Outcome {
    let app = App::start()?;
    let w = &app.window;
    w.invoke_tab_changed(Tab::Rates);
    let rates = Rates::get(w);
    assert!(!rates.invoke_add("gold".into(), "1".into()));
    assert!(!rates.invoke_add("XAU".into(), "-1".into()));
    assert!(rates.invoke_add("xau".into(), "2,5".into()));
    rates.invoke_set_amount(0, "3".into());
    {
        let st = lock(&app.state);
        let held = st.storage.data.holdings.first().ok_or("holding")?;
        assert_eq!((held.asset.as_str(), held.amount), ("XAU", 3.0));
        assert!(!held.id.is_empty());
    }
    rates.invoke_delete(0);
    assert!(lock(&app.state).storage.data.holdings.is_empty());
    Ok(())
}

#[test]
fn the_fiscal_year_tab_knows_the_accounting_mode_and_closes() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    lock(&app.state).storage.data.mode = Some(crate::model::Mode::Accounting);
    app.window.invoke_tab_changed(Tab::Exercise);
    assert!(crate::Details::get(&app.window).get_accounting());
    let view = crate::Exercise::get(&app.window);
    view.invoke_toggle_closed();
    assert!(!view.get_closed().is_empty());
    view.invoke_toggle_closed();
    assert!(view.get_closed().is_empty());
    Ok(())
}

#[test]
fn the_fiscal_year_tab_can_be_hidden() -> Result<(), slint::PlatformError> {
    let app = App::start()?;
    app.window.invoke_set_tab_visible(Tab::Exercise, false);
    assert!(
        !lock(&app.state)
            .storage
            .data
            .tabs
            .as_ref()
            .is_none_or(|t| t.exercise)
    );
    Ok(())
}

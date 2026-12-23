use super::*;

#[test]
fn a_category_cycles_through_the_rates() {
    let mut data = AppData::new_empty();
    data.add_category("rent");
    let id = data
        .categories
        .last()
        .map(|c| c.id.clone())
        .unwrap_or_default();
    assert!(data.add_vat_rate("normal", 810));
    assert!(data.add_vat_rate("reduced", 260));
    assert!(!data.add_vat_rate("normal", 100));
    let vat = |data: &AppData| {
        data.categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.vat.clone())
    };
    assert!(data.cycle_category_vat(&id));
    let first = data.vat_rates[0].id.clone();
    assert_eq!(vat(&data), Some(first.clone()));
    assert!(data.cycle_category_vat(&id));
    assert!(data.cycle_category_vat(&id));
    assert_eq!(vat(&data), Some(String::new()));
    assert!(data.cycle_category_vat(&id));
    data.delete_vat_rate(&first);
    assert_eq!(vat(&data), Some(String::new()));
    assert_eq!(parse_percent("8,1 %"), Some(810));
    assert_eq!(parse_percent("120"), None);
}

#[test]
fn a_line_rate_overrides_its_category() {
    let mut data = AppData::new_empty();
    data.add_vat_rate("Normal", 810);
    data.add_vat_rate("Reduced", 260);
    let mut line = Line::default();
    assert_eq!(data.line_vat_bp(&line), None);
    line.vat = data.cycle_line_vat(&line.vat);
    assert_eq!(data.line_vat_bp(&line), Some(810));
    line.vat = data.cycle_line_vat(&line.vat);
    assert_eq!(data.line_vat_bp(&line), Some(260));
    assert_eq!(data.line_vat_text(&line), "2.6 % *");
    line.vat = data.cycle_line_vat(&line.vat);
    assert_eq!(line.vat, NO_VAT);
    assert_eq!(data.line_vat_bp(&line), None);
    line.vat = data.cycle_line_vat(&line.vat);
    assert!(line.vat.is_empty());
}

#[test]
fn a_category_keeps_its_budget() {
    let mut data = AppData::new_empty();
    data.add_category("rent");
    let id = data
        .categories
        .last()
        .map(|c| c.id.clone())
        .unwrap_or_default();
    assert!(data.set_category_budget(&id, 1200.0.into()));
    assert!(!data.set_category_budget("missing", 5.0.into()));
    let back = AppData::from_json(&data.to_json()).ok();
    let budget = back.and_then(|d| d.categories.into_iter().find(|c| c.id == id));
    assert_eq!(budget.map(|c| c.budget), Some(1200.0.into()));
}

#[test]
fn the_accounting_mode_hides_the_budget_only_tabs() {
    let mut tabs = Tabs::default();
    tabs.apply_mode(Mode::Accounting);
    assert!(!tabs.savings && !tabs.projection && !tabs.rebates && tabs.invoices && tabs.journal);
    assert!(tabs.debts && tabs.expenses && tabs.categories && tabs.charts);
    tabs.apply_mode(Mode::Budget);
    assert_eq!(tabs, Tabs::default());
}

#[test]
fn the_month_opens_on_the_chosen_day() {
    let on = |month, day, start| month_of(jiff::civil::date(2026, month, day), start);
    assert_eq!(on(3, 24, 25), "FEB");
    assert_eq!(on(3, 25, 25), "MAR");
    assert_eq!(on(3, 1, 1), "MAR");
    assert_eq!(on(1, 10, 25), "DEC");
    assert_eq!(on(2, 27, 31), "JAN");
    assert_eq!(on(2, 28, 31), "FEB");
    assert_eq!(on(4, 30, 31), "APR");
    assert_eq!(on(5, 30, 31), "APR");
    assert_eq!(month_of(jiff::civil::date(2028, 2, 28), 29), "JAN");
}

#[test]
fn the_year_follows_the_budget_month() {
    let on = |year, month, day, start| year_of(jiff::civil::date(year, month, day), start);
    assert_eq!(on(2026, 12, 25, 25), 2026);
    assert_eq!(on(2027, 1, 24, 25), 2026);
    assert_eq!(on(2027, 1, 25, 25), 2027);
    assert_eq!(on(2027, 1, 1, 1), 2027);
}

#[test]
fn stored_format_is_unchanged() -> Result<(), serde_json::Error> {
    let json = r#"{"months":{"JAN":{"name":"January","revenus":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}],"retraits":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}],"fixes":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}],"variables":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}]}},"dettes":[{"id":"d1","rep":"r","creancier":"c","poursuite":"p","solde":1.0,"soldeOk":2.0,"etat":"e","date":"d"}],"epargne":{"sondages":[{"name":"n","total":1.0,"goal":2.0}],"wishlists":[{"label":"l","items":[{"name":"n","prix":1.0,"url":"u"}]}],"savings":[{"label":"l","montant":1.0,"cible":2.0,"rows":[{"name":"n","montant":1.0,"cible":2.0}],"open":true}]},"frais":{"fixes":[{"name":"n","monthly":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0]}],"ponctuels":[{"name":"n","monthly":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0]}],"retraits":[{"name":"n","monthly":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0]}]},"viabilite":{"colonnes":[{"name":"Loyer","valeur":1.0,"is_income":false,"delta_type":"pct","delta_val":2.0}],"paliers":[{"valeurs":[1.0]}],"n_paliers":5}}"#;
    let saved = AppData::from_json(json)?.to_json();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&saved)?,
        serde_json::from_str::<serde_json::Value>(json)?
    );
    Ok(())
}

#[test]
fn keeps_the_stored_french_keys() -> Result<(), serde_json::Error> {
    let json = r#"{"months":{"JAN":{"name":"January","fixes":[{"name":"Rent"}]}},"dettes":[{"creancier":"Bank"}]}"#;
    let data = AppData::from_json(json)?;
    assert_eq!(data.debts[0].creditor, "Bank");
    assert_eq!(data.months["JAN"].fixed.len(), 1);
    let saved = data.to_json();
    assert!(saved.contains("\"creancier\"") && saved.contains("\"fixes\""));
    assert!(saved.contains("\"ponctuels\""));
    Ok(())
}

#[test]
fn named_categories_are_given_a_stable_identifier() -> Result<(), serde_json::Error> {
    let json = r#"{"months":{"JAN":{"name":"January","variables":[{"name":"Bread","category":"food"}]}},"categories":["food","home"]}"#;
    let mut data = AppData::from_json(json)?;
    let id = data.categories[0].id.clone();
    assert_eq!(data.months["JAN"].variables[0].category, id);
    assert_eq!(data.category_name(&id), "food");

    assert!(data.rename_category(&id, "groceries"));
    assert_eq!(
        data.category_name(&data.months["JAN"].variables[0].category),
        "groceries"
    );

    let again = AppData::from_json(&data.to_json())?;
    assert_eq!(again.categories, data.categories);
    assert_eq!(again.months["JAN"].variables[0].category, id);
    Ok(())
}

#[test]
fn a_category_cannot_take_the_name_of_another() {
    let mut data = AppData::new_empty();
    assert!(data.add_category("food"));
    assert!(!data.add_category("food"));
    assert!(data.add_category("home"));
    let home = data.categories[1].id.clone();
    assert!(!data.rename_category(&home, "food"));
    assert!(!data.rename_category(&home, "  "));
    assert!(data.rename_category(&home, "home"));
}

#[test]
fn deleting_a_category_clears_it_from_the_lines() {
    let mut data = AppData::new_empty();
    data.add_category("food");
    let id = data.categories[0].id.clone();
    if let Some(month) = data.months.get_mut("JAN") {
        month.variables.push(Line {
            category: id.clone(),
            ..Line::new("Bread")
        });
    }
    data.delete_category(&id);
    assert!(data.categories.is_empty());
    assert!(data.months["JAN"].variables[0].category.is_empty());
}

fn english(key: &str) -> String {
    match key {
        "cat_debt" => "Debt",
        "cat_credit_card" => "Credit card",
        "cat_food" => "Food",
        other => other,
    }
    .to_string()
}

#[test]
fn locked_categories_are_added_and_kept() {
    let mut data = AppData::new_empty();
    data.prepare_categories(english);
    let debt = data
        .categories
        .iter()
        .find(|c| c.kind == KIND_DEBT)
        .map(|c| c.id.clone());
    assert!(debt.is_some());
    assert!(data.categories.iter().any(|c| c.kind == KIND_CREDIT_CARD));

    let debt = debt.unwrap_or_default();
    data.delete_category(&debt);
    assert!(data.categories.iter().any(|c| c.id == debt));
    assert!(data.rename_category(&debt, "Dette"));

    let before = data.categories.clone();
    data.prepare_categories(english);
    assert_eq!(data.categories, before);
}

#[test]
fn starting_categories_are_added_once_and_never_replace_yours() {
    let mut data = AppData::new_empty();
    data.add_category("Food");
    data.add_category("Debts");
    data.prepare_categories(english);
    assert_eq!(
        data.categories.iter().filter(|c| c.name == "Food").count(),
        1
    );
    assert!(data.categories.iter().any(|c| c.name == "Debts"));
    assert!(data.categories.iter().any(|c| c.name == "cat_housing"));

    let housing = data
        .categories
        .iter()
        .find(|c| c.name == "cat_housing")
        .map(|c| c.id.clone());
    data.delete_category(&housing.unwrap_or_default());
    data.prepare_categories(english);
    assert!(!data.categories.iter().any(|c| c.name == "cat_housing"));
}

#[test]
fn a_category_with_the_name_of_a_locked_one_becomes_it() {
    let mut data = AppData::new_empty();
    data.add_category("debt");
    let id = data.categories[0].id.clone();
    data.prepare_categories(|key| {
        if key == "cat_debt" {
            "Debt".into()
        } else {
            english(key)
        }
    });
    let debt: Vec<_> = data
        .categories
        .iter()
        .filter(|c| c.kind == KIND_DEBT)
        .collect();
    assert_eq!(debt.len(), 1);
    assert_eq!(debt[0].id, id);
}

#[test]
fn projection_follows_the_first_line_and_the_increases() {
    let column = |delta_type: &str, delta_val| ProjectionColumn {
        delta_type: delta_type.into(),
        delta_val,
        ..Default::default()
    };
    let mut table = ProjectionConfig {
        columns: vec![column("fixed", 500.0), column("pct", 10.0)],
        brackets: vec![],
        n_brackets: 3,
    };
    table.set_start(0, 5000.0.into());
    table.set_start(1, 100.0.into());
    table.generate();
    let values = |t: &ProjectionConfig| -> Vec<Vec<f64>> {
        t.brackets
            .iter()
            .map(|b| b.values.iter().map(|v| v.to_f64()).collect())
            .collect()
    };
    assert_eq!(
        values(&table),
        [[5000.0, 100.0], [5500.0, 110.0], [6000.0, 121.0]]
    );

    table.set_cell(0, 0, 4000.0.into());
    table.brackets.push(table.next_line());
    table.generate();
    assert_eq!(table.columns[0].value.to_f64(), 4000.0);
    assert_eq!(table.brackets.len(), 4);
    assert_eq!(values(&table)[3], [5500.0, 133.1]);
}

use super::*;

// --- AppData (root)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppData {
    #[serde(default)]
    pub months: HashMap<String, Month>,
    #[serde(default)]
    #[serde(rename = "dettes")]
    pub debts: Vec<Debt>,
    #[serde(default)]
    #[serde(rename = "epargne")]
    pub savings: SavingsData,
    #[serde(default)]
    #[serde(rename = "frais")]
    pub expenses: Expenses,
    #[serde(default)]
    #[serde(rename = "viabilite")]
    pub projection: ProjectionConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
    /// Whether the starting categories were added, so that deleting one is final
    #[serde(default, skip_serializing_if = "is_false")]
    pub categories_seeded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vat_rates: Vec<VatRate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebates: Vec<Rebate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holdings: Vec<Holding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Member>,
    #[serde(default, skip_serializing_if = "Books::is_default")]
    pub books: Books,
    /// Unset in a profile written before the tabs became per profile
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<Tabs>,
    /// Unset in a profile written before the modes existed, which is a budget
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// Whether the tutorial opens with the profile, shown while unset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tutorial: Option<bool>,
    /// Paid on each debt during the other years
    #[serde(skip)]
    pub paid_elsewhere: HashMap<String, Money>,
    /// The months of the years other than the shown one
    #[serde(skip)]
    pub other_months: BTreeMap<i16, HashMap<String, Month>>,
}

pub(super) fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = jiff::Timestamp::now().as_nanosecond();
    format!("{now:x}-{:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

pub(super) fn fill(id: &mut String) {
    if id.is_empty() {
        *id = new_id();
    }
}

impl AppData {
    /// Give an identifier to each entry that two people could edit at once.
    pub fn assign_ids(&mut self) {
        for month in self.months.values_mut() {
            [
                &mut month.income,
                &mut month.withdrawals,
                &mut month.fixed,
                &mut month.variables,
            ]
            .into_iter()
            .flatten()
            .for_each(|line| fill(&mut line.id));
        }
        self.debts.iter_mut().for_each(|debt| fill(&mut debt.id));
        self.members.iter_mut().for_each(|m| fill(&mut m.id));
        self.rebates.iter_mut().for_each(|rule| fill(&mut rule.id));
        self.holdings.iter_mut().for_each(|h| fill(&mut h.id));
        self.savings.polls.iter_mut().for_each(|p| fill(&mut p.id));
        for list in &mut self.savings.wishlists {
            fill(&mut list.id);
            list.items.iter_mut().for_each(|item| fill(&mut item.id));
        }
        for project in &mut self.savings.savings {
            fill(&mut project.id);
            project.rows.iter_mut().for_each(|row| fill(&mut row.id));
        }
    }

    /// Date the lines and debts that differ from `before`, the copy last written.
    pub fn stamp(&mut self, before: &Self, now: u64) {
        fn mark<T: Clone + Serialize>(
            entry: &mut T,
            old: Option<&T>,
            add_new: bool,
            now: u64,
            modified: fn(&mut T) -> &mut u64,
        ) {
            let undated = |mut entry: T| {
                *modified(&mut entry) = 0;
                serde_json::to_value(entry).ok()
            };
            let changed = match old {
                Some(old) => undated(entry.clone()) != undated(old.clone()),
                None => add_new,
            };
            if changed {
                *modified(entry) = now;
            } else if let Some(old) = old {
                *modified(entry) = *modified(&mut old.clone());
            }
        }

        let lines: HashMap<&str, &Line> = before
            .months
            .values()
            .flat_map(|m| [&m.income, &m.withdrawals, &m.fixed, &m.variables])
            .flatten()
            .map(|line| (line.id.as_str(), line))
            .collect();
        // Lines from before identifiers would all pass for new ones
        let add_new = !lines.contains_key("");
        for line in self.lines_mut() {
            let old = lines.get(line.id.as_str()).copied();
            mark(line, old, add_new, now, |l| &mut l.modified);
        }
        let add_new = before.debts.iter().all(|d| !d.id.is_empty());
        for debt in &mut self.debts {
            let old = before.debts.iter().find(|d| d.id == debt.id);
            mark(debt, old, add_new, now, |d| &mut d.modified);
        }
    }

    pub fn new_empty() -> Self {
        let mut data = Self::default();
        for (i, &key) in MONTHS.iter().enumerate() {
            data.months.insert(
                key.to_string(),
                Month {
                    name: MNAMES[i].to_string(),
                    ..Default::default()
                },
            );
        }
        data
    }

    pub fn mode(&self) -> Mode {
        self.mode.unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        let mut data: Self = serde_json::from_str(s)?;
        data.normalize_categories();
        Ok(data)
    }

    fn lines_mut(&mut self) -> impl Iterator<Item = &mut Line> {
        self.months
            .values_mut()
            .flat_map(|month| {
                [
                    &mut month.income,
                    &mut month.withdrawals,
                    &mut month.fixed,
                    &mut month.variables,
                ]
            })
            .flatten()
    }

    /// Lines written before categories had an identifier hold the name of their category.
    fn normalize_categories(&mut self) {
        for line in self.lines_mut() {
            if !line.category.is_empty() && !is_category_id(&line.category) {
                line.category = Category::legacy(std::mem::take(&mut line.category)).id;
            }
        }
    }

    /// The category of a line: a line paying a debt belongs to the category of that debt.
    pub fn line_category<'a>(&'a self, line: &'a Line) -> &'a str {
        let Some(id) = line.debt_id.as_deref() else {
            return &line.category;
        };
        let kind = match self.debts.iter().find(|d| d.id == id) {
            Some(debt) if debt.kind == KIND_CREDIT_CARD => KIND_CREDIT_CARD,
            _ => KIND_DEBT,
        };
        self.categories
            .iter()
            .find(|c| c.kind == kind)
            .map_or(line.category.as_str(), |c| c.id.as_str())
    }

    /// The name of a category, empty when there is none.
    pub fn category_name(&self, id: &str) -> &str {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map_or("", |c| c.name.as_str())
    }

    fn sort_categories(&mut self) {
        self.categories.sort_by_key(|c| c.name.to_lowercase());
    }

    pub fn add_category(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.categories.iter().any(|c| c.name == name) {
            return false;
        }
        self.categories.push(Category::new(name));
        self.sort_categories();
        true
    }

    pub fn add_vat_rate(&mut self, name: &str, bp: u32) -> bool {
        let name = name.trim();
        if name.is_empty() || self.vat_rates.iter().any(|r| r.name == name) {
            return false;
        }
        self.vat_rates.push(VatRate {
            id: new_id(),
            name: name.to_string(),
            bp,
        });
        true
    }

    pub fn update_vat_rate(&mut self, id: &str, name: &str, bp: u32) -> bool {
        let name = name.trim();
        if name.is_empty() || self.vat_rates.iter().any(|r| r.id != id && r.name == name) {
            return false;
        }
        let Some(rate) = self.vat_rates.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        rate.name = name.to_string();
        rate.bp = bp;
        true
    }

    pub fn delete_vat_rate(&mut self, id: &str) {
        self.vat_rates.retain(|r| r.id != id);
        for category in self.categories.iter_mut().filter(|c| c.vat == id) {
            category.vat.clear();
        }
    }

    /// Without a rate, then each rate in turn, then without again.
    pub fn cycle_category_vat(&mut self, id: &str) -> bool {
        let Some(position) = self.categories.iter().position(|c| c.id == id) else {
            return false;
        };
        let current = &self.categories[position].vat;
        let next = match self.vat_rates.iter().position(|r| &r.id == current) {
            Some(i) => self.vat_rates.get(i + 1),
            None => self.vat_rates.first(),
        };
        self.categories[position].vat = next.map(|r| r.id.clone()).unwrap_or_default();
        true
    }

    /// The tax rate the amounts of a line include, in hundredths of a percent.
    pub fn line_vat_bp(&self, line: &Line) -> Option<u32> {
        if line.vat == NO_VAT {
            return None;
        }
        if let Some(rate) = self.vat_rates.iter().find(|r| r.id == line.vat) {
            return Some(rate.bp);
        }
        let id = self.line_category(line);
        let rate = &self.categories.iter().find(|c| c.id == id)?.vat;
        self.vat_rates.iter().find(|r| &r.id == rate).map(|r| r.bp)
    }

    /// The category default, then each rate in turn, then no tax, then the default again.
    pub fn cycle_line_vat(&self, current: &str) -> String {
        if current.is_empty() {
            return self
                .vat_rates
                .first()
                .map_or(NO_VAT.to_string(), |r| r.id.clone());
        }
        match self.vat_rates.iter().position(|r| r.id == current) {
            Some(i) => self
                .vat_rates
                .get(i + 1)
                .map_or(NO_VAT.to_string(), |r| r.id.clone()),
            None => String::new(),
        }
    }

    /// Text for the rate a line includes, starred when it overrides its category.
    pub fn line_vat_text(&self, line: &Line) -> String {
        let star = if line.vat.is_empty() { "" } else { " *" };
        match self.line_vat_bp(line) {
            Some(bp) => format!(
                "{} %{star}",
                VatRate {
                    id: String::new(),
                    name: String::new(),
                    bp
                }
                .percent_text()
            ),
            None => format!("—{star}"),
        }
    }

    pub fn set_category_budget(&mut self, id: &str, budget: Money) -> bool {
        let Some(category) = self.categories.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        category.budget = budget.max(Money::ZERO);
        true
    }

    pub fn rename_category(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.categories.iter().any(|c| c.id != id && c.name == name) {
            return false;
        }
        let Some(category) = self.categories.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        category.name = name.to_string();
        self.sort_categories();
        true
    }

    /// Make sure the locked categories exist, and give a new profile its starting categories once.
    pub fn prepare_categories(&mut self, translate: impl Fn(&str) -> String) {
        for (kind, key) in LOCKED {
            if self.categories.iter().any(|c| c.kind == kind) {
                continue;
            }
            let name = translate(key);
            let same_name =
                |c: &Category| c.kind.is_empty() && c.name.to_lowercase() == name.to_lowercase();
            match self.categories.iter_mut().find(|c| same_name(c)) {
                Some(existing) => existing.kind = kind.to_string(),
                None => self
                    .categories
                    .push(Category::seeded(&format!("kind:{kind}"), name, kind)),
            }
        }
        if !self.categories_seeded {
            for key in DEFAULT_CATEGORIES {
                let name = translate(key);
                if !self
                    .categories
                    .iter()
                    .any(|c| c.name.to_lowercase() == name.to_lowercase())
                {
                    self.categories
                        .push(Category::seeded(&format!("default:{key}"), name, ""));
                }
            }
            self.categories_seeded = true;
        }
        self.sort_categories();
    }

    pub fn delete_category(&mut self, id: &str) {
        if self.categories.iter().any(|c| c.id == id && c.locked()) {
            return;
        }
        self.categories.retain(|c| c.id != id);
        for line in self.lines_mut().filter(|l| l.category == id) {
            line.category.clear();
        }
    }
}

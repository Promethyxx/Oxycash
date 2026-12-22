use super::*;

pub(super) fn visible() -> bool {
    true
}

pub(super) fn hidden() -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Budget,
    Accounting,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Budget, Mode::Accounting];

    pub fn code(self) -> &'static str {
        match self {
            Mode::Budget => "budget",
            Mode::Accounting => "accounting",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.code() == code)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Mode::Budget => "mode_budget",
            Mode::Accounting => "mode_accounting",
        }
    }
}

/// Which tabs a profile shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    #[serde(default = "visible")]
    pub debts: bool,
    #[serde(default = "visible")]
    pub savings: bool,
    #[serde(default = "visible")]
    pub expenses: bool,
    #[serde(default = "visible")]
    pub projection: bool,
    #[serde(default = "visible")]
    pub rebates: bool,
    #[serde(default = "visible")]
    pub rates: bool,
    #[serde(default = "visible")]
    pub categories: bool,
    #[serde(default = "visible")]
    pub charts: bool,
    #[serde(default = "visible")]
    pub exercise: bool,
    #[serde(default = "hidden")]
    pub invoices: bool,
    #[serde(default = "hidden")]
    pub journal: bool,
}

impl Tabs {
    pub fn apply_mode(&mut self, mode: Mode) {
        let shown = mode == Mode::Budget;
        self.savings = shown;
        self.projection = shown;
        self.rebates = shown;
        self.invoices = !shown;
        self.journal = !shown;
    }
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            debts: true,
            savings: true,
            expenses: true,
            projection: true,
            rebates: true,
            rates: true,
            categories: true,
            charts: true,
            exercise: true,
            invoices: false,
            journal: false,
        }
    }
}

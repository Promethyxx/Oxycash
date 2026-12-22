use super::*;

// --- Sections
/// One of the four lists of a month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Section {
    #[default]
    Income,
    Withdrawals,
    Fixed,
    Variables,
}

impl Section {
    pub const ALL: [Self; 4] = [
        Self::Income,
        Self::Withdrawals,
        Self::Fixed,
        Self::Variables,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Income => "income",
            Self::Withdrawals => "withdrawals",
            Self::Fixed => "fixed",
            Self::Variables => "variables",
        }
    }

    /// The position the interface gives a section, the last one for anything else.
    pub fn at(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or(Self::Variables)
    }
}

/// An unknown name reads as income, which no rebate applies to.
impl From<String> for Section {
    fn from(key: String) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.key() == key)
            .unwrap_or_default()
    }
}

impl From<Section> for String {
    fn from(section: Section) -> Self {
        section.key().to_string()
    }
}

// --- Month
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Month {
    pub name: String,
    #[serde(default)]
    #[serde(rename = "revenus")]
    pub income: Vec<Line>,
    #[serde(default)]
    #[serde(rename = "retraits")]
    pub withdrawals: Vec<Line>,
    #[serde(default, rename = "fixes")]
    pub fixed: Vec<Line>,
    #[serde(default)]
    pub variables: Vec<Line>,
    /// The lines deleted from books, left out of every total
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<Cancelled>,
}

/// A deleted line, kept as a trace of the correction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cancelled {
    pub id: String,
    pub section: Section,
    pub line: Line,
    pub date: String, // YYYY-MM-DD
}

impl Month {
    pub fn section(&self, section: Section) -> &Vec<Line> {
        match section {
            Section::Income => &self.income,
            Section::Withdrawals => &self.withdrawals,
            Section::Fixed => &self.fixed,
            Section::Variables => &self.variables,
        }
    }

    pub fn section_mut(&mut self, section: Section) -> &mut Vec<Line> {
        match section {
            Section::Income => &mut self.income,
            Section::Withdrawals => &mut self.withdrawals,
            Section::Fixed => &mut self.fixed,
            Section::Variables => &mut self.variables,
        }
    }

    /// Keep the trace of a deleted line. A line that never held anything leaves none.
    pub fn cancel(&mut self, section: Section, line: Line, date: String) {
        if line.budget_total().is_zero() && line.payments.is_empty() {
            return;
        }
        self.cancelled.push(Cancelled {
            id: line.id.clone(),
            section,
            line,
            date,
        });
    }
}

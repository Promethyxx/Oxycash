use super::*;

// --- Projection
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectionColumn {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    #[serde(rename = "valeur")]
    pub value: Money,
    #[serde(default)]
    pub is_income: bool,
    #[serde(default = "default_fixed")]
    pub delta_type: String, // "fixed" | "pct"
    #[serde(default)]
    pub delta_val: f64,
}

pub(super) fn default_fixed() -> String {
    "fixed".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectionBracket {
    #[serde(rename = "valeurs")]
    pub values: Vec<Money>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectionConfig {
    #[serde(default)]
    #[serde(rename = "colonnes")]
    pub columns: Vec<ProjectionColumn>,
    #[serde(default)]
    #[serde(rename = "paliers")]
    pub brackets: Vec<ProjectionBracket>,
    #[serde(default = "default_n_brackets")]
    #[serde(rename = "n_paliers")]
    pub n_brackets: u32,
}

pub(super) fn default_n_brackets() -> u32 {
    5
}

impl Default for ProjectionConfig {
    fn default() -> Self {
        Self {
            columns: default_projection_columns(),
            brackets: vec![],
            n_brackets: 5,
        }
    }
}

impl ProjectionColumn {
    /// Value of the line under `previous`.
    pub fn next(&self, previous: Money) -> Money {
        let previous = previous.to_f64();
        Money::from(if self.delta_type == "pct" {
            previous * (1.0 + self.delta_val / 100.0)
        } else {
            previous + self.delta_val
        })
    }
}

impl ProjectionConfig {
    /// The line following the last one, or the starting amounts of an empty table.
    pub fn next_line(&self) -> ProjectionBracket {
        let values = self
            .columns
            .iter()
            .enumerate()
            .map(|(i, column)| match self.brackets.last() {
                Some(last) => column.next(last.values.get(i).copied().unwrap_or_default()),
                None => column.value,
            })
            .collect();
        ProjectionBracket { values }
    }

    /// Rebuild the table from its first line and the increase of each column.
    pub fn generate(&mut self) {
        let lines = if self.brackets.is_empty() {
            self.n_brackets as usize
        } else {
            self.brackets.len()
        };
        if let Some(first) = self.brackets.first() {
            for (column, value) in self.columns.iter_mut().zip(&first.values) {
                column.value = *value;
            }
        }
        self.brackets.clear();
        for _ in 0..lines {
            let line = self.next_line();
            self.brackets.push(line);
        }
    }

    pub fn set_cell(&mut self, line: usize, column: usize, value: Money) {
        let Some(bracket) = self.brackets.get_mut(line) else {
            return;
        };
        if bracket.values.len() <= column {
            bracket.values.resize(column + 1, Money::ZERO);
        }
        bracket.values[column] = value;
        if line == 0
            && let Some(column) = self.columns.get_mut(column)
        {
            column.value = value;
        }
    }

    /// The starting amount of a column, also shown in the first line.
    pub fn set_start(&mut self, column: usize, value: Money) {
        if let Some(c) = self.columns.get_mut(column) {
            c.value = value;
            self.set_cell(0, column, value);
        }
    }
}

pub(super) fn default_projection_columns() -> Vec<ProjectionColumn> {
    vec![
        ProjectionColumn {
            name: "Salaire".into(),
            value: Money::ZERO,
            is_income: true,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Loyer".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Assurance".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Frais min.".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Tax/mo".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "pct".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Subside".into(),
            value: Money::ZERO,
            is_income: true,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
    ]
}

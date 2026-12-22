//! A financial year may start in any month, while the months stay filed by calendar year.
use crate::model::Books;

impl Books {
    /// The calendar year in which the financial year holding this month begins.
    pub fn exercise_of(&self, year: i16, month: usize) -> i16 {
        if month + 1 >= usize::from(self.start_month()) {
            year
        } else {
            year - 1
        }
    }

    /// The twelve months of a financial year, as calendar year and month index.
    pub fn months_of(&self, exercise: i16) -> impl Iterator<Item = (i16, usize)> {
        let first = usize::from(self.start_month()) - 1;
        (first..first + 12).map(move |m| (exercise + (m / 12) as i16, m % 12))
    }

    pub fn exercise_label(&self, exercise: i16) -> String {
        if self.start_month() == 1 {
            exercise.to_string()
        } else {
            format!("{exercise}/{}", exercise + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_year_from_august_spans_two_calendar_years() {
        let books = Books { fiscal_start: 8 };
        assert_eq!(books.exercise_of(2026, 7), 2026);
        assert_eq!(books.exercise_of(2027, 6), 2026);
        let months: Vec<_> = books.months_of(2026).collect();
        assert_eq!(months.first(), Some(&(2026, 7)));
        assert_eq!(months.last(), Some(&(2027, 6)));
        assert_eq!(books.exercise_label(2026), "2026/2027");
        assert_eq!(Books::default().exercise_label(2026), "2026");
    }
}

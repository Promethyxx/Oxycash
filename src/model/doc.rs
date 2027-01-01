//! The name of the document of a profile for a year.

/// The year of the data written before years existed, kept in the profile file.
pub const BASE_YEAR: i16 = 2026;

/// The name under which a year of a profile is stored and synchronised.
pub fn doc(slug: &str, year: i16) -> String {
    if year == BASE_YEAR {
        slug.to_string()
    } else {
        format!("{slug}-{year}")
    }
}

/// The profile and the year behind a document name. Slugs never hold a `-`.
pub fn split_doc(doc: &str) -> (&str, i16) {
    doc.rsplit_once('-')
        .and_then(|(slug, year)| Some((slug, year.parse().ok()?)))
        .unwrap_or((doc, BASE_YEAR))
}

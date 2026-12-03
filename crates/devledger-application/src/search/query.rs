/// The most terms a query can have; extra words are ignored.
pub const MAX_TERMS: usize = 8;
/// The longest a single term can be, in characters.
pub const MAX_TERM_CHARS: usize = 64;

/// What a person typed into a search box, reduced to plain words.
///
/// Every word must match (as the start of a word, so "decis" finds
/// "decision"). Operators, quotes and punctuation have no special meaning:
/// the text is only ever treated as words, so no input can break or change
/// the search expression the store builds from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    terms: Vec<String>,
}

impl SearchQuery {
    /// `None` if the text holds nothing searchable (empty, or only
    /// punctuation).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let terms: Vec<String> = raw
            .split_whitespace()
            .filter(|word| word.chars().any(char::is_alphanumeric))
            .take(MAX_TERMS)
            .map(|word| word.chars().take(MAX_TERM_CHARS).collect())
            .collect();
        (!terms.is_empty()).then_some(Self { terms })
    }

    #[must_use]
    pub fn terms(&self) -> &[String] {
        &self.terms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_terms() {
        let q = SearchQuery::parse("  use   SQLite\tnow ").unwrap();
        assert_eq!(q.terms(), ["use", "SQLite", "now"]);
    }

    #[test]
    fn nothing_searchable_is_none() {
        for text in ["", "   ", "\"", "- * :", "()", "\n"] {
            assert_eq!(SearchQuery::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn punctuation_inside_a_word_is_kept_for_the_store_to_neutralise() {
        let q = SearchQuery::parse("\"quoted\" AND foo-bar NEAR(").unwrap();
        assert_eq!(q.terms(), ["\"quoted\"", "AND", "foo-bar", "NEAR("]);
    }

    #[test]
    fn the_number_and_length_of_terms_are_bounded() {
        let many = (0..20)
            .map(|i| format!("w{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(SearchQuery::parse(&many).unwrap().terms().len(), MAX_TERMS);
        let long = "é".repeat(500);
        let q = SearchQuery::parse(&long).unwrap();
        assert_eq!(q.terms()[0].chars().count(), MAX_TERM_CHARS);
    }
}

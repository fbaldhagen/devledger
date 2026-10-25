//! Small wording helpers shared by pure presentation logic.

/// "1 commit", "2 commits".
pub fn count(n: u32, singular: &str) -> String {
    if n == 1 {
        format!("{n} {singular}")
    } else {
        format!("{n} {singular}s")
    }
}

/// Capitalises the first letter and ends with a full stop.
pub fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out: String = first.to_uppercase().collect();
    out.push_str(chars.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_pluralise() {
        assert_eq!(count(0, "commit"), "0 commits");
        assert_eq!(count(1, "commit"), "1 commit");
        assert_eq!(count(2, "commit"), "2 commits");
    }

    #[test]
    fn sentence_handles_edge_cases() {
        assert_eq!(sentence(""), "");
        assert_eq!(sentence("already done."), "Already done.");
        assert_eq!(sentence("élan"), "Élan.");
    }
}

//! Reading the `next` address out of an HTTP `Link` header (RFC 8288).

/// Finds the target of the first link whose `rel` includes `next`, across
/// every `Link` header value of a response.
pub(super) fn next_link<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<String> {
    values.into_iter().find_map(next_in_value)
}

fn next_in_value(value: &str) -> Option<String> {
    let mut rest = value;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let end = after.find('>')?;
        let target = &after[..end];
        let tail = &after[end + 1..];
        // Parameters run until the next link, which always starts with `<`.
        let (params, remainder) = tail.split_at(tail.find('<').unwrap_or(tail.len()));
        if has_next_relation(params) {
            return Some(target.to_owned());
        }
        rest = remainder;
    }
    None
}

fn has_next_relation(params: &str) -> bool {
    params.split(';').any(|param| {
        param.split_once('=').is_some_and(|(key, value)| {
            key.trim().eq_ignore_ascii_case("rel")
                && value
                    .trim()
                    .trim_matches(|c| c == '"' || c == ',' || c == ' ')
                    .split_whitespace()
                    .any(|relation| relation.eq_ignore_ascii_case("next"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_next_among_several_relations() {
        let header = r#"<https://api.example/r?page=2>; rel="next", <https://api.example/r?page=9>; rel="last""#;
        assert_eq!(
            next_link([header]).as_deref(),
            Some("https://api.example/r?page=2")
        );
    }

    #[test]
    fn next_need_not_come_first_and_the_last_page_has_none() {
        let middle = r#"<https://a/r?page=1>; rel="prev", <https://a/r?page=3>; rel="next", <https://a/r?page=5>; rel="last", <https://a/r?page=1>; rel="first""#;
        assert_eq!(next_link([middle]).as_deref(), Some("https://a/r?page=3"));

        let last = r#"<https://a/r?page=1>; rel="prev", <https://a/r?page=1>; rel="first""#;
        assert_eq!(next_link([last]), None);
    }

    #[test]
    fn handles_odd_spacing_quoting_case_and_extra_parameters() {
        assert_eq!(
            next_link([r"<https://a/x>;REL=next"]).as_deref(),
            Some("https://a/x")
        );
        assert_eq!(
            next_link([r#"<https://a/x> ; title="t" ; rel="Next last""#]).as_deref(),
            Some("https://a/x")
        );
    }

    #[test]
    fn a_target_may_contain_commas() {
        assert_eq!(
            next_link([r#"<https://a/x?q=1,2>; rel="next""#]).as_deref(),
            Some("https://a/x?q=1,2")
        );
    }

    #[test]
    fn looks_across_repeated_headers_and_ignores_garbage() {
        assert_eq!(
            next_link([
                r#"<https://a/1>; rel="prev""#,
                r#"<https://a/2>; rel="next""#
            ])
            .as_deref(),
            Some("https://a/2")
        );
        for junk in ["", "garbage", "<unterminated; rel=\"next\"", "rel=\"next\""] {
            assert_eq!(next_link([junk]), None, "{junk}");
        }
        // `nextish` is not `next`.
        assert_eq!(next_link([r#"<https://a/x>; rel="nextish""#]), None);
    }
}

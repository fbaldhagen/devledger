//! Where a page's action buttons go and how they look (ADR 0036).
//!
//! The rules are the usual desktop ones: the one *primary* action is the
//! rightmost and the only filled button; *secondary* actions sit to its left
//! and stay plain; a *destructive* action is set apart from the others (a
//! rule between them) and is quiet until pointed at, so it is hard to hit by
//! accident. This module only decides; `components/action_bar.rs` draws.

/// What a button is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The action the page exists for (Save).
    Primary,
    /// Any other safe action (Edit, Cancel).
    Secondary,
    /// An action that throws something away (Delete).
    Destructive,
}

/// The CSS classes a button of `role` carries. They replace whatever the
/// button had, so a button's look follows its role and nothing else.
#[must_use]
pub const fn classes(role: Role) -> &'static [&'static str] {
    match role {
        Role::Primary => &["suggested-action"],
        Role::Secondary => &[],
        Role::Destructive => &["flat", "dl-destructive"],
    }
}

/// The order buttons are drawn in, as indexes into the roles given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrangement {
    /// Indexes into the input, left to right.
    pub order: Vec<usize>,
    /// A rule is drawn after the button at this position in `order`
    /// (separating the destructive buttons from the rest); `None` if either
    /// group is empty.
    pub rule_after: Option<usize>,
}

/// Puts destructive buttons first (leftmost, apart), then secondary ones in
/// the order given, then the primary ones last (rightmost). Within a role the
/// caller's order is kept.
#[must_use]
pub fn arrange(roles: &[Role]) -> Arrangement {
    let of = |wanted: Role| roles.iter().enumerate().filter(move |(_, r)| **r == wanted);
    let destructive: Vec<usize> = of(Role::Destructive).map(|(i, _)| i).collect();
    let rest: Vec<usize> = of(Role::Secondary)
        .chain(of(Role::Primary))
        .map(|(i, _)| i)
        .collect();
    let rule_after = if destructive.is_empty() || rest.is_empty() {
        None
    } else {
        Some(destructive.len() - 1)
    };
    Arrangement {
        order: destructive.into_iter().chain(rest).collect(),
        rule_after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Role::{Destructive, Primary, Secondary};

    #[test]
    fn the_primary_action_is_rightmost_and_delete_is_apart_on_the_left() {
        // Edit, Delete as the reader has them.
        let a = arrange(&[Secondary, Destructive]);
        assert_eq!(a.order, vec![1, 0]);
        assert_eq!(a.rule_after, Some(0));
        // Cancel, Save as the editor has them, and in the wrong order.
        let a = arrange(&[Primary, Secondary]);
        assert_eq!(a.order, vec![1, 0]);
        assert_eq!(a.rule_after, None);
    }

    #[test]
    fn a_rule_is_drawn_only_between_two_non_empty_groups() {
        assert_eq!(arrange(&[Destructive]).rule_after, None);
        assert_eq!(arrange(&[Secondary]).rule_after, None);
        assert_eq!(arrange(&[]).rule_after, None);
        let a = arrange(&[Primary, Destructive, Destructive, Secondary]);
        assert_eq!(a.order, vec![1, 2, 3, 0]);
        assert_eq!(a.rule_after, Some(1));
    }

    #[test]
    fn within_a_role_the_callers_order_is_kept() {
        let a = arrange(&[Secondary, Secondary, Secondary]);
        assert_eq!(a.order, vec![0, 1, 2]);
    }

    #[test]
    fn only_the_primary_button_is_filled_and_only_delete_is_red() {
        assert_eq!(classes(Role::Primary), ["suggested-action"]);
        assert!(classes(Role::Secondary).is_empty());
        assert!(classes(Role::Destructive).contains(&"dl-destructive"));
        // Never the loud theme class: a delete button must not be a filled red block.
        assert!(!classes(Role::Destructive).contains(&"destructive-action"));
    }
}

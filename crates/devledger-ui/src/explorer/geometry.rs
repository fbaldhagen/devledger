//! Geometry of one graph row, independent of any drawing API.
//!
//! Positions are in *lane units* horizontally and in *fractions of the row*
//! vertically (0 = top edge, 0.5 = the commit's dot, 1 = bottom edge). The
//! renderer converts them to pixels, so this logic is fully unit-testable.

use devledger_domain::git::graph::GraphRow;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub lane: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub from: Point,
    pub to: Point,
    pub color: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    pub lane: f64,
    pub color: u16,
    /// Merge commits are drawn hollow.
    pub hollow: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowShapes {
    pub lines: Vec<Line>,
    pub node: Node,
    /// Lanes that did not fit under the cap; drawn as "+N".
    pub hidden_lanes: u16,
}

/// Horizontal space of one lane when there is room for it.
pub const LANE_WIDTH: f64 = 14.0;
/// Narrowest a lane is squeezed to before lanes are folded instead.
pub const MIN_LANE_WIDTH: f64 = 7.0;
/// Space kept left and right of the lanes.
pub const GRAPH_PADDING: f64 = 10.0;
/// Room for the "+N" mark that stands for folded lanes.
pub const FOLD_MARK_WIDTH: f64 = 26.0;
/// The graph column may use at most this share of the history column, so the
/// subjects always keep most of the width.
const GRAPH_SHARE: f64 = 0.3;
/// ...but never less than this, so a narrow window still shows a few lanes.
const MIN_GRAPH_BUDGET: f64 = 120.0;

/// How wide the graph column is and how its lanes are spaced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphMetrics {
    /// Distance between neighbouring lanes.
    pub lane_width: f64,
    /// Lanes drawn separately; any beyond this are folded into the last one.
    pub lane_cap: u16,
    /// Width of the whole graph column, padding and fold mark included.
    pub width: f64,
}

/// Chooses lane spacing and the lane cap for a history `widest` lanes wide in
/// a column `available` pixels wide.
///
/// With room, lanes keep their full spacing. When the history is wider than
/// the budget allows, lanes are first squeezed together (down to
/// [`MIN_LANE_WIDTH`]) so that every branch stays visible; only if that still
/// does not fit are the outermost lanes folded.
#[must_use]
pub fn graph_metrics(widest: u16, available: f64) -> GraphMetrics {
    let lanes = widest.max(1);
    let budget = (available.max(0.0) * GRAPH_SHARE).max(MIN_GRAPH_BUDGET);
    let room = budget - 2.0 * GRAPH_PADDING;
    let wanted = f64::from(lanes);

    if wanted * LANE_WIDTH <= room {
        return GraphMetrics {
            lane_width: LANE_WIDTH,
            lane_cap: lanes,
            width: 2.0 * GRAPH_PADDING + wanted * LANE_WIDTH,
        };
    }
    let squeezed = room / wanted;
    if squeezed >= MIN_LANE_WIDTH {
        return GraphMetrics {
            lane_width: squeezed,
            lane_cap: lanes,
            width: 2.0 * GRAPH_PADDING + wanted * squeezed,
        };
    }
    // `fit` is a small whole number (at least 1, and below `lanes`, a u16).
    let fit = ((room - FOLD_MARK_WIDTH) / MIN_LANE_WIDTH).floor().max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cap = (fit as u16).min(lanes);
    GraphMetrics {
        lane_width: MIN_LANE_WIDTH,
        lane_cap: cap,
        width: 2.0 * GRAPH_PADDING + f64::from(cap) * MIN_LANE_WIDTH + FOLD_MARK_WIDTH,
    }
}

/// Radius of a commit dot: full size with roomy lanes, smaller when squeezed
/// so neighbouring dots do not touch.
#[must_use]
pub fn node_radius(lane_width: f64) -> f64 {
    (lane_width * 0.32).clamp(3.0, 4.5)
}

/// Row height used when the text is small; also the minimum.
pub const MIN_ROW_HEIGHT: f64 = 26.0;
/// Space kept above and below the text of a row.
const ROW_TEXT_PADDING: f64 = 6.0;

/// Height of a graph row for text that is `text_height` pixels tall.
///
/// Rows must be tall enough for the user's font size (a larger system font or
/// text-scaling factor would otherwise clip), and every row has the same
/// height so graph lines meet exactly at row borders.
#[must_use]
pub fn row_height(text_height: i32) -> f64 {
    (f64::from(text_height.max(0)) + 2.0 * ROW_TEXT_PADDING).max(MIN_ROW_HEIGHT)
}

/// Turns a layout row into lines and a node, showing at most `lane_cap` lanes.
///
/// Lanes at or beyond the cap are folded into the last visible lane, and the
/// row reports how many lanes are hidden so the renderer can say "+N".
#[must_use]
pub fn shapes(row: &GraphRow, is_merge: bool, lane_cap: u16) -> RowShapes {
    let cap = lane_cap.max(1);
    let visible = |lane: u16| f64::from(lane.min(cap - 1));
    let node_lane = visible(row.node.lane);

    let mut lines = Vec::with_capacity(row.incoming.len() + row.passing.len() + row.outgoing.len());
    for lane in &row.incoming {
        lines.push(Line {
            from: Point {
                lane: visible(lane.lane),
                y: 0.0,
            },
            to: Point {
                lane: node_lane,
                y: 0.5,
            },
            color: lane.color,
        });
    }
    for lane in &row.passing {
        let x = visible(lane.lane);
        lines.push(Line {
            from: Point { lane: x, y: 0.0 },
            to: Point { lane: x, y: 1.0 },
            color: lane.color,
        });
    }
    for edge in &row.outgoing {
        lines.push(Line {
            from: Point {
                lane: node_lane,
                y: 0.5,
            },
            to: Point {
                lane: visible(edge.to.lane),
                y: 1.0,
            },
            color: edge.to.color,
        });
    }

    RowShapes {
        lines,
        node: Node {
            lane: node_lane,
            color: row.node.color,
            hollow: is_merge,
        },
        hidden_lanes: row.width.saturating_sub(cap),
    }
}

#[cfg(test)]
// Positions are assigned (never computed) as exactly representable values
// such as 0.5 and 2.0, so exact comparison is correct here.
#[allow(clippy::float_cmp)]
mod tests {
    use devledger_domain::common::Timestamp;
    use devledger_domain::git::graph::CommitGraph;
    use devledger_domain::git::{CommitId, CommitSummary};

    use super::*;

    fn id(n: usize) -> CommitId {
        CommitId::parse(&format!("{n:040x}")).unwrap()
    }

    fn rows(history: &[(usize, &[usize])]) -> Vec<(GraphRow, bool)> {
        let mut graph = CommitGraph::new();
        graph.append(
            history
                .iter()
                .map(|(n, parents)| CommitSummary {
                    id: id(*n),
                    parents: parents.iter().map(|p| id(*p)).collect(),
                    author_name: String::new(),
                    authored_at: Timestamp::from_unix_millis(0),
                    committed_at: Timestamp::from_unix_millis(0),
                    subject: String::new(),
                })
                .collect(),
        );
        graph
            .rows()
            .iter()
            .cloned()
            .zip(graph.commits().iter().map(CommitSummary::is_merge))
            .collect()
    }

    #[test]
    fn dots_shrink_with_the_lanes_but_stay_visible() {
        assert_eq!(node_radius(LANE_WIDTH), 4.48);
        assert_eq!(node_radius(MIN_LANE_WIDTH), 3.0);
        assert_eq!(node_radius(100.0), 4.5);
        assert_eq!(node_radius(0.0), 3.0);
    }

    #[test]
    fn a_few_lanes_keep_their_full_spacing() {
        let metrics = graph_metrics(3, 1000.0);
        assert_eq!(metrics.lane_width, LANE_WIDTH);
        assert_eq!(metrics.lane_cap, 3);
        assert_eq!(metrics.width, 2.0 * GRAPH_PADDING + 3.0 * LANE_WIDTH);
        assert!(metrics.lane_cap >= 3);
    }

    #[test]
    fn a_wide_history_squeezes_lanes_before_folding_any() {
        // 540 px column -> 162 px budget -> 142 px of lanes.
        let metrics = graph_metrics(20, 540.0);
        assert_eq!(metrics.lane_cap, 20, "every lane stays visible");
        assert!(metrics.lane_width < LANE_WIDTH);
        assert!(metrics.lane_width >= MIN_LANE_WIDTH);
    }

    #[test]
    fn only_a_very_wide_history_folds_lanes() {
        let metrics = graph_metrics(60, 540.0);
        assert!(metrics.lane_cap < 60);
        assert_eq!(metrics.lane_width, MIN_LANE_WIDTH);
        // 142 px of lanes, 26 for the mark, 7 per lane: 16 lanes.
        assert_eq!(metrics.lane_cap, 16);
    }

    #[test]
    fn lanes_squeezed_to_exactly_the_minimum_are_still_all_shown() {
        // 1000 px -> 300 px budget -> 280 px of lanes = 40 lanes at 7 px.
        let metrics = graph_metrics(40, 1000.0);
        assert_eq!(metrics.lane_cap, 40);
        assert_eq!(metrics.lane_width, MIN_LANE_WIDTH);
        let one_more = graph_metrics(41, 1000.0);
        assert!(one_more.lane_cap < 41, "one lane more must fold");
    }

    #[test]
    fn folding_makes_room_for_the_mark() {
        // 16 lanes of 7 px, the mark, and the padding on both sides.
        let metrics = graph_metrics(60, 540.0);
        assert_eq!(
            metrics.width,
            2.0 * GRAPH_PADDING + 16.0 * MIN_LANE_WIDTH + FOLD_MARK_WIDTH
        );
    }

    #[test]
    fn the_graph_never_takes_more_than_its_share_of_the_column() {
        for available in [300.0, 540.0, 800.0, 1400.0, 2500.0] {
            let budget = (available * GRAPH_SHARE).max(MIN_GRAPH_BUDGET);
            for widest in [0_u16, 1, 2, 5, 10, 17, 24, 40, 200, u16::MAX] {
                let metrics = graph_metrics(widest, available);
                assert!(
                    metrics.width <= budget + 1e-9,
                    "{widest} lanes in {available}px: {} > {budget}",
                    metrics.width
                );
                assert!(metrics.lane_cap >= 1);
                assert!(metrics.lane_cap <= widest.max(1));
                assert!(metrics.lane_width >= MIN_LANE_WIDTH);
                assert!(metrics.lane_width <= LANE_WIDTH);
            }
        }
    }

    #[test]
    fn a_tiny_or_nonsense_column_still_gets_a_usable_graph() {
        for available in [0.0, -50.0, 10.0] {
            let metrics = graph_metrics(5, available);
            assert!(metrics.lane_cap >= 1);
            assert!(metrics.width > 0.0);
        }
    }

    #[test]
    fn rows_never_get_shorter_than_the_minimum() {
        assert_eq!(row_height(0), MIN_ROW_HEIGHT);
        assert_eq!(row_height(-5), MIN_ROW_HEIGHT);
        assert_eq!(row_height(14), MIN_ROW_HEIGHT);
    }

    #[test]
    fn rows_grow_with_larger_text() {
        // 20 px of text plus 6 px above and below.
        assert_eq!(row_height(20), 32.0);
        assert!(row_height(40) > row_height(20));
    }

    #[test]
    fn a_linear_commit_has_a_line_in_and_a_line_out() {
        let rows = rows(&[(1, &[2]), (2, &[3]), (3, &[])]);
        let middle = shapes(&rows[1].0, false, 10);

        assert_eq!(middle.lines.len(), 2);
        assert!(
            middle
                .lines
                .iter()
                .any(|l| l.from.y == 0.0 && l.to.y == 0.5)
        );
        assert!(
            middle
                .lines
                .iter()
                .any(|l| l.from.y == 0.5 && l.to.y == 1.0)
        );
        assert!(!middle.node.hollow);
        assert_eq!(middle.hidden_lanes, 0);
    }

    #[test]
    fn a_branch_tip_has_no_line_above_and_a_root_none_below() {
        let rows = rows(&[(1, &[2]), (2, &[])]);
        assert!(
            shapes(&rows[0].0, false, 10)
                .lines
                .iter()
                .all(|l| l.to.y > 0.5 || l.from.y >= 0.5)
        );
        assert!(
            shapes(&rows[1].0, false, 10)
                .lines
                .iter()
                .all(|l| l.to.y <= 0.5)
        );
    }

    #[test]
    fn merges_are_hollow_and_fan_out_to_both_parents() {
        let rows = rows(&[(1, &[2, 3]), (2, &[4]), (3, &[4]), (4, &[])]);
        let merge = shapes(&rows[0].0, rows[0].1, 10);

        assert!(merge.node.hollow);
        let outgoing: Vec<_> = merge.lines.iter().filter(|l| l.from.y == 0.5).collect();
        assert_eq!(outgoing.len(), 2);
        assert_eq!(outgoing[0].to.lane, 0.0);
        assert_eq!(outgoing[1].to.lane, 1.0);
        assert_ne!(
            outgoing[0].color, outgoing[1].color,
            "each branch has its own colour"
        );
    }

    #[test]
    fn passing_lanes_run_the_full_height() {
        let rows = rows(&[(1, &[2, 3]), (2, &[4]), (3, &[4]), (4, &[])]);
        let second = shapes(&rows[1].0, false, 10);
        let passing: Vec<_> = second
            .lines
            .iter()
            .filter(|l| l.from.y == 0.0 && l.to.y == 1.0)
            .collect();
        assert_eq!(passing.len(), 1);
        assert_eq!(passing[0].from.lane, 1.0);
    }

    #[test]
    fn lanes_beyond_the_cap_fold_into_the_last_visible_lane() {
        // Five branch tips with *different* parents need five concurrent lanes.
        let rows = rows(&[
            (1, &[11]),
            (2, &[12]),
            (3, &[13]),
            (4, &[14]),
            (5, &[15]),
            (11, &[]),
            (12, &[]),
            (13, &[]),
            (14, &[]),
            (15, &[]),
        ]);
        let fifth_tip = shapes(&rows[4].0, false, 3);

        assert_eq!(rows[4].0.node.lane, 4, "the layout itself is uncapped");
        assert_eq!(fifth_tip.node.lane, 2.0, "clamped to the last visible lane");
        assert_eq!(fifth_tip.hidden_lanes, 5 - 3);
        assert!(
            fifth_tip
                .lines
                .iter()
                .all(|l| l.from.lane <= 2.0 && l.to.lane <= 2.0)
        );
    }

    #[test]
    fn a_cap_of_zero_still_draws_one_lane() {
        let rows = rows(&[(1, &[])]);
        assert_eq!(shapes(&rows[0].0, false, 0).node.lane, 0.0);
    }
}

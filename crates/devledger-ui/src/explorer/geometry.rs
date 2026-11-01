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

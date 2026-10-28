//! Lane layout for the commit graph.
//!
//! Input is history in *topological order* (every commit before its
//! parents), as `git log --topo-order` produces. Output is, for each commit,
//! exactly what a renderer needs to draw that row: which lane the commit sits
//! in, which lanes run straight through, which lanes join it from above, and
//! where its parent edges go below.
//!
//! The layout is incremental: it keeps the set of "open" lanes (each waiting
//! for a particular parent commit) between pages, so appending page two gives
//! the same rows as laying out both pages at once.
//!
//! Lanes are reused: when a branch ends (its tip is merged or it reaches its
//! base) its column is freed for the next branch, which keeps graphs narrow.
//! The layout never limits width; renderers clip at a lane cap and show a
//! "+N more" indicator.
//!
//! The drawn graph always preserves real parent relationships; only the
//! placement is a choice.

use super::{CommitId, CommitSummary};

/// A lane position plus a colour index. Colours are stable for the life of a
/// lane; renderers take them modulo their palette size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneRef {
    pub lane: u16,
    pub color: u16,
}

/// An edge from a commit to one of its parents, ending in `to` at the bottom
/// of the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParentEdge {
    pub to: LaneRef,
    /// The first parent continues the branch; others are merged-in lines.
    pub is_first_parent: bool,
}

/// What to draw for one commit row.
///
/// The row is a vertical band. Lines in `incoming` run from the top of the
/// band to the commit's dot, `passing` lines run top to bottom, and
/// `outgoing` lines run from the dot to the bottom of the band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRow {
    pub node: LaneRef,
    pub incoming: Box<[LaneRef]>,
    pub passing: Box<[LaneRef]>,
    pub outgoing: Box<[ParentEdge]>,
    /// Number of lanes needed to draw this row (highest lane index + 1).
    pub width: u16,
}

#[derive(Debug, Clone)]
struct Slot {
    waiting_for: CommitId,
    color: u16,
}

/// Incremental lane assignment.
#[derive(Debug, Clone, Default)]
pub struct GraphLayout {
    lanes: Vec<Option<Slot>>,
    next_color: u16,
}

impl GraphLayout {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lays out the next commit. Commits must arrive children-first.
    pub fn push(&mut self, id: &CommitId, parents: &[CommitId]) -> GraphRow {
        // Lanes whose open edge ends at this commit.
        let incoming_lanes: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.as_ref().is_some_and(|s| s.waiting_for == *id))
            .map(|(index, _)| index)
            .collect();

        let incoming: Vec<LaneRef> = incoming_lanes
            .iter()
            .map(|&index| LaneRef {
                lane: lane_id(index),
                color: self.color_of(index),
            })
            .collect();

        // The commit takes the leftmost lane that was waiting for it, or opens
        // a new lane when nothing was (a branch tip).
        let node = if let Some(&first) = incoming.first() {
            first
        } else {
            let index = self.first_free();
            LaneRef {
                lane: lane_id(index),
                color: self.fresh_color(),
            }
        };

        for &index in &incoming_lanes {
            self.lanes[index] = None;
        }

        // Everything still open continues through this row untouched.
        let passing: Vec<LaneRef> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.is_some())
            .map(|(index, _)| LaneRef {
                lane: lane_id(index),
                color: self.color_of(index),
            })
            .collect();

        let mut outgoing = Vec::with_capacity(parents.len());
        for (position, parent) in parents.iter().enumerate() {
            let is_first_parent = position == 0;
            let existing = self
                .lanes
                .iter()
                .position(|slot| slot.as_ref().is_some_and(|s| s.waiting_for == *parent));
            let to = if let Some(index) = existing {
                // Another branch already leads to this parent: join its lane.
                LaneRef {
                    lane: lane_id(index),
                    color: self.color_of(index),
                }
            } else {
                let (index, color) = if is_first_parent {
                    (usize::from(node.lane), node.color)
                } else {
                    (self.first_free(), self.fresh_color())
                };
                self.occupy(index, parent.clone(), color);
                LaneRef {
                    lane: lane_id(index),
                    color,
                }
            };
            outgoing.push(ParentEdge {
                to,
                is_first_parent,
            });
        }

        let widest = incoming
            .iter()
            .chain(&passing)
            .chain(std::iter::once(&node))
            .map(|lane| lane.lane)
            .chain(outgoing.iter().map(|edge| edge.to.lane))
            .max()
            .unwrap_or(0);

        GraphRow {
            node,
            incoming: incoming.into_boxed_slice(),
            passing: passing.into_boxed_slice(),
            outgoing: outgoing.into_boxed_slice(),
            width: widest + 1,
        }
    }

    /// Lanes currently waiting for a parent that has not been laid out yet.
    #[must_use]
    pub fn open_lanes(&self) -> usize {
        self.lanes.iter().filter(|slot| slot.is_some()).count()
    }

    fn color_of(&self, index: usize) -> u16 {
        self.lanes[index].as_ref().map_or(0, |slot| slot.color)
    }

    fn first_free(&self) -> usize {
        self.lanes
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.lanes.len())
    }

    fn fresh_color(&mut self) -> u16 {
        let color = self.next_color;
        self.next_color = self.next_color.wrapping_add(1);
        color
    }

    fn occupy(&mut self, index: usize, waiting_for: CommitId, color: u16) {
        if index >= self.lanes.len() {
            self.lanes.resize(index + 1, None);
        }
        self.lanes[index] = Some(Slot { waiting_for, color });
    }
}

fn lane_id(index: usize) -> u16 {
    u16::try_from(index).unwrap_or(u16::MAX)
}

/// Loaded history together with its graph rows.
#[derive(Debug, Clone, Default)]
pub struct CommitGraph {
    commits: Vec<CommitSummary>,
    rows: Vec<GraphRow>,
    layout: GraphLayout,
    widest: u16,
}

impl CommitGraph {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends the next page of history (children before parents).
    pub fn append(&mut self, page: Vec<CommitSummary>) {
        self.commits.reserve(page.len());
        self.rows.reserve(page.len());
        for commit in page {
            let row = self.layout.push(&commit.id, &commit.parents);
            self.widest = self.widest.max(row.width);
            self.rows.push(row);
            self.commits.push(commit);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.commits.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commits.is_empty()
    }

    #[must_use]
    pub fn commits(&self) -> &[CommitSummary] {
        &self.commits
    }

    #[must_use]
    pub fn rows(&self) -> &[GraphRow] {
        &self.rows
    }

    /// Widest row so far, in lanes.
    #[must_use]
    pub fn widest(&self) -> u16 {
        self.widest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::Timestamp;

    fn id(n: usize) -> CommitId {
        CommitId::parse(&format!("{n:040x}")).unwrap()
    }

    fn commit(n: usize, parents: &[usize]) -> CommitSummary {
        CommitSummary {
            id: id(n),
            parents: parents.iter().map(|&p| id(p)).collect(),
            author_name: "a".into(),
            authored_at: Timestamp::from_unix_millis(0),
            committed_at: Timestamp::from_unix_millis(0),
            subject: format!("commit {n}"),
        }
    }

    fn layout(commits: &[(usize, &[usize])]) -> Vec<GraphRow> {
        let mut graph = CommitGraph::new();
        graph.append(
            commits
                .iter()
                .map(|(n, parents)| commit(*n, parents))
                .collect(),
        );
        graph.rows
    }

    fn lanes(refs: &[LaneRef]) -> Vec<u16> {
        refs.iter().map(|r| r.lane).collect()
    }

    #[test]
    fn linear_history_stays_in_one_lane() {
        let rows = layout(&[(1, &[2]), (2, &[3]), (3, &[])]);
        assert!(rows.iter().all(|r| r.node.lane == 0 && r.width == 1));
        assert!(rows[0].incoming.is_empty(), "the tip has nothing above it");
        assert_eq!(lanes(&rows[1].incoming), [0]);
        assert!(
            rows[2].outgoing.is_empty(),
            "a root commit has no parent edge"
        );
        assert_eq!(
            rows.iter().map(|r| r.node.color).collect::<Vec<_>>(),
            [0, 0, 0]
        );
    }

    #[test]
    fn a_fork_and_merge_uses_a_second_lane_then_frees_it() {
        // 1 merges 2 (main) and 3 (feature); both descend from 4.
        let rows = layout(&[(1, &[2, 3]), (2, &[4]), (3, &[4]), (4, &[5]), (5, &[])]);

        assert_eq!(rows[0].node.lane, 0);
        assert_eq!(
            lanes(&rows[0].outgoing.iter().map(|e| e.to).collect::<Vec<_>>()),
            [0, 1]
        );
        assert!(rows[0].outgoing[0].is_first_parent && !rows[0].outgoing[1].is_first_parent);

        assert_eq!(rows[1].node.lane, 0, "main line stays left");
        assert_eq!(lanes(&rows[1].passing), [1], "feature lane runs past");
        assert_eq!(rows[2].node.lane, 1, "feature commit sits in lane 1");

        // The feature branch joins the main lane at its *own* row (a diagonal
        // into lane 0), so its lane is free again immediately.
        assert_eq!(rows[2].outgoing[0].to.lane, 0);
        assert!(!rows[3].incoming.iter().any(|l| l.lane == 1));

        assert_eq!(rows[3].node.lane, 0);
        assert_eq!(lanes(&rows[3].incoming), [0]);
        assert_eq!(
            rows[3].width, 1,
            "the graph is narrow again after the merge point"
        );
        assert_eq!(rows[4].width, 1);
    }

    #[test]
    fn lanes_are_reused_by_later_branches() {
        // Two short side branches, one after the other, share lane 1.
        let rows = layout(&[
            (1, &[2, 10]),
            (10, &[3]),
            (2, &[3, 11]),
            (11, &[4]),
            (3, &[4]),
            (4, &[]),
        ]);
        let widest = rows.iter().map(|r| r.width).max().unwrap();
        assert_eq!(widest, 2, "never needs a third lane: {rows:#?}");
    }

    #[test]
    fn an_octopus_merge_fans_out_to_every_parent() {
        let rows = layout(&[(1, &[2, 3, 4]), (2, &[5]), (3, &[5]), (4, &[5]), (5, &[])]);
        assert_eq!(rows[0].outgoing.len(), 3);
        assert_eq!(rows[0].width, 3);
        // Each side branch joins lane 0 from its own row.
        assert_eq!(rows[2].outgoing[0].to.lane, 0);
        assert_eq!(rows[3].outgoing[0].to.lane, 0);
        assert_eq!(rows[3].node.lane, 2);
        assert_eq!(lanes(&rows[4].incoming), [0]);
        assert_eq!(rows[4].width, 1);
    }

    #[test]
    fn unrelated_histories_get_separate_lanes() {
        let rows = layout(&[(1, &[2]), (10, &[11]), (2, &[]), (11, &[])]);
        assert_eq!(rows[0].node.lane, 0);
        assert_eq!(rows[1].node.lane, 1);
        assert_eq!(rows[1].passing.len(), 1);
        assert_ne!(rows[0].node.color, rows[1].node.color);
    }

    #[test]
    fn a_parent_already_reached_by_another_branch_is_joined_not_duplicated() {
        // 1 -> 3 (first parent) and 2 -> 3: both lanes lead to commit 3.
        let rows = layout(&[(1, &[3]), (2, &[3]), (3, &[])]);
        assert_eq!(rows[1].node.lane, 1);
        assert_eq!(
            rows[1].outgoing[0].to.lane, 0,
            "joins the existing lane to 3"
        );
        assert_eq!(lanes(&rows[2].incoming), [0]);
    }

    #[test]
    fn paging_gives_the_same_rows_as_one_pass() {
        let history: Vec<(usize, Vec<usize>)> = vec![
            (1, vec![2, 3]),
            (2, vec![4]),
            (3, vec![4]),
            (4, vec![5, 6]),
            (5, vec![7]),
            (6, vec![7]),
            (7, vec![]),
        ];
        let all: Vec<_> = history.iter().map(|(n, p)| commit(*n, p)).collect();

        let mut one_pass = CommitGraph::new();
        one_pass.append(all.clone());

        let mut paged = CommitGraph::new();
        for chunk in all.chunks(2) {
            paged.append(chunk.to_vec());
        }

        assert_eq!(one_pass.rows(), paged.rows());
        assert_eq!(one_pass.len(), 7);
        assert_eq!(one_pass.widest(), paged.widest());
    }

    // ---- randomised structural check ----

    struct Xorshift(u64);
    impl Xorshift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n as u64).unwrap()
        }
    }

    /// A random DAG in topological order: parents always come later.
    fn random_history(rng: &mut Xorshift, count: usize) -> Vec<CommitSummary> {
        (0..count)
            .map(|index| {
                let remaining = count - index - 1;
                let wanted = match rng.below(10) {
                    0 => 0,
                    1 | 2 => 2,
                    3 => 3,
                    _ => 1,
                };
                let mut parents: Vec<usize> = Vec::new();
                for _ in 0..wanted.min(remaining) {
                    let parent = index + 1 + rng.below(remaining.min(12));
                    if !parents.contains(&parent) {
                        parents.push(parent);
                    }
                }
                commit(index, &parents)
            })
            .collect()
    }

    #[test]
    fn random_histories_always_draw_connected_graphs() {
        for seed in 1..=60_u64 {
            let mut rng = Xorshift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let history = random_history(&mut rng, 150);
            let mut graph = CommitGraph::new();
            for page in history.chunks(40) {
                graph.append(page.to_vec());
            }
            check_invariants(&graph, seed);
        }
    }

    fn check_invariants(graph: &CommitGraph, seed: u64) {
        let rows = graph.rows();
        let index_of = |wanted: &CommitId| graph.commits().iter().position(|c| c.id == *wanted);

        for (i, (row, commit)) in rows.iter().zip(graph.commits()).enumerate() {
            let ctx = format!("seed {seed}, row {i}");
            // The node's lane fits within the stated width.
            assert!(row.node.lane < row.width, "{ctx}: node outside width");
            // Passing lanes never collide with the node or with joining lanes.
            for pass in &row.passing {
                assert_ne!(pass.lane, row.node.lane, "{ctx}: line through the dot");
                assert!(
                    !row.incoming.iter().any(|l| l.lane == pass.lane),
                    "{ctx}: lane both passing and joining"
                );
            }
            // One outgoing edge per parent, first parent first.
            assert_eq!(row.outgoing.len(), commit.parents.len(), "{ctx}");
            assert!(
                row.outgoing
                    .iter()
                    .enumerate()
                    .all(|(k, e)| e.is_first_parent == (k == 0)),
                "{ctx}"
            );

            // Each edge's lane stays open all the way down to the parent's row.
            for (edge, parent) in row.outgoing.iter().zip(&commit.parents) {
                let Some(j) = index_of(parent) else { continue };
                assert!(j > i, "{ctx}: parent must come later");
                for between in &rows[i + 1..j] {
                    assert!(
                        between.passing.iter().any(|l| l.lane == edge.to.lane),
                        "{ctx}: lane {} breaks before reaching parent at row {j}",
                        edge.to.lane
                    );
                }
                assert!(
                    rows[j].incoming.iter().any(|l| l.lane == edge.to.lane),
                    "{ctx}: parent row {j} does not receive lane {}",
                    edge.to.lane
                );
            }
        }

        // Lane occupancy is continuous from one row to the next.
        for pair in rows.windows(2) {
            let mut bottom: Vec<u16> = pair[0]
                .passing
                .iter()
                .map(|l| l.lane)
                .chain(pair[0].outgoing.iter().map(|e| e.to.lane))
                .collect();
            let mut top: Vec<u16> = pair[1]
                .passing
                .iter()
                .chain(pair[1].incoming.iter())
                .map(|l| l.lane)
                .collect();
            bottom.sort_unstable();
            bottom.dedup();
            top.sort_unstable();
            top.dedup();
            assert_eq!(bottom, top, "seed {seed}: lanes at a row boundary disagree");
        }
    }

    #[test]
    fn width_stays_small_for_mostly_linear_histories() {
        let mut rng = Xorshift(42);
        let history = random_history(&mut rng, 2_000);
        let mut graph = CommitGraph::new();
        graph.append(history);
        assert!(graph.widest() < 40, "unexpectedly wide: {}", graph.widest());
    }
}

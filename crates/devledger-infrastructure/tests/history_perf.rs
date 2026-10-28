//! Opt-in timing of history reading and graph layout at scale. Not run by default:
//!
//! ```sh
//! cargo test --release -p devledger-infrastructure --test history_perf -- --ignored --nocapture
//! ```

#![allow(clippy::cast_precision_loss)] // timing output only

mod common;

use std::fmt::Write as _;
use std::io::Write as _;
use std::mem::size_of;
use std::process::{Command, Stdio};
use std::time::Instant;

use common::*;
use devledger_application::ports::{GitHistory, HistorySelection, LogRequest};
use devledger_domain::git::graph::{CommitGraph, GraphRow, LaneRef, ParentEdge};

const COMMITS: usize = 120_000;
const PAGE: usize = 500;

/// Builds a `git fast-import` stream: a main line where, every ten commits, a
/// three-commit side branch forks off and is merged back.
fn stream() -> String {
    let mut out = String::with_capacity(COMMITS * 160);
    let mut mark = 0_usize;
    let mut previous_main: Option<usize> = None;
    let mut produced = 0;
    let mut timestamp = 1_600_000_000_u64;

    let mut commit = |out: &mut String, branch: &str, from: Option<usize>, merge: Option<usize>| {
        mark += 1;
        timestamp += 60;
        let body = format!("commit {mark}");
        write!(
            out,
            "commit refs/heads/{branch}\nmark :{mark}\ncommitter Dev <dev@example.invalid> {timestamp} +0000\ndata {}\n{body}\n",
            body.len()
        )
        .unwrap();
        if let Some(from) = from {
            writeln!(out, "from :{from}").unwrap();
        }
        if let Some(merge) = merge {
            writeln!(out, "merge :{merge}").unwrap();
        }
        let content = format!("content {mark}\n");
        write!(
            out,
            "M 100644 inline file.txt\ndata {}\n{content}\n",
            content.len()
        )
        .unwrap();
        mark
    };

    while produced < COMMITS {
        let main = commit(&mut out, "main", previous_main, None);
        produced += 1;
        previous_main = Some(main);
        if produced % 10 == 0 && produced + 4 < COMMITS {
            let mut side = main;
            for _ in 0..3 {
                side = commit(&mut out, "tmp", Some(side), None);
                produced += 1;
            }
            previous_main = Some(commit(&mut out, "main", previous_main, Some(side)));
            produced += 1;
        }
    }
    out
}

fn build_repository(dir: &std::path::Path) {
    init_repo(dir);
    let started = Instant::now();
    let data = stream();
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(data.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    git(dir, &["update-ref", "-d", "refs/heads/tmp"]);
    git(dir, &["checkout", "-q", "-f", "main"]);
    println!("generated {COMMITS} commits in {:?}", started.elapsed());
}

async fn time_page(
    repo: &std::path::Path,
    skip: usize,
    limit: usize,
) -> (std::time::Duration, usize) {
    let request = LogRequest {
        selection: HistorySelection::AllRefs { include_head: true },
        skip,
        limit,
    };
    let started = Instant::now();
    let commits = cli().log(repo, &request).await.unwrap();
    (started.elapsed(), commits.len())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "timing run; execute explicitly"]
async fn history_scales_to_a_hundred_thousand_commits() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("big");
    build_repository(&repo);

    println!("\n-- paging without a commit-graph file --");
    for skip in [0, 10_000, 50_000, 100_000] {
        let (elapsed, count) = time_page(&repo, skip, PAGE).await;
        println!("page of {count} at skip {skip:>6}: {elapsed:?}");
    }

    git(&repo, &["commit-graph", "write", "--reachable"]);
    println!("\n-- paging with a commit-graph file (what `git gc` produces) --");
    for skip in [0, 10_000, 50_000, 100_000] {
        let (elapsed, count) = time_page(&repo, skip, PAGE).await;
        println!("page of {count} at skip {skip:>6}: {elapsed:?}");
    }

    // Everything, in large pages, for the layout measurements.
    let started = Instant::now();
    let mut all = Vec::new();
    loop {
        let request = LogRequest {
            selection: HistorySelection::AllRefs { include_head: true },
            skip: all.len(),
            limit: 5_000,
        };
        let page = cli().log(&repo, &request).await.unwrap();
        if page.is_empty() {
            break;
        }
        all.extend(page);
    }
    println!(
        "\nread all {} commits in pages of 5000: {:?}",
        all.len(),
        started.elapsed()
    );
    assert!(all.len() >= COMMITS);

    let started = Instant::now();
    let mut graph = CommitGraph::new();
    for page in all.chunks(PAGE) {
        graph.append(page.to_vec());
    }
    let layout_time = started.elapsed();
    let rows_bytes: usize = graph
        .rows()
        .iter()
        .map(|r: &GraphRow| {
            size_of::<GraphRow>()
                + (r.incoming.len() + r.passing.len()) * size_of::<LaneRef>()
                + r.outgoing.len() * size_of::<ParentEdge>()
        })
        .sum();
    println!(
        "layout of {} commits: {layout_time:?} ({:.2} µs/commit), widest row {} lanes, graph rows ≈ {:.1} MiB",
        graph.len(),
        layout_time.as_secs_f64() * 1e6 / graph.len() as f64,
        graph.widest(),
        rows_bytes as f64 / (1024.0 * 1024.0),
    );
    assert!(
        graph.widest() < 10,
        "a simple repeating topology must stay narrow"
    );
}

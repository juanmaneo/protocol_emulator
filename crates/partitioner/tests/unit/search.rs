// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::hardware::Side;
use crate::software::{Edge, Task};

fn buffer(name: &str, words: usize) -> Task {
    Task {
        name: name.to_owned(),
        kind: TaskKind::Buffer { words },
    }
}

fn kernel(name: &str) -> Task {
    Task {
        name: name.to_owned(),
        kind: TaskKind::Kernel { macs: 1 },
    }
}

#[test]
fn search_never_scores_worse_than_the_greedy_start() {
    let tasks = vec![kernel("k0"), kernel("k1"), buffer("a", 8), buffer("b", 8)];
    let edges = vec![
        Edge {
            from: 0,
            to: 2,
            bits_per_cycle: 16,
        },
        Edge {
            from: 1,
            to: 3,
            bits_per_cycle: 16,
        },
        Edge {
            from: 3,
            to: 0,
            bits_per_cycle: 4,
        },
    ];
    let graph = TaskGraph::new(tasks, edges).expect("graph");
    let hw = Hardware::grid();
    let greedy = place(&graph, &hw).expect("places");
    let greedy_score = evaluate(&graph, &hw, &greedy).score();
    let found = partition(&graph, &hw).expect("partitions");
    assert!(found.report.score() <= greedy_score);
    assert!(found.report.is_legal(), "{:?}", found.report);
}

#[test]
fn search_is_deterministic() {
    let tasks = vec![kernel("k0"), kernel("k1"), buffer("a", 8)];
    let edges = vec![Edge {
        from: 0,
        to: 2,
        bits_per_cycle: 16,
    }];
    let graph = TaskGraph::new(tasks, edges).expect("graph");
    let hw = Hardware::grid();
    assert_eq!(
        partition(&graph, &hw).expect("partitions"),
        partition(&graph, &hw).expect("partitions")
    );
}

#[test]
fn move_into_a_taken_site_swaps_the_two_tasks() {
    let sites = vec![Site::Etpu(0), Site::Etpu(1)];
    assert_eq!(
        moved(&sites, 0, Site::Etpu(1)),
        vec![Site::Etpu(1), Site::Etpu(0)]
    );
}

#[test]
fn move_into_a_bridge_keeps_the_other_buffers_in_place() {
    let sites = vec![Site::Bridge(Side::North), Site::Bridge(Side::North)];
    assert_eq!(
        moved(&sites, 1, Site::Bridge(Side::North)),
        vec![Site::Bridge(Side::North), Site::Bridge(Side::North)]
    );
}

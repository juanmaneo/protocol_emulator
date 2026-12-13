// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use partitioner::hardware::Hardware;
use partitioner::software::TaskGraph;

use partitioner::search::partition;
use partitioner::software::{Edge, Task, TaskKind};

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
fn search_finds_a_legal_partition_for_a_feasible_graph() {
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
    let found = partition(&graph, &hw).expect("partitions");
    assert!(
        found.report.is_legal(),
        "search returns a legal partition: {:?}",
        found.report
    );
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

// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use partitioner::cost::evaluate;
use partitioner::hardware::{Hardware, Side, Site};
use partitioner::output::{cost_report, route_table};
use partitioner::placement::Placement;
use partitioner::search::Partition;
use partitioner::software::TaskGraph;
use partitioner::software::{Edge, Task, TaskKind};

#[test]
fn report_names_each_edge_route_and_link() {
    let tasks = vec![
        Task {
            name: "k".to_owned(),
            kind: TaskKind::Kernel { macs: 1 },
        },
        Task {
            name: "a".to_owned(),
            kind: TaskKind::Buffer { words: 1 },
        },
    ];
    let edges = vec![Edge {
        from: 0,
        to: 1,
        bits_per_cycle: 8,
    }];
    let graph = TaskGraph::new(tasks, edges).expect("graph");
    let hw = Hardware::grid();
    let placement = Placement::new(vec![Site::Etpu(0), Site::Bridge(Side::North)]);
    let partition = Partition {
        report: evaluate(&graph, &hw, &placement),
        placement,
    };
    let routes = route_table(&graph, &hw, &partition);
    assert!(routes.contains("k -> a"), "{routes}");
    assert!(routes.contains("eTPU 0-North bridge"), "{routes}");
    let report = cost_report(&hw, &partition);
    assert!(report.starts_with("legal placement\n"), "{report}");
    assert!(report.contains("traffic: 8 bit-hops per cycle"), "{report}");
}

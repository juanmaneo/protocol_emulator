// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use partitioner::cost::{Violation, evaluate};
use partitioner::hardware::{Hardware, SRAM_WORDS, Side, Site};
use partitioner::placement::Placement;
use partitioner::software::TaskGraph;
use partitioner::software::{Edge, Program, Task, TaskKind};

fn kernel(name: &str) -> Task {
    Task {
        name: name.to_owned(),
        kind: TaskKind::Kernel { macs: 1 },
    }
}

fn buffer(name: &str, words: usize) -> Task {
    Task {
        name: name.to_owned(),
        kind: TaskKind::Buffer { words },
    }
}

fn uart() -> Task {
    Task {
        name: "uart".to_owned(),
        kind: TaskKind::Program(
            Program::assemble("uart", include_str!("../../../../examples/uart_tx.asm"))
                .expect("the example assembles"),
        ),
    }
}

const fn placement(sites: Vec<Site>) -> Placement {
    Placement::new(sites)
}

#[test]
fn two_kernels_on_one_etpu_share_a_site() {
    let graph = TaskGraph::new(vec![kernel("a"), kernel("b")], Vec::new()).expect("graph");
    let report = evaluate(
        &graph,
        &Hardware::grid(),
        &placement(vec![Site::Etpu(0), Site::Etpu(0)]),
    );
    assert_eq!(
        report.violations,
        vec![Violation::SiteTaken {
            task: "b".to_owned(),
            site: Site::Etpu(0),
        }]
    );
    assert!(!report.is_legal());
}

#[test]
fn pin_program_off_cpu_zero_breaks_the_pin_rule() {
    let graph = TaskGraph::new(vec![uart()], Vec::new()).expect("graph");
    let report = evaluate(&graph, &Hardware::grid(), &placement(vec![Site::Cpu(1)]));
    assert_eq!(
        report.violations,
        vec![Violation::PinSite {
            task: "uart".to_owned(),
            site: Site::Cpu(1),
        }]
    );
}

#[test]
fn buffer_on_a_cpu_is_a_wrong_site() {
    let graph = TaskGraph::new(vec![buffer("b", 1)], Vec::new()).expect("graph");
    let report = evaluate(&graph, &Hardware::grid(), &placement(vec![Site::Cpu(2)]));
    assert_eq!(
        report.violations,
        vec![Violation::WrongSite {
            task: "b".to_owned(),
            site: Site::Cpu(2),
        }]
    );
}

#[test]
fn oversized_bridge_is_reported_with_its_side() {
    let graph = TaskGraph::new(vec![buffer("a", 40), buffer("b", 40)], Vec::new()).expect("graph");
    let report = evaluate(
        &graph,
        &Hardware::grid(),
        &placement(vec![Site::Bridge(Side::West), Site::Bridge(Side::West)]),
    );
    assert_eq!(
        report.violations,
        vec![Violation::SramOverflow {
            bridge: Side::West,
            words: 80,
            capacity: SRAM_WORDS,
        }]
    );
}

#[test]
fn both_directions_share_the_port_wires() {
    let tasks = vec![kernel("k"), buffer("b", 1)];
    let edges = vec![
        Edge {
            from: 0,
            to: 1,
            bits_per_cycle: 30,
        },
        Edge {
            from: 1,
            to: 0,
            bits_per_cycle: 30,
        },
    ];
    let graph = TaskGraph::new(tasks, edges).expect("graph");
    let hw = Hardware::grid();
    let report = evaluate(
        &graph,
        &hw,
        &placement(vec![Site::Etpu(0), Site::Bridge(Side::North)]),
    );
    assert_eq!(report.traffic, 60);
    let port = hw
        .route(Site::Etpu(0), Site::Bridge(Side::North))
        .and_then(|path| path.first().copied())
        .expect("eTPU 0 has a direct port to the North bridge");
    assert_eq!(report.link_load[port], 60);
    assert_eq!(
        report.violations,
        vec![Violation::LinkOverload {
            link: port,
            load: 60,
            wires: 48,
        }]
    );
}

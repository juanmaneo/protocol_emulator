// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use partitioner::PartitionError;
use partitioner::hardware::{Hardware, SRAM_WORDS, Side, Site};
use partitioner::placement::place;
use partitioner::software::TaskGraph;
use partitioner::software::{Program, Task, TaskKind};

fn program(name: &str, source: &str) -> Task {
    Task {
        name: name.to_owned(),
        kind: TaskKind::Program(Program::assemble(name, source).expect("assembles")),
    }
}

fn graph(tasks: Vec<Task>) -> TaskGraph {
    TaskGraph::new(tasks, Vec::new()).expect("graph")
}

#[test]
fn program_is_unplaceable_when_instruction_memory_has_no_capacity() {
    let graph = graph(vec![program("long", "nop\n")]);
    let hw = Hardware::new(0, SRAM_WORDS, Hardware::grid().links().to_vec())
        .expect("the grid links are valid");
    let error = place(&graph, &hw).expect_err("the instruction memory has no capacity");
    assert_eq!(
        error,
        PartitionError::Unplaceable {
            task: "long".to_owned()
        }
    );
}

#[test]
fn buffers_spill_to_the_next_bridge_when_one_is_full() {
    let buffer = |name: &str| Task {
        name: name.to_owned(),
        kind: TaskKind::Buffer { words: SRAM_WORDS },
    };
    let graph = graph(vec![buffer("a"), buffer("b")]);
    let placement = place(&graph, &Hardware::grid()).expect("places");
    assert_eq!(
        placement.sites(),
        &[Site::Bridge(Side::North), Site::Bridge(Side::East)]
    );
}

#[test]
fn pinned_program_takes_cpu_zero_before_an_unpinned_one() {
    let graph = graph(vec![
        program("idle", "ldi r1, 3\ndly 2\njmp 0\n"),
        program("uart", include_str!("../../../../examples/uart_tx.asm")),
    ]);
    let placement = place(&graph, &Hardware::grid()).expect("places");
    assert_eq!(placement.sites(), &[Site::Cpu(1), Site::Cpu(0)]);
}

#[test]
fn kernels_fill_the_etpus_in_order() {
    let kernel = |name: &str| Task {
        name: name.to_owned(),
        kind: TaskKind::Kernel { macs: 1 },
    };
    let graph = graph(vec![kernel("a"), kernel("b")]);
    let placement = place(&graph, &Hardware::grid()).expect("places");
    assert_eq!(placement.sites(), &[Site::Etpu(0), Site::Etpu(1)]);
}

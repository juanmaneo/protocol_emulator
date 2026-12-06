// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Places whole programs on the grid and checks the result against the core model.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use partitioner::PartitionError;

use partitioner::hardware::{Hardware, Site};
use partitioner::output::cpu_listings;
use partitioner::search::partition;
use partitioner::software::{Program, Task, TaskGraph, TaskKind};
use protocol_emulator::cpu::Cpu;

fn program_task(name: &str, source: &str) -> Task {
    Task {
        name: name.to_owned(),
        kind: TaskKind::Program(Program::assemble(name, source).expect("the source assembles")),
    }
}

fn graph(tasks: Vec<Task>) -> TaskGraph {
    TaskGraph::new(tasks, Vec::new()).expect("graph")
}

#[test]
fn oversized_source_is_rejected_by_the_assembler() {
    let source = "nop\n".repeat(65);
    let error = Program::assemble("long", &source).expect_err("65 words do not fit");
    assert!(
        matches!(error, PartitionError::Assembly { ref task, .. } if task == "long"),
        "{error}"
    );
}

#[test]
fn pin_program_is_put_on_cpu_zero() {
    let uart = program_task("uart", include_str!("../../../examples/uart_tx.asm"));
    let graph = graph(vec![uart]);
    let partition = partition(&graph, &Hardware::grid()).expect("places");
    assert_eq!(partition.placement.sites(), &[Site::Cpu(0)]);
    assert!(partition.report.is_legal(), "{:?}", partition.report);
}

#[test]
fn second_pin_program_has_no_cpu_zero_left() {
    let uart = || program_task("uart", include_str!("../../../examples/uart_tx.asm"));
    let second = Task {
        name: "second".to_owned(),
        ..uart()
    };
    let graph = graph(vec![uart(), second]);
    let error = partition(&graph, &Hardware::grid()).expect_err("only CPU 0 may take pins");
    assert_eq!(
        error,
        PartitionError::Unplaceable {
            task: "second".to_owned()
        }
    );
}

#[test]
fn placement_is_deterministic() {
    let tasks = || {
        vec![
            program_task("uart", include_str!("../../../examples/uart_tx.asm")),
            program_task("idle", "ldi r1, 3\ndly 2\njmp 0\n"),
        ]
    };
    let hw = Hardware::grid();
    let first = partition(&graph(tasks()), &hw).expect("places");
    let second = partition(&graph(tasks()), &hw).expect("places");
    assert_eq!(first, second);
}

/// Returns the output pins after each of `cycles` steps of a CPU loaded with `words`.
fn pin_trace(words: &[u16], cycles: u64) -> Vec<u8> {
    let mut cpu = Cpu::<2>::new();
    cpu.load(words).expect("fits");
    (0..cycles)
        .map(|_| {
            cpu.step().expect("no trap");
            cpu.pins_out()
        })
        .collect()
}

/// Reads the words of a `.hex` listing, skipping the header and the comments.
fn hex_words(text: &str) -> Vec<u16> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| u16::from_str_radix(&line[..4], 16).expect("hex word"))
        .collect()
}

#[test]
fn cpu_listing_runs_the_same_as_the_example_hex() {
    let graph = graph(vec![program_task(
        "uart",
        include_str!("../../../examples/uart_tx.asm"),
    )]);
    let partition = partition(&graph, &Hardware::grid()).expect("places");
    let listings = cpu_listings(&graph, &partition);
    let [(cpu, text)] = listings.as_slice() else {
        panic!("expected one listing, got {}", listings.len());
    };
    assert_eq!(*cpu, 0);

    let placed = hex_words(text);
    let example = hex_words(include_str!("../../../examples/uart_tx.hex"));
    assert_eq!(placed, example);
    assert_eq!(pin_trace(&placed, 200), pin_trace(&example, 200));
}

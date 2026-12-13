// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::*;

const UART_TX: &str = include_str!("../../../../examples/uart_tx.asm");

fn program(source: &str) -> Result<Program, PartitionError> {
    Program::assemble("test", source)
}

fn task(name: &str, kind: TaskKind) -> Task {
    Task {
        name: name.to_owned(),
        kind,
    }
}

fn two_buffers() -> Vec<Task> {
    vec![
        task("a", TaskKind::Buffer { words: 1 }),
        task("b", TaskKind::Buffer { words: 1 }),
    ]
}

#[test]
fn uart_example_drives_pins_out_only() {
    let program = program(UART_TX).expect("the example assembles");
    assert_eq!(
        program.pins(),
        PinUse {
            out: true,
            input: false
        }
    );
    assert_eq!(program.words().len(), 45);
}

#[test]
fn in_marks_the_input_pins() {
    let program = program("in r1\njmp 0\n").expect("the source assembles");
    assert_eq!(
        program.pins(),
        PinUse {
            out: false,
            input: true
        }
    );
}

#[test]
fn program_without_pins_touches_none() {
    let program = program("ldi r1, 3\ndly 2\njmp 0\n").expect("the source assembles");
    assert_eq!(program.pins(), PinUse::default());
}

#[test]
fn empty_source_is_rejected() {
    let error = program("; nothing here\n").expect_err("no instructions");
    assert!(matches!(error, PartitionError::BadTask { .. }), "{error}");
}

#[test]
fn assembly_error_keeps_the_task_name_and_line() {
    let error =
        Program::assemble("blink", "ldi r1, 0\nfrobnicate r1\n").expect_err("unknown mnemonic");
    let PartitionError::Assembly { task, error } = error else {
        panic!("expected an assembly error, got {error}");
    };
    assert_eq!(task, "blink");
    assert_eq!(error.line, 2);
}

#[test]
fn illegal_word_is_rejected_with_its_line() {
    let word = (0..=u16::MAX)
        .find(|&w| isa::decode(w).is_err())
        .expect("the ISA leaves some words undefined");
    let listing = [Assembled {
        word,
        line: 7,
        text: String::new(),
    }];
    let error = Program::from_listing("bad", &listing).expect_err("undefined word");
    assert_eq!(
        error,
        PartitionError::IllegalWord {
            task: "bad".to_owned(),
            word,
            line: 7,
        }
    );
}

#[test]
fn valid_graph_keeps_its_tasks_and_edges() {
    let edge = Edge {
        from: 0,
        to: 1,
        bits_per_cycle: 8,
    };
    let graph = TaskGraph::new(two_buffers(), vec![edge]).expect("valid graph");
    assert_eq!(graph.tasks().len(), 2);
    assert_eq!(graph.edges(), &[edge]);
}

#[test]
fn edge_to_a_missing_task_is_rejected() {
    let edge = Edge {
        from: 0,
        to: 2,
        bits_per_cycle: 1,
    };
    let error = TaskGraph::new(two_buffers(), vec![edge]).expect_err("task 2 is missing");
    assert_eq!(
        error,
        PartitionError::BadEdge {
            index: 0,
            reason: "edge refers to a task that does not exist",
        }
    );
}

#[test]
fn self_edge_is_rejected() {
    let edge = Edge {
        from: 1,
        to: 1,
        bits_per_cycle: 1,
    };
    let error = TaskGraph::new(two_buffers(), vec![edge]).expect_err("self edge");
    assert!(matches!(
        error,
        PartitionError::BadEdge {
            index: 0,
            reason: "edge starts and ends at the same task",
        }
    ));
}

#[test]
fn edge_with_no_bits_is_rejected() {
    let edge = Edge {
        from: 0,
        to: 1,
        bits_per_cycle: 0,
    };
    let error = TaskGraph::new(two_buffers(), vec![edge]).expect_err("no bits");
    assert!(matches!(
        error,
        PartitionError::BadEdge {
            index: 0,
            reason: "edge carries no bits",
        }
    ));
}

#[test]
fn repeated_edge_is_rejected() {
    let edge = Edge {
        from: 0,
        to: 1,
        bits_per_cycle: 1,
    };
    let error = TaskGraph::new(two_buffers(), vec![edge, edge]).expect_err("repeated");
    assert!(matches!(
        error,
        PartitionError::BadEdge {
            index: 1,
            reason: "edge repeats an earlier edge",
        }
    ));
}

#[test]
fn empty_buffer_and_kernel_are_rejected() {
    let buffer = TaskGraph::new(
        vec![task("empty", TaskKind::Buffer { words: 0 })],
        Vec::new(),
    )
    .expect_err("zero words");
    assert!(matches!(buffer, PartitionError::BadTask { ref task, .. } if task == "empty"));

    let kernel = TaskGraph::new(vec![task("idle", TaskKind::Kernel { macs: 0 })], Vec::new())
        .expect_err("zero macs");
    assert!(matches!(kernel, PartitionError::BadTask { ref task, .. } if task == "idle"));
}

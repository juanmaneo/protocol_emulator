// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use partitioner::PartitionError;
use partitioner::graph::{parse_graph, read_graph};
use partitioner::software::{TaskGraph, TaskKind};

fn examples() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples"))
}

fn parse(text: &str) -> Result<TaskGraph, PartitionError> {
    parse_graph(text, examples())
}

#[test]
fn reads_every_directive_and_skips_comments() {
    let graph = parse(
        "# a comment\n\nprogram uart uart_tx.asm  # the sender\nbuffer frame 64\n\
         kernel mac 16\nedge uart frame 8\nedge frame mac 4\n",
    )
    .expect("graph");
    let names: Vec<&str> = graph
        .tasks()
        .iter()
        .map(|task| task.name.as_str())
        .collect();
    assert_eq!(names, ["uart", "frame", "mac"]);
    assert!(matches!(graph.tasks()[0].kind, TaskKind::Program(_)));
    assert_eq!(graph.tasks()[1].kind, TaskKind::Buffer { words: 64 });
    assert_eq!(graph.tasks()[2].kind, TaskKind::Kernel { macs: 16 });
    assert_eq!(graph.edges().len(), 2);
    assert_eq!(graph.edges()[1].from, 1);
    assert_eq!(graph.edges()[1].to, 2);
}

#[test]
fn unknown_directive_names_its_line() {
    let error = parse("buffer a 1\nsend a\n").expect_err("unknown");
    assert!(
        matches!(error, PartitionError::Syntax { line: 2, .. }),
        "{error}"
    );
}

#[test]
fn duplicate_name_is_rejected() {
    let error = parse("buffer a 1\nkernel a 2\n").expect_err("duplicate");
    assert!(
        matches!(error, PartitionError::Syntax { line: 2, ref reason } if reason.contains("twice")),
        "{error}"
    );
}

#[test]
fn edge_to_a_task_defined_later_is_rejected() {
    let error = parse("buffer a 1\nedge a b 4\nbuffer b 1\n").expect_err("forward reference");
    assert!(
        matches!(error, PartitionError::Syntax { line: 2, .. }),
        "{error}"
    );
}

#[test]
fn bad_number_is_rejected() {
    let error = parse("buffer a lots\n").expect_err("not a number");
    assert!(
        matches!(error, PartitionError::Syntax { line: 1, ref reason } if reason.contains("lots")),
        "{error}"
    );
}

#[test]
fn missing_source_is_an_io_error() {
    let error = parse("program gone no_such_file.asm\n").expect_err("missing file");
    assert!(
        matches!(error, PartitionError::Io { ref path, .. } if path.ends_with("no_such_file.asm")),
        "{error}"
    );
}

#[test]
fn assembly_error_names_the_program() {
    let error = read_graph(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/broken.graph"
    )))
    .expect_err("bad source");
    assert!(
        matches!(error, PartitionError::Assembly { ref task, .. } if task == "broken"),
        "{error}"
    );
}

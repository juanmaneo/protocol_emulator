// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Reads a task graph from a text file, so the partitioner runs without writing Rust.
//!
//! One directive per line. Text after `#` is a comment, and blank lines are skipped. A program's
//! source path is relative to the graph file. An edge can only name tasks defined above it.
//!
//! ```text
//! program uart examples/uart_tx.asm
//! buffer frame 64
//! kernel mac 16
//! edge uart frame 8
//! ```

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::str::FromStr;

use crate::PartitionError;
use crate::software::{Edge, Program, Task, TaskGraph, TaskKind};

/// Reads the graph in the file at `path`.
pub fn read_graph(path: &Path) -> Result<TaskGraph, PartitionError> {
    let text = read_file(path)?;
    let base = path.parent().unwrap_or(Path::new("."));
    parse_graph(&text, base)
}

/// Parses `text` as a graph. Program sources are read from `base`.
pub fn parse_graph(text: &str, base: &Path) -> Result<TaskGraph, PartitionError> {
    let mut tasks: Vec<Task> = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<Edge> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let content = raw.find('#').map_or(raw, |at| &raw[..at]);
        let fields: Vec<&str> = content.split_whitespace().collect();
        let Some((&keyword, args)) = fields.split_first() else {
            continue;
        };
        let (name, kind) = match (keyword, args) {
            ("program", [name, source]) => {
                let source_text = read_file(&base.join(source))?;
                let program = Program::assemble(name, &source_text)?;
                ((*name).to_owned(), TaskKind::Program(program))
            }
            ("buffer", [name, words]) => (
                (*name).to_owned(),
                TaskKind::Buffer {
                    words: number(line, words)?,
                },
            ),
            ("kernel", [name, macs]) => (
                (*name).to_owned(),
                TaskKind::Kernel {
                    macs: number(line, macs)?,
                },
            ),
            ("edge", [from, to, bits]) => {
                edges.push(Edge {
                    from: task_index(line, &names, from)?,
                    to: task_index(line, &names, to)?,
                    bits_per_cycle: number(line, bits)?,
                });
                continue;
            }
            _ => {
                return Err(syntax(
                    line,
                    "expected program, buffer, kernel or edge with its fields",
                ));
            }
        };
        if names.insert(name.clone(), tasks.len()).is_some() {
            return Err(syntax(line, &format!("task `{name}` is defined twice")));
        }
        tasks.push(Task { name, kind });
    }
    TaskGraph::new(tasks, edges)
}

fn read_file(path: &Path) -> Result<String, PartitionError> {
    fs::read_to_string(path).map_err(|error| PartitionError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    })
}

fn number<T: FromStr>(line: usize, text: &str) -> Result<T, PartitionError> {
    text.parse()
        .map_err(|_| syntax(line, &format!("`{text}` is not a number")))
}

fn task_index(
    line: usize,
    names: &HashMap<String, usize>,
    name: &str,
) -> Result<usize, PartitionError> {
    names.get(name).copied().ok_or_else(|| {
        syntax(
            line,
            &format!("task `{name}` is not defined above this line"),
        )
    })
}

fn syntax(line: usize, reason: &str) -> PartitionError {
    PartitionError::Syntax {
        line,
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

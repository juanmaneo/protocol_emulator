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
#[path = "../tests/unit/graph.rs"]
mod tests;

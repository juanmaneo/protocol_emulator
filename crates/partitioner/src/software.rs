// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Describes the software to place: programs for tiny CPUs, buffers in bridge SRAM and kernels
//! for eTPUs, with the bits per cycle that move between them.

use std::collections::HashSet;

use protocol_emulator::asm::{self, Assembled};
use protocol_emulator::isa::{self, Instr};

use crate::PartitionError;

/// Says which pins a program drives or reads. `OUT` and `IN` both need CPU 0, because only CPU 0
/// drives `pins_out` and takes `pins_in` for `IN` (`docs/architecture.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinUse {
    pub out: bool,
    pub input: bool,
}

/// Holds an assembled program and the pins it touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    listing: Vec<Assembled>,
    pins: PinUse,
}

impl Program {
    /// Assembles `source` for the task named `task`. The words are checked against the ISA, so a
    /// word the core would trap on is rejected here, not on the grid.
    pub fn assemble(task: &str, source: &str) -> Result<Self, PartitionError> {
        let listing = asm::assemble(source).map_err(|error| PartitionError::Assembly {
            task: task.to_owned(),
            error,
        })?;
        Self::from_listing(task, &listing)
    }

    pub(crate) fn from_listing(task: &str, listing: &[Assembled]) -> Result<Self, PartitionError> {
        if listing.is_empty() {
            return Err(PartitionError::BadTask {
                task: task.to_owned(),
                reason: "a program needs at least one instruction",
            });
        }
        let mut pins = PinUse::default();
        for item in listing {
            let instr = isa::decode(item.word).map_err(|_| PartitionError::IllegalWord {
                task: task.to_owned(),
                word: item.word,
                line: item.line,
            })?;
            match instr {
                Instr::Out { .. } => pins.out = true,
                Instr::In { .. } => pins.input = true,
                _ => {}
            }
        }
        Ok(Self {
            listing: listing.to_vec(),
            pins,
        })
    }

    pub fn words(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.listing.iter().map(|item| item.word)
    }

    pub fn listing(&self) -> &[Assembled] {
        &self.listing
    }

    pub const fn pins(&self) -> PinUse {
        self.pins
    }
}

/// Describes one task. A program runs on a tiny CPU, a buffer lives in one bridge's SRAM and a
/// kernel runs on one eTPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Program(Program),
    Buffer { words: usize },
    Kernel { macs: u64 },
}

/// Holds a named task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub kind: TaskKind,
}

/// Says that `bits_per_cycle` bits move from task `from` to task `to` in every cycle. Indices
/// refer to the task list of the graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub bits_per_cycle: u32,
}

/// Holds the tasks and edges to place. Once built, every task is valid and every edge refers to
/// two different tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskGraph {
    tasks: Vec<Task>,
    edges: Vec<Edge>,
}

impl TaskGraph {
    pub fn new(tasks: Vec<Task>, edges: Vec<Edge>) -> Result<Self, PartitionError> {
        for task in &tasks {
            check_task(task)?;
        }
        let mut pairs = HashSet::new();
        for (index, edge) in edges.iter().enumerate() {
            let reason = if edge.from >= tasks.len() || edge.to >= tasks.len() {
                "edge refers to a task that does not exist"
            } else if edge.from == edge.to {
                "edge starts and ends at the same task"
            } else if edge.bits_per_cycle == 0 {
                "edge carries no bits"
            } else if !pairs.insert((edge.from, edge.to)) {
                "edge repeats an earlier edge"
            } else {
                continue;
            };
            return Err(PartitionError::BadEdge { index, reason });
        }
        Ok(Self { tasks, edges })
    }

    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
}

fn check_task(task: &Task) -> Result<(), PartitionError> {
    let reason = match task.kind {
        TaskKind::Program(_) => return Ok(()),
        TaskKind::Buffer { words: 0 } => "a buffer needs at least one word",
        TaskKind::Buffer { .. } => return Ok(()),
        TaskKind::Kernel { macs: 0 } => "a kernel needs at least one multiply-accumulate",
        TaskKind::Kernel { .. } => return Ok(()),
    };
    Err(PartitionError::BadTask {
        task: task.name.clone(),
        reason,
    })
}

#[cfg(test)]
#[path = "../tests/unit/software.rs"]
mod tests;

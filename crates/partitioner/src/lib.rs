// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Places software on the 32-bit grid of `docs/architecture.md`.
//!
//! A task graph has three kinds of task: assembled programs for tiny CPUs, buffers of bridge
//! SRAM and kernels for eTPUs. An edge says how many bits per cycle move between two tasks. The
//! partitioner puts every task on a site, routes each edge over the links and reports the traffic
//! and any limit that the placement breaks.

pub mod cost;
pub mod graph;
pub mod hardware;
pub mod output;
pub mod placement;
pub mod search;
pub mod software;

use protocol_emulator::asm::AsmError;

/// Describes a graph or a grid that the partitioner cannot use.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PartitionError {
    #[error("task {task}: {error}")]
    Assembly { task: String, error: AsmError },
    #[error("task {task}: illegal instruction 0x{word:04X} on line {line}")]
    IllegalWord {
        task: String,
        word: u16,
        line: usize,
    },
    #[error("edge {index}: {reason}")]
    BadEdge { index: usize, reason: &'static str },
    #[error("task {task}: {reason}")]
    BadTask { task: String, reason: &'static str },
    #[error("link {index} ends at a site that is not in the grid")]
    InvalidLink { index: usize },
    #[error("task {task} has no site with room for it")]
    Unplaceable { task: String },
    #[error("{path}: {reason}")]
    Io { path: String, reason: String },
    #[error("line {line}: {reason}")]
    Syntax { line: usize, reason: String },
}

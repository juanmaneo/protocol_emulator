// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Improves the greedy placement by moving and swapping tasks. A change is kept only when it
//! lowers the score, and the candidates are tried in a fixed order, so the same graph always gives
//! the same placement.

use crate::PartitionError;
use crate::cost::{Report, evaluate};
use crate::hardware::{Hardware, Site};
use crate::placement::{Placement, place};
use crate::software::{TaskGraph, TaskKind};

/// Bounds the number of passes over the tasks. A pass that finds no improvement ends the search
/// early.
const MAX_PASSES: usize = 64;

/// Holds the placement the search settled on and its report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partition {
    pub placement: Placement,
    pub report: Report,
}

/// Places `graph` on `hw` and improves the placement. The result may still hold violations if the
/// grid cannot satisfy the graph; `Partition::report` lists them.
pub fn partition(graph: &TaskGraph, hw: &Hardware) -> Result<Partition, PartitionError> {
    let mut placement = place(graph, hw)?;
    let mut report = evaluate(graph, hw, &placement);
    for _ in 0..MAX_PASSES {
        let mut improved = false;
        for task in 0..graph.tasks().len() {
            let kind = &graph.tasks()[task].kind;
            for site in Site::all().filter(|&site| allows(kind, site)) {
                if placement.sites()[task] == site {
                    continue;
                }
                let candidate = Placement::new(moved(placement.sites(), task, site));
                let next = evaluate(graph, hw, &candidate);
                if next.score() < report.score() {
                    placement = candidate;
                    report = next;
                    improved = true;
                    break;
                }
            }
        }
        if !improved {
            break;
        }
    }
    Ok(Partition { placement, report })
}

/// Tells whether a task of this kind may sit on the site at all. Pinned programs are checked in
/// the cost model, so they still show up as candidates here.
const fn allows(kind: &TaskKind, site: Site) -> bool {
    matches!(
        (kind, site),
        (TaskKind::Program(_), Site::Cpu(_))
            | (TaskKind::Buffer { .. }, Site::Bridge(_))
            | (TaskKind::Kernel { .. }, Site::Etpu(_))
    )
}

/// Moves `task` to `site`. A tiny CPU or an eTPU holds one task, so a task already there trades
/// places with the mover. A bridge holds any number of buffers, so the mover simply joins it.
fn moved(sites: &[Site], task: usize, site: Site) -> Vec<Site> {
    let mut next = sites.to_vec();
    let from = next[task];
    if !matches!(site, Site::Bridge(_))
        && let Some(other) = next.iter().position(|&current| current == site)
    {
        next[other] = from;
    }
    next[task] = site;
    next
}

#[cfg(test)]
#[path = "../tests/unit/search.rs"]
mod tests;

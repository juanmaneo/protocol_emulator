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
mod tests {
    use super::*;
    use crate::hardware::Side;
    use crate::software::{Edge, Task};

    fn buffer(name: &str, words: usize) -> Task {
        Task {
            name: name.to_owned(),
            kind: TaskKind::Buffer { words },
        }
    }

    fn kernel(name: &str) -> Task {
        Task {
            name: name.to_owned(),
            kind: TaskKind::Kernel { macs: 1 },
        }
    }

    #[test]
    fn search_never_scores_worse_than_the_greedy_start() {
        let tasks = vec![kernel("k0"), kernel("k1"), buffer("a", 8), buffer("b", 8)];
        let edges = vec![
            Edge {
                from: 0,
                to: 2,
                bits_per_cycle: 16,
            },
            Edge {
                from: 1,
                to: 3,
                bits_per_cycle: 16,
            },
            Edge {
                from: 3,
                to: 0,
                bits_per_cycle: 4,
            },
        ];
        let graph = TaskGraph::new(tasks, edges).expect("graph");
        let hw = Hardware::grid();
        let greedy = place(&graph, &hw).expect("places");
        let greedy_score = evaluate(&graph, &hw, &greedy).score();
        let found = partition(&graph, &hw).expect("partitions");
        assert!(found.report.score() <= greedy_score);
        assert!(found.report.is_legal(), "{:?}", found.report);
    }

    #[test]
    fn search_is_deterministic() {
        let tasks = vec![kernel("k0"), kernel("k1"), buffer("a", 8)];
        let edges = vec![Edge {
            from: 0,
            to: 2,
            bits_per_cycle: 16,
        }];
        let graph = TaskGraph::new(tasks, edges).expect("graph");
        let hw = Hardware::grid();
        assert_eq!(
            partition(&graph, &hw).expect("partitions"),
            partition(&graph, &hw).expect("partitions")
        );
    }

    #[test]
    fn move_into_a_taken_site_swaps_the_two_tasks() {
        let sites = vec![Site::Etpu(0), Site::Etpu(1)];
        assert_eq!(
            moved(&sites, 0, Site::Etpu(1)),
            vec![Site::Etpu(1), Site::Etpu(0)]
        );
    }

    #[test]
    fn move_into_a_bridge_keeps_the_other_buffers_in_place() {
        let sites = vec![Site::Bridge(Side::North), Site::Bridge(Side::North)];
        assert_eq!(
            moved(&sites, 1, Site::Bridge(Side::North)),
            vec![Site::Bridge(Side::North), Site::Bridge(Side::North)]
        );
    }
}

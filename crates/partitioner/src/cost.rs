// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks a placement against the grid and scores it. Structural violations count first, then the
//! bits that overload a link, then the traffic. The placer compares placements in that order.

use thiserror::Error;

use crate::hardware::{BRIDGES, Hardware, SITES, Side, Site};
use crate::placement::Placement;
use crate::software::{PinUse, Task, TaskGraph, TaskKind};

/// Names a rule that a placement breaks.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Violation {
    #[error("task {task} cannot sit on {site}")]
    WrongSite { task: String, site: Site },
    #[error("task {task} shares {site}, which holds one task")]
    SiteTaken { task: String, site: Site },
    #[error("task {task} has {words} words, instruction memory holds {capacity}")]
    ImemOverflow {
        task: String,
        words: usize,
        capacity: usize,
    },
    #[error("{bridge} bridge SRAM holds {words} words, the macro holds {capacity}")]
    SramOverflow {
        bridge: Side,
        words: usize,
        capacity: usize,
    },
    #[error("task {task} uses pins, so it must sit on tiny CPU 0, not {site}")]
    PinSite { task: String, site: Site },
    #[error("edge {edge} has no route")]
    Unreachable { edge: usize },
    #[error("link {link} carries {load} bits per cycle on {wires} wires")]
    LinkOverload { link: usize, load: u64, wires: u32 },
}

/// Holds the outcome of checking a placement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub violations: Vec<Violation>,
    /// Holds the bit-hops per cycle: each edge's bits times the links it crosses.
    pub traffic: u64,
    /// Holds the bits per cycle on each link, both directions added. The index matches
    /// `Hardware::links`.
    pub link_load: Vec<u64>,
}

impl Report {
    pub fn is_legal(&self) -> bool {
        self.violations.is_empty()
    }

    pub(crate) fn score(&self) -> Score {
        let mut structural = 0;
        let mut overload = 0;
        for violation in &self.violations {
            match *violation {
                Violation::LinkOverload { load, wires, .. } => {
                    overload += load.saturating_sub(u64::from(wires));
                }
                _ => structural += 1,
            }
        }
        Score {
            structural,
            overload,
            traffic: self.traffic,
        }
    }
}

/// Orders placements: fewer structural violations first, then less overload, then less traffic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Score {
    structural: usize,
    overload: u64,
    traffic: u64,
}

/// Checks `placement` of `graph` on `hw`. Every violation is listed, so a caller can see all of
/// them at once.
pub fn evaluate(graph: &TaskGraph, hw: &Hardware, placement: &Placement) -> Report {
    let sites = placement.sites();
    let mut violations = Vec::new();
    check_sites(graph, hw, sites, &mut violations);

    let mut link_load = vec![0u64; hw.links().len()];
    let mut traffic = 0u64;
    for (index, edge) in graph.edges().iter().enumerate() {
        match hw.route(sites[edge.from], sites[edge.to]) {
            Some(path) => {
                let bits = u64::from(edge.bits_per_cycle);
                for &link in path {
                    link_load[link] += bits;
                }
                traffic += bits * path.len() as u64;
            }
            None => violations.push(Violation::Unreachable { edge: index }),
        }
    }
    for (index, (link, &load)) in hw.links().iter().zip(&link_load).enumerate() {
        if load > u64::from(link.wires) {
            violations.push(Violation::LinkOverload {
                link: index,
                load,
                wires: link.wires,
            });
        }
    }
    Report {
        violations,
        traffic,
        link_load,
    }
}

fn check_sites(graph: &TaskGraph, hw: &Hardware, sites: &[Site], violations: &mut Vec<Violation>) {
    let mut holder = [false; SITES];
    let mut sram_used = [0usize; BRIDGES];
    for (task, &site) in graph.tasks().iter().zip(sites) {
        if !site.is_valid() {
            violations.push(Violation::WrongSite {
                task: task.name.clone(),
                site,
            });
            continue;
        }
        match (&task.kind, site) {
            (TaskKind::Program(program), Site::Cpu(_)) => {
                if program.words().len() > hw.imem_words() {
                    violations.push(Violation::ImemOverflow {
                        task: task.name.clone(),
                        words: program.words().len(),
                        capacity: hw.imem_words(),
                    });
                }
                if program.pins() != PinUse::default() && site != Site::Cpu(0) {
                    violations.push(Violation::PinSite {
                        task: task.name.clone(),
                        site,
                    });
                }
                claim(task, site, &mut holder, violations);
            }
            (TaskKind::Buffer { words }, Site::Bridge(side)) => {
                sram_used[side.ordinal()] += *words;
            }
            (TaskKind::Kernel { .. }, Site::Etpu(_)) => claim(task, site, &mut holder, violations),
            _ => violations.push(Violation::WrongSite {
                task: task.name.clone(),
                site,
            }),
        }
    }
    for side in Side::ALL {
        let words = sram_used[side.ordinal()];
        if words > hw.sram_words() {
            violations.push(Violation::SramOverflow {
                bridge: side,
                words,
                capacity: hw.sram_words(),
            });
        }
    }
}

/// Marks `site` as held by `task`. A second task on the same site is a violation.
fn claim(task: &Task, site: Site, holder: &mut [bool; SITES], violations: &mut Vec<Violation>) {
    let taken = &mut holder[site.index()];
    if *taken {
        violations.push(Violation::SiteTaken {
            task: task.name.clone(),
            site,
        });
    } else {
        *taken = true;
    }
}

#[cfg(test)]
#[path = "../tests/unit/cost.rs"]
mod tests;

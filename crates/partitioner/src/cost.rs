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
mod tests {
    use super::*;
    use crate::hardware::SRAM_WORDS;
    use crate::software::{Edge, Program};

    fn kernel(name: &str) -> Task {
        Task {
            name: name.to_owned(),
            kind: TaskKind::Kernel { macs: 1 },
        }
    }

    fn buffer(name: &str, words: usize) -> Task {
        Task {
            name: name.to_owned(),
            kind: TaskKind::Buffer { words },
        }
    }

    fn uart() -> Task {
        Task {
            name: "uart".to_owned(),
            kind: TaskKind::Program(
                Program::assemble("uart", include_str!("../../../examples/uart_tx.asm"))
                    .expect("the example assembles"),
            ),
        }
    }

    fn placement(sites: Vec<Site>) -> Placement {
        Placement::new(sites)
    }

    #[test]
    fn two_kernels_on_one_etpu_share_a_site() {
        let graph = TaskGraph::new(vec![kernel("a"), kernel("b")], Vec::new()).expect("graph");
        let report = evaluate(
            &graph,
            &Hardware::grid(),
            &placement(vec![Site::Etpu(0), Site::Etpu(0)]),
        );
        assert_eq!(
            report.violations,
            vec![Violation::SiteTaken {
                task: "b".to_owned(),
                site: Site::Etpu(0),
            }]
        );
        assert!(!report.is_legal());
    }

    #[test]
    fn pin_program_off_cpu_zero_breaks_the_pin_rule() {
        let graph = TaskGraph::new(vec![uart()], Vec::new()).expect("graph");
        let report = evaluate(&graph, &Hardware::grid(), &placement(vec![Site::Cpu(1)]));
        assert_eq!(
            report.violations,
            vec![Violation::PinSite {
                task: "uart".to_owned(),
                site: Site::Cpu(1),
            }]
        );
    }

    #[test]
    fn buffer_on_a_cpu_is_a_wrong_site() {
        let graph = TaskGraph::new(vec![buffer("b", 1)], Vec::new()).expect("graph");
        let report = evaluate(&graph, &Hardware::grid(), &placement(vec![Site::Cpu(2)]));
        assert_eq!(
            report.violations,
            vec![Violation::WrongSite {
                task: "b".to_owned(),
                site: Site::Cpu(2),
            }]
        );
    }

    #[test]
    fn oversized_bridge_is_reported_with_its_side() {
        let graph =
            TaskGraph::new(vec![buffer("a", 40), buffer("b", 40)], Vec::new()).expect("graph");
        let report = evaluate(
            &graph,
            &Hardware::grid(),
            &placement(vec![Site::Bridge(Side::West), Site::Bridge(Side::West)]),
        );
        assert_eq!(
            report.violations,
            vec![Violation::SramOverflow {
                bridge: Side::West,
                words: 80,
                capacity: SRAM_WORDS,
            }]
        );
    }

    #[test]
    fn both_directions_share_the_port_wires() {
        let tasks = vec![kernel("k"), buffer("b", 1)];
        let edges = vec![
            Edge {
                from: 0,
                to: 1,
                bits_per_cycle: 30,
            },
            Edge {
                from: 1,
                to: 0,
                bits_per_cycle: 30,
            },
        ];
        let graph = TaskGraph::new(tasks, edges).expect("graph");
        let hw = Hardware::grid();
        let report = evaluate(
            &graph,
            &hw,
            &placement(vec![Site::Etpu(0), Site::Bridge(Side::North)]),
        );
        assert_eq!(report.traffic, 60);
        let port = hw
            .route(Site::Etpu(0), Site::Bridge(Side::North))
            .and_then(|path| path.first().copied())
            .expect("eTPU 0 has a direct port to the North bridge");
        assert_eq!(report.link_load[port], 60);
        assert_eq!(
            report.violations,
            vec![Violation::LinkOverload {
                link: port,
                load: 60,
                wires: 48,
            }]
        );
        assert_eq!(report.score().overload, 12);
    }
}

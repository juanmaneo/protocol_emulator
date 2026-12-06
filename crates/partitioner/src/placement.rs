// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Holds a placement, one site per task, and the greedy placement that starts the search.

use crate::PartitionError;
use crate::hardware::{CPUS, ETPUS, Hardware, Side, Site};
use crate::software::{PinUse, TaskGraph, TaskKind};

/// Holds the site of every task, in the order of the task list of the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    sites: Vec<Site>,
}

impl Placement {
    pub const fn new(sites: Vec<Site>) -> Self {
        Self { sites }
    }

    pub fn sites(&self) -> &[Site] {
        &self.sites
    }
}

/// Places every task with the first site that has room for it. Pinned programs go first, so they
/// get tiny CPU 0 before an unpinned program can take it. The result ignores traffic; the search
/// in `search` improves it.
pub fn place(graph: &TaskGraph, hw: &Hardware) -> Result<Placement, PartitionError> {
    let tasks = graph.tasks();
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_by_key(|&index| match &tasks[index].kind {
        TaskKind::Program(program) if program.pins() != PinUse::default() => 0,
        TaskKind::Program(_) => 1,
        TaskKind::Buffer { .. } => 2,
        TaskKind::Kernel { .. } => 3,
    });

    let mut sites: Vec<Option<Site>> = vec![None; tasks.len()];
    let mut cpu_taken = [false; CPUS];
    let mut etpu_taken = [false; ETPUS];
    let mut sram_used = [0usize; Side::ALL.len()];
    for index in order {
        let task = &tasks[index];
        let site = match &task.kind {
            TaskKind::Program(program) => {
                let pinned = program.pins() != PinUse::default();
                let fits = program.words().len() <= hw.imem_words();
                let cpu = (0..CPUS)
                    .filter(|&cpu| fits && (!pinned || cpu == 0))
                    .find(|&cpu| !cpu_taken[cpu]);
                if let Some(cpu) = cpu {
                    cpu_taken[cpu] = true;
                }
                cpu.map(Site::Cpu)
            }
            TaskKind::Buffer { words } => {
                let side = Side::ALL
                    .into_iter()
                    .find(|side| sram_used[side.ordinal()] + words <= hw.sram_words());
                if let Some(side) = side {
                    sram_used[side.ordinal()] += words;
                }
                side.map(Site::Bridge)
            }
            TaskKind::Kernel { .. } => {
                let etpu = (0..ETPUS).find(|&etpu| !etpu_taken[etpu]);
                if let Some(etpu) = etpu {
                    etpu_taken[etpu] = true;
                }
                etpu.map(Site::Etpu)
            }
        };
        let site = site.ok_or_else(|| PartitionError::Unplaceable {
            task: task.name.clone(),
        })?;
        sites[index] = Some(site);
    }
    Ok(Placement::new(sites.into_iter().flatten().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::software::{Program, Task};
    use protocol_emulator::asm::Assembled;

    fn program(name: &str, source: &str) -> Task {
        Task {
            name: name.to_owned(),
            kind: TaskKind::Program(Program::assemble(name, source).expect("assembles")),
        }
    }

    fn oversized(name: &str, words: usize) -> Task {
        let listing: Vec<Assembled> = (0..words)
            .map(|i| Assembled {
                word: 0xE000,
                line: i + 1,
                text: "nop".to_owned(),
            })
            .collect();
        Task {
            name: name.to_owned(),
            kind: TaskKind::Program(
                Program::from_listing(name, &listing).expect("nop words are legal"),
            ),
        }
    }

    fn graph(tasks: Vec<Task>) -> TaskGraph {
        TaskGraph::new(tasks, Vec::new()).expect("graph")
    }

    #[test]
    fn program_longer_than_instruction_memory_is_unplaceable() {
        let graph = graph(vec![oversized("long", Hardware::grid().imem_words() + 1)]);
        let error = place(&graph, &Hardware::grid()).expect_err("too long");
        assert_eq!(
            error,
            PartitionError::Unplaceable {
                task: "long".to_owned()
            }
        );
    }

    #[test]
    fn buffers_spill_to_the_next_bridge_when_one_is_full() {
        let buffer = |name: &str| Task {
            name: name.to_owned(),
            kind: TaskKind::Buffer {
                words: crate::hardware::SRAM_WORDS,
            },
        };
        let graph = graph(vec![buffer("a"), buffer("b")]);
        let placement = place(&graph, &Hardware::grid()).expect("places");
        assert_eq!(
            placement.sites(),
            &[Site::Bridge(Side::North), Site::Bridge(Side::East)]
        );
    }

    #[test]
    fn pinned_program_takes_cpu_zero_before_an_unpinned_one() {
        let graph = graph(vec![
            program("idle", "ldi r1, 3\ndly 2\njmp 0\n"),
            program("uart", include_str!("../../../examples/uart_tx.asm")),
        ]);
        let placement = place(&graph, &Hardware::grid()).expect("places");
        assert_eq!(placement.sites(), &[Site::Cpu(1), Site::Cpu(0)]);
    }

    #[test]
    fn kernels_fill_the_etpus_in_order() {
        let kernel = |name: &str| Task {
            name: name.to_owned(),
            kind: TaskKind::Kernel { macs: 1 },
        };
        let graph = graph(vec![kernel("a"), kernel("b")]);
        let placement = place(&graph, &Hardware::grid()).expect("places");
        assert_eq!(placement.sites(), &[Site::Etpu(0), Site::Etpu(1)]);
    }
}

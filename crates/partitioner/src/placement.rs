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
#[path = "../tests/unit/placement.rs"]
mod tests;

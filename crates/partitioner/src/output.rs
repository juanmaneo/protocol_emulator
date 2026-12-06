// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Writes a partition as text: the placement, the routes, one `.hex` listing per tiny CPU and a
//! cost report. The `.hex` format matches the files in `examples/`.

use std::fmt::Write;

use crate::hardware::{Hardware, Site};
use crate::search::Partition;
use crate::software::{Task, TaskGraph, TaskKind};

/// Lists which site holds each task.
pub fn placement_table(graph: &TaskGraph, partition: &Partition) -> String {
    let mut text = String::from("task                 kind      site\n");
    for (task, &site) in graph.tasks().iter().zip(partition.placement.sites()) {
        let _ = writeln!(text, "{:<20} {:<9} {site}", task.name, kind_name(task));
    }
    text
}

/// Lists the links each edge crosses. An edge with no route is written as such.
pub fn route_table(graph: &TaskGraph, hw: &Hardware, partition: &Partition) -> String {
    let mut text = String::from("from -> to                                   links\n");
    let sites = partition.placement.sites();
    for edge in graph.edges() {
        let from = &graph.tasks()[edge.from].name;
        let to = &graph.tasks()[edge.to].name;
        let label = format!("{from} -> {to}");
        let path = match hw.route(sites[edge.from], sites[edge.to]) {
            Some(path) => path
                .iter()
                .map(|&link| link_name(hw, link))
                .collect::<Vec<_>>()
                .join(", "),
            None => "no route".to_owned(),
        };
        let _ = writeln!(text, "{label:<44} {path}");
    }
    text
}

/// Returns the listing of the program on each tiny CPU, as `(cpu, text)` pairs. A CPU with no
/// program is left out. The text has the same format as the `.hex` files in `examples/`.
pub fn cpu_listings(graph: &TaskGraph, partition: &Partition) -> Vec<(usize, String)> {
    let mut listings = Vec::new();
    for (task, &site) in graph.tasks().iter().zip(partition.placement.sites()) {
        let (TaskKind::Program(program), Site::Cpu(cpu)) = (&task.kind, site) else {
            continue;
        };
        let mut text = format!(
            "# Assembled from {} by the partitioner. Do not edit.\n",
            task.name
        );
        for item in program.listing() {
            let _ = writeln!(text, "{:04X}  # {}", item.word, item.text);
        }
        listings.push((cpu, text));
    }
    listings.sort_by_key(|&(cpu, _)| cpu);
    listings
}

/// Writes the cost report: the violations, the traffic and the load on each link.
pub fn cost_report(hw: &Hardware, partition: &Partition) -> String {
    let report = &partition.report;
    let mut text = String::new();
    if report.is_legal() {
        text.push_str("legal placement\n");
    } else {
        let _ = writeln!(text, "{} violation(s):", report.violations.len());
        for violation in &report.violations {
            let _ = writeln!(text, "  {violation}");
        }
    }
    let _ = writeln!(text, "traffic: {} bit-hops per cycle", report.traffic);
    text.push_str("links:\n");
    for (index, (link, &load)) in hw.links().iter().zip(&report.link_load).enumerate() {
        let _ = writeln!(
            text,
            "  {:<34} {load:>4} / {:<3} wires",
            link_name(hw, index),
            link.wires
        );
    }
    text
}

const fn kind_name(task: &Task) -> &'static str {
    match task.kind {
        TaskKind::Program(_) => "program",
        TaskKind::Buffer { .. } => "buffer",
        TaskKind::Kernel { .. } => "kernel",
    }
}

fn link_name(hw: &Hardware, index: usize) -> String {
    let link = hw.links()[index];
    format!("{}-{}", link.a, link.b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Side;
    use crate::placement::Placement;
    use crate::software::{Edge, Task};

    #[test]
    fn report_names_each_edge_route_and_link() {
        let tasks = vec![
            Task {
                name: "k".to_owned(),
                kind: TaskKind::Kernel { macs: 1 },
            },
            Task {
                name: "a".to_owned(),
                kind: TaskKind::Buffer { words: 1 },
            },
        ];
        let edges = vec![Edge {
            from: 0,
            to: 1,
            bits_per_cycle: 8,
        }];
        let graph = TaskGraph::new(tasks, edges).expect("graph");
        let hw = Hardware::grid();
        let placement = Placement::new(vec![Site::Etpu(0), Site::Bridge(Side::North)]);
        let partition = crate::search::Partition {
            report: crate::cost::evaluate(&graph, &hw, &placement),
            placement,
        };
        let routes = route_table(&graph, &hw, &partition);
        assert!(routes.contains("k -> a"), "{routes}");
        assert!(routes.contains("eTPU 0-North bridge"), "{routes}");
        let report = cost_report(&hw, &partition);
        assert!(report.starts_with("legal placement\n"), "{report}");
        assert!(report.contains("traffic: 8 bit-hops per cycle"), "{report}");
    }
}

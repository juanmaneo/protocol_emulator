// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the partitioner on a task graph file and writes the result to a directory.
//!
//! `partitioner <graph> [out-dir]` writes `placement.txt`, `routes.txt`, `cost.txt` and one
//! `cpu<N>.hex` per tiny CPU that has a program. The default output directory is
//! `target/partitioner`, so `cargo clean` removes it. The exit status is 1 when the placement
//! breaks a rule, and the files are still written so the violations can be read.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use partitioner::graph::read_graph;
use partitioner::hardware::Hardware;
use partitioner::output::{cost_report, cpu_listings, placement_table, route_table};
use partitioner::search::partition;

/// Holds the default output directory under `target/`.
const DEFAULT_OUT_DIR: &str = "target/partitioner";

const USAGE: &str = "usage: partitioner <graph> [out-dir]";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("partitioner: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Partitions the graph and writes the files. Returns whether the placement is legal.
fn run() -> Result<bool> {
    let args: Vec<String> = env::args().skip(1).collect();
    let (graph_path, out_dir) = match args.as_slice() {
        [graph] => (PathBuf::from(graph), PathBuf::from(DEFAULT_OUT_DIR)),
        [graph, out] => (PathBuf::from(graph), PathBuf::from(out)),
        _ => bail!("{USAGE}"),
    };
    let graph =
        read_graph(&graph_path).with_context(|| format!("reading {}", graph_path.display()))?;
    let hw = Hardware::grid();
    let result = partition(&graph, &hw).context("partitioning")?;

    fs::create_dir_all(&out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
    write(&out_dir, "placement.txt", &placement_table(&graph, &result))?;
    write(&out_dir, "routes.txt", &route_table(&graph, &hw, &result))?;
    write(&out_dir, "cost.txt", &cost_report(&hw, &result))?;
    for (cpu, text) in cpu_listings(&graph, &result) {
        write(&out_dir, &format!("cpu{cpu}.hex"), &text)?;
    }
    print!("{}", cost_report(&hw, &result));
    println!("wrote {}", out_dir.display());
    Ok(result.report.is_legal())
}

fn write(dir: &Path, name: &str, text: &str) -> Result<()> {
    let path = dir.join(name);
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::tools::{Scratch, capture, run};

const DEFAULT_CYCLES: &str = "5000000";
const RUST_BINARY: &str = "target/x86_64-unknown-linux-musl/release/protocol_emulator";
const PROGRAM: &str = "examples/toggle.hex";

pub(crate) fn run_benchmark(root: &Path, cycles: &str) -> Result<()> {
    let cycles = cycles
        .parse::<u64>()
        .context("benchmark cycle count must be a positive integer")?;
    ensure!(
        cycles > 0,
        "benchmark cycle count must be a positive integer"
    );

    let build_dir = root.join("target/dune/ocaml");
    let ocaml_binary = build_dir.join("default/bin/main.exe");
    let scratch = Scratch::new(root, "benchmark")?;
    let table = scratch.path().join("table.md");

    run(Command::new("cargo")
        .current_dir(root)
        .args(["build", "-q", "--release", "--manifest-path"])
        .arg(root.join("Cargo.toml")))?;

    run(Command::new("dune")
        .current_dir(root.join("ocaml"))
        .env("DUNE_BUILD_DIR", &build_dir)
        .args(["clean"]))?;
    run(Command::new("dune")
        .current_dir(root.join("ocaml"))
        .env("DUNE_BUILD_DIR", &build_dir)
        .env("DUNE_CACHE", "disabled")
        .args(["build", "--profile", "release", "./bin/main.exe"]))?;

    let rust_command = benchmark_command(&root.join(RUST_BINARY), &root.join(PROGRAM), cycles);
    let ocaml_command = benchmark_command(&ocaml_binary, &root.join(PROGRAM), cycles);
    run(Command::new("hyperfine")
        .current_dir(root)
        .args([
            "--warmup",
            "2",
            "--runs",
            "10",
            "--shell=none",
            "--export-markdown",
        ])
        .arg(&table)
        .arg(rust_command)
        .arg(ocaml_command))?;

    let table = fs::read_to_string(&table).context("hyperfine did not write its markdown table")?;
    let cpu = cpu_model();
    let load = fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|contents| {
            contents
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|load| !load.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());
    let threads = command_text("nproc", &["--all"])?;
    let platform = command_text("uname", &["-sm"])?;

    let report = format!(
        "# Software model benchmark\n\n\
         Written by `cargo xtask benchmark`. Re-run the task rather than editing this file.\n\n\
         Program: `examples/toggle.hex`, {cycles} cycles, trace to `/dev/null`.\n\
         Machine: {cpu}, {threads} threads, {platform}. Load average at start: {load}.\n\
         Rust: `cargo build --release`. OCaml: `dune build --profile release` (ocamlopt, native).\n\n\
         {table}"
    );
    fs::write(root.join("docs/benchmark.md"), report).context("write docs/benchmark.md")?;
    println!("wrote docs/benchmark.md");
    Ok(())
}

fn benchmark_command(binary: &Path, program: &Path, cycles: u64) -> String {
    format!(
        "{} {} {cycles}",
        quote_argument(&binary.display().to_string()),
        quote_argument(&program.display().to_string())
    )
}

fn quote_argument(argument: &str) -> String {
    format!(
        "\"{}\"",
        argument.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

fn cpu_model() -> String {
    fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|contents| {
            contents.lines().find_map(|line| {
                line.strip_prefix("model name\t: ")
                    .or_else(|| line.strip_prefix("model name : "))
                    .map(str::to_owned)
            })
        })
        .unwrap_or_else(|| "unknown CPU".to_owned())
}

fn command_text(program: &str, args: &[&str]) -> Result<String> {
    let output = capture(Command::new(program).args(args))?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub(crate) const fn default_cycles() -> &'static str {
    DEFAULT_CYCLES
}

#[cfg(test)]
mod tests {
    use super::{benchmark_command, quote_argument};
    use std::path::Path;

    #[test]
    fn command_arguments_are_quoted_for_hyperfine_without_a_shell() {
        assert_eq!(
            benchmark_command(
                Path::new("/tmp/build app"),
                Path::new("examples/toggle.hex"),
                42
            ),
            "\"/tmp/build app\" \"examples/toggle.hex\" 42"
        );
        assert_eq!(quote_argument("a\\b\"c"), "\"a\\\\b\\\"c\"");
    }
}

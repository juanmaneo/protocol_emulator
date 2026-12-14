// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Compares the software models on every example program, as `scripts/diff_traces.sh` does. The
//! Rust model is the reference. For each program without LD or ST and each of four pin inputs,
//! the OCaml model, the Hardcaml netlist and the SystemC model must print the same stdout and
//! stderr and exit with the same status. Only the Rust model has the memory port, so a program
//! with LD or ST is skipped here; `scripts/sv_check.sh` compares those by their events.

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use crate::error::Context;
use crate::{Error, Result};

use crate::systemc::{self, Action};
use crate::{EXAMPLES_DIR, cargo, owned};

/// The cycle count when the command line gives none.
pub const DEFAULT_CYCLES: &str = "200";
/// The pin inputs that every program runs with, as the hex that the emulators read.
const PINS: [&str; 4] = ["00", "02", "A5", "FF"];
/// Holds the OCaml build, relative to the repository root. The OCaml build sets this directory
/// through `DUNE_BUILD_DIR`, so an instrumented build elsewhere is never reused.
const OCAML_BUILD_DIR: &str = "target/dune/ocaml";
/// Holds the Rust model, relative to the repository root. The musl target is the default of
/// `.cargo/config.toml`.
const RUST_EXE: &str = "target/x86_64-unknown-linux-musl/debug/protocol_emulator";
/// Holds the SystemC model, relative to the repository root.
const SYSTEMC_EXE: &str = "target/systemc/pe_cli";
/// The most differing lines that one mismatch reports for each stream.
const MAX_DIFF_LINES: usize = 10;

/// Names the executables that the comparison runs. Each is an emulator that takes a program, a
/// cycle count and a pin input, as the Rust CLI does.
#[derive(Debug)]
pub struct Models {
    /// The reference model.
    pub rust: PathBuf,
    /// The OCaml software model.
    pub ocaml: PathBuf,
    /// The Hardcaml netlist.
    pub hardcaml: PathBuf,
    /// The SystemC model.
    pub systemc: PathBuf,
}

impl Models {
    /// Returns the executables that the build writes under the repository `root`.
    pub fn built(root: &Path) -> Self {
        Self {
            rust: root.join(RUST_EXE),
            ocaml: root.join(OCAML_BUILD_DIR).join("default/bin/main.exe"),
            hardcaml: root
                .join(OCAML_BUILD_DIR)
                .join("default/hardcaml/bin/hardcaml_emulator.exe"),
            systemc: root.join(SYSTEMC_EXE),
        }
    }
}

/// Counts what the comparison did, and holds one block of text for each mismatch.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    /// Runs made: one per program and pin input that has no LD or ST.
    pub runs: usize,
    /// Programs skipped because they hold an LD or ST word.
    pub skipped: usize,
    /// Model comparisons made: three per run, one for each model that is compared with Rust.
    pub comparisons: usize,
    /// The blocks that report the comparisons that differ, in the order they were made.
    pub mismatches: Vec<String>,
}

/// Rebuilds the models, compares them on every program and prints the result. A mismatch fails
/// the task, after every mismatch has been printed.
///
/// # Errors
/// Returns a typed build, input, command, or [`crate::Error::ModelMismatch`] failure.
pub fn run(root: &Path, cycles: &str) -> Result<()> {
    build_models(root)?;
    let comparison = compare(root, cycles, &Models::built(root))?;
    for mismatch in &comparison.mismatches {
        println!("{mismatch}");
    }
    if !comparison.mismatches.is_empty() {
        return Err(Error::ModelMismatch {
            mismatches: comparison.mismatches.len(),
            comparisons: comparison.comparisons,
        });
    }
    println!(
        "all {} runs identical across 4 models ({cycles} cycles); {} programs with LD/ST not run \
         (no memory port in OCaml, Hardcaml or SystemC)",
        comparison.runs, comparison.skipped
    );
    Ok(())
}

/// Compares the three models with the Rust model on every program under `root/examples` that has
/// no LD or ST, with each pin input. The models are passed in, so a test can run fake ones.
///
/// # Errors
/// Returns a typed parse, filesystem, or process-launch error. A model's nonzero exit status
/// is compared with the reference status rather than treated as a launch failure.
pub fn compare(root: &Path, cycles: &str, models: &Models) -> Result<Comparison> {
    cycles
        .parse::<u64>()
        .with_context(|| format!("bad cycle count {cycles:?}"))?;
    let others = [
        ("ocaml", &models.ocaml),
        ("hardcaml", &models.hardcaml),
        ("systemc", &models.systemc),
    ];
    let mut comparison = Comparison::default();
    for program in hex_programs(root)? {
        let listing = fs::read_to_string(&program)
            .with_context(|| format!("cannot read {}", program.display()))?;
        if has_memory_op(&listing).with_context(|| program.display().to_string())? {
            comparison.skipped += 1;
            continue;
        }
        let name = program
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        for pins in PINS {
            comparison.runs += 1;
            let reference = run_model(&models.rust, &program, cycles, pins)?;
            for (model, exe) in others {
                let candidate = run_model(exe, &program, cycles, pins)?;
                comparison.comparisons += 1;
                comparison
                    .mismatches
                    .extend(mismatch(model, &name, pins, &reference, &candidate));
            }
        }
    }
    Ok(comparison)
}

/// Says whether an assembled listing holds an LD or ST word. Such a word has bit 15 set and bits
/// 14:12 all set, which is the memory group of the ISA. Comments after `#` are ignored.
///
/// # Errors
/// Returns the original integer parse error with line and word context for invalid hex words.
pub fn has_memory_op(listing: &str) -> Result<bool> {
    for (index, line) in listing.lines().enumerate() {
        let code = line.split_once('#').map_or(line, |(code, _)| code);
        for word in code.split_whitespace() {
            let value = u16::from_str_radix(word, 16)
                .with_context(|| format!("line {}: bad word {word:?}", index + 1))?;
            if value & 0xF000 == 0xF000 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Builds the models in the order `scripts/diff_traces.sh` does. The OCaml build is plain, because
/// dune does not track BISECT_ENABLE, so a leftover instrumented build must go. SystemC is always
/// rebuilt so its binary keeps the RUNPATH of the selected install.
fn build_models(root: &Path) -> Result<()> {
    cargo(
        root,
        &owned(&["build", "-q", "--manifest-path", "Cargo.toml"]),
    )?;
    let ocaml = root.join("ocaml");
    let build_dir = root.join(OCAML_BUILD_DIR);
    run_tool(
        Command::new("dune")
            .arg("clean")
            .current_dir(&ocaml)
            .env("DUNE_BUILD_DIR", &build_dir),
        "dune clean",
    )?;
    run_tool(
        Command::new("dune")
            .args([
                "build",
                "./bin/main.exe",
                "./hardcaml/bin/hardcaml_emulator.exe",
            ])
            .current_dir(&ocaml)
            .env("DUNE_BUILD_DIR", &build_dir)
            .env("DUNE_CACHE", "disabled"),
        "dune build",
    )?;
    systemc::run(root, Action::Build)
}

/// Runs an external tool and fails, naming it, unless it succeeds. The tool's output is left on
/// the terminal, so a failed build shows its own errors.
fn run_tool(command: &mut Command, what: &str) -> Result<()> {
    let status = command.status().map_err(|source| Error::CommandSpawn {
        command: what.to_owned(),
        source,
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::CommandFailed {
            command: format!("`{what}`"),
            status,
        })
    }
}

/// Holds what one model printed and how it exited.
struct Run {
    status: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Runs one model on a program with one pin input and keeps its output and exit status.
fn run_model(exe: &Path, program: &Path, cycles: &str, pins: &str) -> Result<Run> {
    let output = Command::new(exe)
        .arg(program)
        .arg(cycles)
        .arg(pins)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| Error::CommandSpawn {
            command: exe.display().to_string(),
            source,
        })?;
    Ok(Run {
        status: exit_status(output.status),
        stdout: output.stdout,
        stderr: output.stderr,
    })
}

/// Returns the exit status as a shell reports it: the exit code, or 128 plus the signal that
/// ended the process.
fn exit_status(status: ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(-1)
}

/// Returns the report of one comparison that differs, or `None` when the model agrees with the
/// Rust model on the status, stdout and stderr.
fn mismatch(
    model: &str,
    program: &str,
    pins: &str,
    reference: &Run,
    candidate: &Run,
) -> Option<String> {
    if reference.status == candidate.status
        && reference.stdout == candidate.stdout
        && reference.stderr == candidate.stderr
    {
        return None;
    }
    let mut lines = vec![format!(
        "MISMATCH: {model} vs rust on {program} pins={pins}"
    )];
    if reference.status != candidate.status {
        lines.push(format!(
            "  exit status: rust {}, {model} {}",
            reference.status, candidate.status
        ));
    }
    lines.extend(differing_lines(
        "stdout",
        model,
        &reference.stdout,
        &candidate.stdout,
    ));
    lines.extend(differing_lines(
        "stderr",
        model,
        &reference.stderr,
        &candidate.stderr,
    ));
    Some(lines.join("\n"))
}

/// Returns up to `MAX_DIFF_LINES` lines of one stream that differ, numbered from one. A line that
/// one side lacks is shown as missing.
fn differing_lines(stream: &str, model: &str, reference: &[u8], candidate: &[u8]) -> Vec<String> {
    let reference = String::from_utf8_lossy(reference);
    let candidate = String::from_utf8_lossy(candidate);
    let reference: Vec<&str> = reference.lines().collect();
    let candidate: Vec<&str> = candidate.lines().collect();
    (0..reference.len().max(candidate.len()))
        .filter(|&index| reference.get(index) != candidate.get(index))
        .take(MAX_DIFF_LINES)
        .map(|index| {
            format!(
                "  {stream} line {}: rust {}, {model} {}",
                index + 1,
                shown(reference.get(index).copied()),
                shown(candidate.get(index).copied())
            )
        })
        .collect()
}

/// Quotes a line for a report, or says that the stream has no such line.
fn shown(line: Option<&str>) -> String {
    line.map_or_else(|| "(no line)".to_owned(), |line| format!("{line:?}"))
}

/// Lists the `.hex` files in `root/examples`, sorted by name, so the runs and the reports come in
/// a fixed order.
fn hex_programs(root: &Path) -> Result<Vec<PathBuf>> {
    let dir = root.join(EXAMPLES_DIR);
    let mut programs = Vec::new();
    for entry in fs::read_dir(&dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry
            .with_context(|| format!("cannot read {}", dir.display()))?
            .path();
        if path.extension().is_some_and(|ext| ext == "hex") {
            programs.push(path);
        }
    }
    programs.sort();
    Ok(programs)
}

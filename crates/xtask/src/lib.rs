// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Implements the repository tasks, which run as `cargo xtask <task>` through the alias in
//! `.cargo/config.toml`. `main.rs` parses the command line and runs a [`Task`] on the repository
//! root, so the tests can run every task against a scratch repository.
//!
//! The `coverage` task measures line, region and function coverage of the `protocol_emulator`
//! crate with cargo-llvm-cov. It fails unless all three are 100% and every source file with
//! potentially executable code appears in the report. xtask itself is tooling and is not measured.
//!
//! The `examples [name...]` task assembles `examples/<name>.asm` into `examples/<name>.hex`.
//! Without names, every `.asm` file in `examples/` is assembled.
//!
//! The `fpga` task assembles `examples/spi_master.asm` into `target/fpga/spi_master_rom.sv`, a ROM
//! module that the FPGA top loads into instruction memory.
//!
//! The `cleanup` task deletes the `bisect*.coverage` files that bisect_ppx leaves behind when
//! an instrumented OCaml binary runs. It searches the whole repository except `.git`, because
//! `coverage-ocaml` writes those files under `target/`.
//!
//! The `diff-traces [cycles]` task rebuilds the Rust, OCaml, Hardcaml and SystemC models and checks
//! that the other three agree with the Rust model on every example without LD or ST. Its logic is
//! in `diff_traces.rs`.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::Context;
pub use backtrace_archive::BuildError as BacktraceError;
pub use error::{Error, Result};
pub use lint_stubs::GenerateError as LintStubError;
use protocol_emulator::asm::{Assembled, assemble};
use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};
use syn::visit::{self, Visit};
pub use usb_fs::UsbFsDataError;

mod backtrace_archive;
mod benchmark;
mod compiler_matrix;
pub mod diff_traces;
mod error;
mod fpga;
mod hdl_check;
mod hdl_tests;
mod lint_stubs;
mod ocaml_coverage;
mod sv_check;
mod systemc;
mod tools;
pub mod tt_precheck;
mod usb_fs;

/// Lists every task on its own line, so a mistyped command shows what can be run.
pub const USAGE: &str = "usage: cargo xtask <command>
  coverage             100% line, region and function coverage of the Rust crate
  examples [name...]   assemble examples/<name>.asm into examples/<name>.hex
  usb-fs-data <data0|data1> [hex-byte...] compile a Full-Speed DATA packet to a 64-word CPU image
  fpga                 assemble examples/spi_master.asm into target/fpga/spi_master_rom.sv
  cleanup              delete the bisect*.coverage files left by OCaml runs
  diff-traces [cycles] compare the four models on examples/*.hex (default 200 cycles)
  coverage-ocaml       gate OCaml and Hardcaml on 100% coverage
  fpga-test            run Arty A7 host and RTL tests
  fpga-synth           lint and synthesize the Arty A7 top with Yosys
  fpga-vivado          build the Arty A7 bitstream with Vivado
  fpga-program         program the Arty A7 with Vivado
  fpga-load [options] <program> load an IMEM image over the Arty USB-UART
  benchmark [cycles]   benchmark the Rust and OCaml models (default 5000000 cycles)
  librelane [--dry-run] <config-name> <run-tag> [LibreLane options...]
  lint-stubs           generate lint-only PDK stubs under target/lint_stubs
  hdl-check            compile and warning-fatal lint the Veryl and Spade designs
  test-spade-alu       regenerate and simulate the Spade ALU
  test-spade-memory    regenerate and co-simulate the Spade leaf memories
  test-veryl-brick [--keep] compare four-state Veryl and RTL brick traces
  test-veryl-checks    verify parameter diagnostics and mutation sensitivity
  compiler-matrix [row...] qualify SystemC compiler-version gates in containers
  systemc [action]       build, test, format or lint the SystemC model
  tt-precheck [pdk|build|precheck] harden the Tiny Tapeout project and run its precheck
  sv-check [cycles]      lint, synthesize and simulate RTL against the Rust model
  build-libstdcxx-backtrace <gcc-source-root> <output-dir> build stacktrace support
  compiler-matrix-row <row> <cxx> <package> internal container row runner";
/// Names the crate whose coverage is measured. xtask is tooling, so it is left out.
const COVERED_PACKAGE: &str = "protocol_emulator";
/// Holds the sources of the measured crate, relative to the repository root. The coverage gate
/// measures these files and no others, and its report may not name a file outside them.
const COVERED_SOURCES: &str = "crates/protocol_emulator/src";
/// Holds the coverage report under `target/`, so `cargo clean` removes it.
const REPORT_DIR: &str = "target/coverage";
/// Holds the assembly sources and the listings that the examples task writes next to them.
const EXAMPLES_DIR: &str = "examples";
/// Holds the example that the FPGA task assembles, by its name under `examples/`.
const FPGA_PROGRAM: &str = "spi_master";
/// Holds the generated FPGA files under `target/`, so `cargo clean` removes them.
const FPGA_OUT_DIR: &str = "target/fpga";

/// Names one task of the command line.
#[derive(Debug, PartialEq, Eq)]
pub enum Task {
    /// Measures the coverage of the covered crate and writes the HTML report.
    Coverage,
    /// Assembles the named examples, or every example when the list is empty.
    Examples(Vec<String>),
    /// Compiles a Full-Speed DATA packet into a NOP-padded 64-word CPU image.
    UsbFsData(Vec<String>),
    /// Writes the FPGA ROM module for the example that the FPGA top loads.
    Fpga,
    /// Deletes the bisect coverage files that instrumented OCaml runs leave behind.
    Cleanup,
    /// Compares the software models on every example program for the given cycle count.
    DiffTraces(String),
    CoverageOcaml,
    FpgaTest,
    FpgaSynth,
    FpgaVivado,
    FpgaProgram,
    /// Sends an IMEM image and optional eFPGA configurations to the Arty over USB-UART.
    FpgaLoad(Vec<String>),
    /// Benchmarks the Rust and OCaml software models and writes the markdown report.
    Benchmark(String),
    /// Launches or previews a containerized LibreLane run.
    LibreLane(Vec<String>),
    /// Generates the tracked lint-only macro stubs under target/.
    LintStubs,
    /// Compiles and warning-fatal lints the Veryl and Spade designs.
    HdlCheck,
    TestSpadeAlu,
    TestSpadeMemory,
    TestVerylBrick {
        keep: bool,
    },
    TestVerylChecks,
    CompilerMatrix(Vec<String>),
    /// Builds, tests, formats or lints the SystemC model.
    Systemc(String),
    /// Hardens the Tiny Tapeout project, runs its precheck, or runs both.
    TtPrecheck(tt_precheck::Stage),
    SvCheck(String),
    CompilerMatrixRow {
        name: String,
        cxx: String,
        prep: String,
    },
    BuildLibstdcxxBacktrace {
        source: PathBuf,
        output: PathBuf,
    },
}

impl Task {
    /// Reads the task from the arguments after the program name. Returns `None` when the arguments
    /// name no task, so the caller prints the usage. `examples` takes any number of names, and
    /// `diff-traces` takes one optional cycle count.
    pub fn parse(args: &[String]) -> Option<Self> {
        match args.split_first() {
            Some((task, [])) if task == "coverage" => Some(Self::Coverage),
            Some((task, names)) if task == "examples" => Some(Self::Examples(names.to_vec())),
            Some((task, arguments)) if task == "usb-fs-data" && !arguments.is_empty() => {
                Some(Self::UsbFsData(arguments.to_vec()))
            }
            Some((task, [])) if task == "fpga" => Some(Self::Fpga),
            Some((task, [])) if task == "cleanup" => Some(Self::Cleanup),
            Some((task, [])) if task == "coverage-ocaml" => Some(Self::CoverageOcaml),
            Some((task, [])) if task == "fpga-test" => Some(Self::FpgaTest),
            Some((task, [])) if task == "fpga-synth" => Some(Self::FpgaSynth),
            Some((task, [])) if task == "fpga-vivado" => Some(Self::FpgaVivado),
            Some((task, [])) if task == "fpga-program" => Some(Self::FpgaProgram),
            Some((task, arguments)) if task == "fpga-load" => {
                Some(Self::FpgaLoad(arguments.to_vec()))
            }
            Some((task, [])) if task == "benchmark" => {
                Some(Self::Benchmark(benchmark::default_cycles().to_owned()))
            }
            Some((task, options)) if task == "librelane" => Some(Self::LibreLane(options.to_vec())),
            Some((task, [])) if task == "lint-stubs" => Some(Self::LintStubs),
            Some((task, [])) if task == "hdl-check" => Some(Self::HdlCheck),
            Some((task, [])) if task == "test-spade-alu" => Some(Self::TestSpadeAlu),
            Some((task, [])) if task == "test-spade-memory" => Some(Self::TestSpadeMemory),
            Some((task, [])) if task == "test-veryl-brick" => {
                Some(Self::TestVerylBrick { keep: false })
            }
            Some((task, [flag])) if task == "test-veryl-brick" && flag == "--keep" => {
                Some(Self::TestVerylBrick { keep: true })
            }
            Some((task, [])) if task == "test-veryl-checks" => Some(Self::TestVerylChecks),
            Some((task, rows)) if task == "compiler-matrix" => {
                Some(Self::CompilerMatrix(rows.to_vec()))
            }
            Some((task, [])) if task == "systemc" => Some(Self::Systemc("all".to_owned())),
            Some((task, [action]))
                if task == "systemc" && systemc::parse_action(action).is_some() =>
            {
                Some(Self::Systemc(action.clone()))
            }
            Some((task, args)) if task == "tt-precheck" => {
                tt_precheck::Stage::from_args(args).map(Self::TtPrecheck)
            }
            Some((task, [])) if task == "sv-check" => Some(Self::SvCheck("200".to_owned())),
            Some((task, [cycles])) if task == "sv-check" => Some(Self::SvCheck(cycles.clone())),
            Some((task, [name, cxx, prep])) if task == "compiler-matrix-row" => {
                Some(Self::CompilerMatrixRow {
                    name: name.clone(),
                    cxx: cxx.clone(),
                    prep: prep.clone(),
                })
            }
            Some((task, [source, output])) if task == "build-libstdcxx-backtrace" => {
                Some(Self::BuildLibstdcxxBacktrace {
                    source: PathBuf::from(source),
                    output: PathBuf::from(output),
                })
            }
            Some((task, [cycles])) if task == "benchmark" => Some(Self::Benchmark(cycles.clone())),
            Some((task, [])) if task == "diff-traces" => {
                Some(Self::DiffTraces(diff_traces::DEFAULT_CYCLES.to_owned()))
            }
            Some((task, [cycles])) if task == "diff-traces" => {
                Some(Self::DiffTraces(cycles.clone()))
            }
            _ => None,
        }
    }

    /// Runs the task on the repository at `root`.
    ///
    /// # Errors
    /// Returns a typed validation, filesystem, compiler, or command failure for the selected task.
    pub fn run(&self, root: &Path) -> Result<()> {
        match self {
            Self::Coverage => coverage(root),
            Self::Examples(names) => examples(root, names),
            Self::UsbFsData(arguments) => usb_fs::run(arguments).map_err(Error::UsbFs),
            Self::Fpga => fpga(root),
            Self::Cleanup => cleanup(root),
            Self::DiffTraces(cycles) => diff_traces::run(root, cycles),
            Self::CoverageOcaml => ocaml_coverage::check(root),
            Self::FpgaTest => fpga::test(root),
            Self::FpgaSynth => fpga::synth(root),
            Self::FpgaVivado => fpga::vivado(root, false),
            Self::FpgaProgram => fpga::vivado(root, true),
            Self::FpgaLoad(arguments) => fpga::load_program::run(arguments),
            Self::Benchmark(cycles) => benchmark::run_benchmark(root, cycles),
            Self::LibreLane(options) => librelane_bot::Request::parse(options)
                .map_err(Error::LibreLaneRequest)?
                .run(root)
                .map_err(Error::LibreLaneRun),
            Self::LintStubs => lint_stubs::generate(root).map_err(Error::LintStubs),
            Self::HdlCheck => hdl_check::run(root),
            Self::TestSpadeAlu => hdl_tests::spade_alu(root),
            Self::TestSpadeMemory => hdl_tests::spade_memory(root),
            Self::TestVerylBrick { keep } => hdl_tests::veryl_brick(root, *keep),
            Self::TestVerylChecks => hdl_tests::veryl_checks(root),
            Self::CompilerMatrix(rows) => compiler_matrix::matrix(root, rows),
            Self::Systemc(action) => {
                let selected =
                    systemc::parse_action(action).ok_or_else(|| Error::SystemcAction {
                        action: action.clone(),
                    })?;
                systemc::run(root, selected)
            }
            Self::TtPrecheck(stage) => tt_precheck::run(root, *stage),
            Self::SvCheck(cycles) => sv_check::run(root, cycles),
            Self::CompilerMatrixRow { name, cxx, prep } => compiler_matrix::row(name, cxx, prep),
            Self::BuildLibstdcxxBacktrace { source, output } => {
                Ok(backtrace_archive::build(source, output)?)
            }
        }
    }
}

/// Returns the repository root. xtask sits two directories below it, in `crates/`, so the root
/// comes from the manifest and not from the working directory.
///
/// # Errors
/// Returns [`Error::WorkspaceLayout`] if the manifest does not have the expected parents.
pub fn workspace_root() -> Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or(Error::WorkspaceLayout)
}

/// Plans the two cargo-llvm-cov runs of the coverage task, in order: the measured run, which
/// writes the lcov report and fails below 100%, and the HTML report. Both name only the covered
/// package. The measured run leaves the other workspace packages out of the report with
/// `--exclude-from-report`, because the covered crate depends on some of them. The plan is computed
/// without running cargo, so a test can check it.
///
/// # Errors
/// Returns a typed error for an unreadable or invalid package manifest or a non-UTF-8 report path.
pub fn coverage_plan(root: &Path) -> Result<[Vec<String>; 2]> {
    let lcov = lcov_path(root);
    let lcov = lcov
        .to_str()
        .ok_or_else(|| Error::ReportPathEncoding { path: lcov.clone() })?;
    let mut measure = owned(&["llvm-cov", "--package", COVERED_PACKAGE, "--all-targets"]);
    for other in other_packages(root)? {
        measure.push("--exclude-from-report".to_owned());
        measure.push(other);
    }
    measure.extend(owned(&[
        "--fail-uncovered-lines",
        "0",
        "--fail-uncovered-regions",
        "0",
        "--fail-uncovered-functions",
        "0",
        "--lcov",
        "--output-path",
        lcov,
    ]));
    let report = owned(&[
        "llvm-cov",
        "report",
        "--package",
        COVERED_PACKAGE,
        "--html",
        "--output-dir",
        REPORT_DIR,
    ]);
    Ok([measure, report])
}

/// Checks the lcov report of the covered crate and returns the number of its source files. Every
/// record must lie under the covered sources. A source may lack a record only when its syntax
/// proves it contains no runtime code, such as module declarations, re-exports or constant data.
/// Functions and closures always require records, even inside compile-time expressions. Macros
/// and unknown attributes require records because their expansion may introduce runtime code.
///
/// # Errors
/// Returns [`Error::CoverageOutside`] or [`Error::CoverageMissing`] for invalid coverage scope,
/// or a contextual error when an absent source cannot be read or parsed.
pub fn check_coverage_report(root: &Path, report: &str) -> Result<usize> {
    let scope = root.join(COVERED_SOURCES);
    let outside: Vec<&str> = report
        .lines()
        .filter_map(|line| line.strip_prefix("SF:"))
        .filter(|record| !Path::new(record).starts_with(&scope))
        .collect();
    if !outside.is_empty() {
        return Err(Error::CoverageOutside {
            paths: outside.iter().map(|path| (*path).to_owned()).collect(),
        });
    }
    let sources = source_files(&scope)
        .with_context(|| format!("cannot list {}", scope.display()))?
        .into_iter()
        .map(|path| -> Result<PathBuf> { Ok(path.strip_prefix(root)?.to_path_buf()) })
        .collect::<Result<Vec<PathBuf>>>()?;
    let mut missing = Vec::new();
    for path in files_missing_from(report, &sources) {
        let text = fs::read_to_string(root.join(&path))
            .with_context(|| format!("cannot read {}", path.display()))?;
        let syntax = syn::parse_file(&text)
            .map_err(|source| io::Error::new(io::ErrorKind::InvalidData, source))
            .with_context(|| format!("cannot parse {}", path.display()))?;
        let mut classifier = CoverageSource {
            needs_record: false,
        };
        classifier.visit_file(&syntax);
        if classifier.needs_record {
            missing.push(path.display().to_string());
        }
    }
    if !missing.is_empty() {
        return Err(Error::CoverageMissing { paths: missing });
    }
    Ok(sources.len())
}

/// Runs the coverage plan: the measured run, the lcov check, then the HTML report.
fn coverage(root: &Path) -> Result<()> {
    let report_dir = root.join(REPORT_DIR);
    fs::create_dir_all(&report_dir)
        .with_context(|| format!("cannot create {}", report_dir.display()))?;
    let [measure, report] = coverage_plan(root)?;
    cargo(root, &measure)?;
    let lcov = lcov_path(root);
    let text =
        fs::read_to_string(&lcov).with_context(|| format!("cannot read {}", lcov.display()))?;
    let sources = check_coverage_report(root, &text)?;
    cargo(root, &report)?;
    println!("coverage: 100% lines, regions and functions in {sources} source files");
    println!(
        "html report: {}",
        report_dir.join("html/index.html").display()
    );
    Ok(())
}

/// Returns the path of the lcov report that the measured run writes.
fn lcov_path(root: &Path) -> PathBuf {
    root.join(REPORT_DIR).join("lcov.info")
}

/// Returns the names of the workspace packages other than the covered one, sorted. A package is a
/// directory under `crates/` with a `Cargo.toml`, and its name is the one that manifest gives,
/// which cargo-llvm-cov matches, not the directory name. Entries without a manifest are not
/// packages and are skipped.
fn other_packages(root: &Path) -> Result<Vec<String>> {
    let dir = root.join("crates");
    let mut names = Vec::new();
    for entry in fs::read_dir(&dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let entry = entry.with_context(|| format!("cannot read {}", dir.display()))?;
        let file_type = entry
            .file_type()
            .with_context(|| format!("cannot stat {}", entry.path().display()))?;
        if !file_type.is_dir() {
            continue;
        }
        let manifest = entry.path().join("Cargo.toml");
        let text = match fs::read_to_string(&manifest) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", manifest.display()));
            }
        };
        let name = package_name(&text)
            .with_context(|| format!("cannot read the package name in {}", manifest.display()))?;
        if name != COVERED_PACKAGE {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Returns the `package.name` of a manifest. Fails when the manifest is not valid TOML or has no
/// package name, as a virtual workspace manifest does.
fn package_name(manifest: &str) -> Result<String> {
    let table: toml::Table = manifest.parse()?;
    let name = table
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str)
        .ok_or(Error::MissingPackageName)?;
    Ok(name.to_owned())
}

/// Assembles the named examples, or every example when none is named, and writes each listing
/// beside its source. The listings are generated, so the `.asm` file is the one to edit.
fn examples(root: &Path, names: &[String]) -> Result<()> {
    let dir = root.join(EXAMPLES_DIR);
    let names = if names.is_empty() {
        asm_names(&dir)?
    } else {
        names.to_vec()
    };
    for name in names {
        let source_path = dir.join(format!("{name}.asm"));
        let source = fs::read_to_string(&source_path)
            .with_context(|| format!("cannot read {}", source_path.display()))?;
        let program = assemble(&source).with_context(|| source_path.display().to_string())?;
        let hex_path = dir.join(format!("{name}.hex"));
        fs::write(&hex_path, hex_listing(&name, &program)?)
            .with_context(|| format!("cannot write {}", hex_path.display()))?;
        println!("wrote {} ({} words)", hex_path.display(), program.len());
    }
    Ok(())
}

/// Assembles `examples/<program>.asm` into a ROM module under `target/fpga/`. The module is
/// generated and never committed, so the source is the only file to edit.
fn fpga(root: &Path) -> Result<()> {
    let source_path = root.join(EXAMPLES_DIR).join(format!("{FPGA_PROGRAM}.asm"));
    let source = fs::read_to_string(&source_path)
        .with_context(|| format!("cannot read {}", source_path.display()))?;
    let program = assemble(&source).with_context(|| source_path.display().to_string())?;
    let out_dir = root.join(FPGA_OUT_DIR);
    fs::create_dir_all(&out_dir).with_context(|| format!("cannot create {}", out_dir.display()))?;
    let rom_path = out_dir.join(format!("{FPGA_PROGRAM}_rom.sv"));
    fs::write(&rom_path, rom_module(FPGA_PROGRAM, &program)?)
        .with_context(|| format!("cannot write {}", rom_path.display()))?;
    println!("wrote {} ({} words)", rom_path.display(), program.len());
    Ok(())
}

/// Builds a SystemVerilog module with one case for each instruction-memory word. The FPGA top
/// writes every address, so the words past the end of the program are NOPs, as `Cpu::load` makes
/// them.
fn rom_module(name: &str, program: &[Assembled]) -> Result<String> {
    let mut text =
        format!("// Generated by `cargo xtask fpga` from examples/{name}.asm. Do not edit.\n");
    writeln!(text, "module {name}_rom (")?;
    writeln!(text, "    input  logic [5:0]  addr,")?;
    writeln!(text, "    output logic [15:0] word")?;
    writeln!(text, ");")?;
    writeln!(text, "  always_comb begin")?;
    writeln!(text, "    case (addr)")?;
    for address in 0..IMEM_WORDS {
        let word = program.get(address).map_or(NOP_WORD, |item| item.word);
        writeln!(text, "      6'd{address}: word = 16'h{word:04X};")?;
    }
    writeln!(text, "      default: word = 16'h{NOP_WORD:04X};")?;
    writeln!(text, "    endcase")?;
    writeln!(text, "  end")?;
    writeln!(text, "endmodule")?;
    Ok(text)
}

/// Deletes the bisect coverage files that instrumented OCaml runs leave behind. They are
/// git-ignored, but they pile up with every run and the report does not need them once written.
fn cleanup(root: &Path) -> Result<()> {
    let files = bisect_files(root).with_context(|| format!("cannot list {}", root.display()))?;
    for path in &files {
        fs::remove_file(path).with_context(|| format!("cannot remove {}", path.display()))?;
    }
    println!("removed {} bisect coverage files", files.len());
    Ok(())
}

/// Lists the bisect coverage files under `dir` at any depth, skipping only `.git`. The files live
/// under `target/`, so `target` is searched too.
fn bisect_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if name != ".git" {
                files.extend(bisect_files(&path)?);
            }
        } else if file_type.is_file() && is_bisect_coverage(&name) {
            files.push(path);
        }
    }
    Ok(files)
}

/// Says whether `name` is a bisect coverage file. Matching both ends keeps a file such as
/// `bisect.ml` from being deleted.
fn is_bisect_coverage(name: &str) -> bool {
    name.starts_with("bisect") && name.ends_with(".coverage")
}

/// Returns the names of the `.asm` files in `dir`, sorted, so the listings build in a fixed order.
fn asm_names(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry
            .with_context(|| format!("cannot read {}", dir.display()))?
            .path();
        if path.extension().is_some_and(|ext| ext == "asm") {
            names.push(
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    names.sort();
    Ok(names)
}

/// Builds the `.hex` listing of an example, with each word beside its source statement, so a
/// reader can check the encoding by eye.
fn hex_listing(name: &str, program: &[Assembled]) -> Result<String> {
    let mut text =
        format!("# Assembled from examples/{name}.asm by `cargo xtask examples`. Do not edit.\n");
    for item in program {
        writeln!(text, "{:04X}  # {}", item.word, item.text)?;
    }
    Ok(text)
}

/// Runs `cargo` with `args` in the workspace root. The `CARGO` variable names the cargo that
/// started xtask, and plain `cargo` is used only when cargo did not set it.
fn cargo(root: &Path, args: &[String]) -> Result<()> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(&cargo)
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|source| Error::CommandSpawn {
            command: cargo.to_string_lossy().into_owned(),
            source,
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::CommandFailed {
            command: format!("`cargo {}`", args.join(" ")),
            status,
        })
    }
}

/// Copies a list of string slices into owned strings, so a plan can hold arguments built at run
/// time next to literal ones.
fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// Lists every `.rs` file under `dir` at any depth, so coverage can check that each is reported.
fn source_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(source_files(&path)?);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    Ok(files)
}

/// Returns the sources that no `SF:` record of the lcov report names. Records hold absolute
/// paths, so a source matches a record when its workspace-relative path is a suffix of it.
fn files_missing_from(report: &str, sources: &[PathBuf]) -> Vec<PathBuf> {
    let recorded: Vec<&Path> = report
        .lines()
        .filter_map(|line| line.strip_prefix("SF:"))
        .map(Path::new)
        .collect();
    sources
        .iter()
        .filter(|source| !recorded.iter().any(|record| record.ends_with(source)))
        .cloned()
        .collect()
}

/// LLVM omits declaration-only files. Visit their complete syntax, including constant expressions
/// in types and nested items, so a runtime body cannot hide inside an otherwise inert declaration.
/// Allowlists deliberately fail closed on opaque syntax and future parser variants.
struct CoverageSource {
    needs_record: bool,
}

impl<'ast> Visit<'ast> for CoverageSource {
    fn visit_item(&mut self, node: &'ast syn::Item) {
        match node {
            syn::Item::Const(_)
            | syn::Item::Enum(_)
            | syn::Item::ExternCrate(_)
            | syn::Item::Mod(_)
            | syn::Item::Static(_)
            | syn::Item::Struct(_)
            | syn::Item::Type(_)
            | syn::Item::Union(_)
            | syn::Item::Use(_) => visit::visit_item(self, node),
            _ => self.needs_record = true,
        }
    }

    fn visit_expr(&mut self, node: &'ast syn::Expr) {
        match node {
            syn::Expr::Array(_)
            | syn::Expr::Assign(_)
            | syn::Expr::Await(_)
            | syn::Expr::Binary(_)
            | syn::Expr::Block(_)
            | syn::Expr::Break(_)
            | syn::Expr::Call(_)
            | syn::Expr::Cast(_)
            | syn::Expr::Const(_)
            | syn::Expr::Continue(_)
            | syn::Expr::Field(_)
            | syn::Expr::ForLoop(_)
            | syn::Expr::Group(_)
            | syn::Expr::If(_)
            | syn::Expr::Index(_)
            | syn::Expr::Infer(_)
            | syn::Expr::Let(_)
            | syn::Expr::Lit(_)
            | syn::Expr::Loop(_)
            | syn::Expr::Match(_)
            | syn::Expr::MethodCall(_)
            | syn::Expr::Paren(_)
            | syn::Expr::Path(_)
            | syn::Expr::Range(_)
            | syn::Expr::RawAddr(_)
            | syn::Expr::Reference(_)
            | syn::Expr::Repeat(_)
            | syn::Expr::Return(_)
            | syn::Expr::Struct(_)
            | syn::Expr::Try(_)
            | syn::Expr::TryBlock(_)
            | syn::Expr::Tuple(_)
            | syn::Expr::Unary(_)
            | syn::Expr::Unsafe(_)
            | syn::Expr::While(_)
            | syn::Expr::Yield(_) => visit::visit_expr(self, node),
            _ => self.needs_record = true,
        }
    }

    fn visit_type(&mut self, node: &'ast syn::Type) {
        match node {
            syn::Type::Array(_)
            | syn::Type::BareFn(_)
            | syn::Type::Group(_)
            | syn::Type::ImplTrait(_)
            | syn::Type::Infer(_)
            | syn::Type::Never(_)
            | syn::Type::Paren(_)
            | syn::Type::Path(_)
            | syn::Type::Ptr(_)
            | syn::Type::Reference(_)
            | syn::Type::Slice(_)
            | syn::Type::TraitObject(_)
            | syn::Type::Tuple(_) => visit::visit_type(self, node),
            _ => self.needs_record = true,
        }
    }

    fn visit_pat(&mut self, node: &'ast syn::Pat) {
        match node {
            syn::Pat::Const(_)
            | syn::Pat::Ident(_)
            | syn::Pat::Lit(_)
            | syn::Pat::Or(_)
            | syn::Pat::Paren(_)
            | syn::Pat::Path(_)
            | syn::Pat::Range(_)
            | syn::Pat::Reference(_)
            | syn::Pat::Rest(_)
            | syn::Pat::Slice(_)
            | syn::Pat::Struct(_)
            | syn::Pat::Tuple(_)
            | syn::Pat::TupleStruct(_)
            | syn::Pat::Type(_)
            | syn::Pat::Wild(_) => visit::visit_pat(self, node),
            _ => self.needs_record = true,
        }
    }

    fn visit_type_param_bound(&mut self, node: &'ast syn::TypeParamBound) {
        match node {
            syn::TypeParamBound::Trait(_)
            | syn::TypeParamBound::Lifetime(_)
            | syn::TypeParamBound::PreciseCapture(_) => visit::visit_type_param_bound(self, node),
            _ => self.needs_record = true,
        }
    }

    fn visit_macro(&mut self, _node: &'ast syn::Macro) {
        self.needs_record = true;
    }

    fn visit_attribute(&mut self, node: &'ast syn::Attribute) {
        // Neither builtin can generate bodies. Do not evaluate cfg: disabled runtime code must
        // still need a record. Other attributes, including derives and cfg_attr, are opaque.
        let inert = match &node.meta {
            syn::Meta::List(meta) => meta.path.is_ident("cfg"),
            syn::Meta::NameValue(meta) if meta.path.is_ident("doc") => {
                matches!(&meta.value, syn::Expr::Lit(expr)
                                    if expr.attrs.is_empty() && matches!(expr.lit, syn::Lit::Str(_)))
            }
            _ => false,
        };
        if !inert {
            self.needs_record = true;
        }
    }
}

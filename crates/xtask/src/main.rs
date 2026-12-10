// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Implements the repository tasks, which run as `cargo xtask <task>` through the alias in
//! `.cargo/config.toml`.
//!
//! The `coverage` task measures line, region and function coverage of the `protocol_emulator`
//! crate with cargo-llvm-cov. It fails unless all three are 100% and every source file
//! appears in the report. xtask itself is tooling and is not measured.
//!
//! The `examples [name...]` task assembles `examples/<name>.asm` into `examples/<name>.hex`.
//! Without names, every `.asm` file in `examples/` is assembled.
//!
//! The `fpga` task assembles `examples/spi_master.asm` into `target/fpga/spi_master_rom.sv`, a ROM
//! module that the FPGA top loads into instruction memory.
//!
//! The `cleanup` task deletes the `bisect*.coverage` files that bisect_ppx leaves behind when
//! an instrumented OCaml binary runs. It searches the whole repository except `.git`, because
//! `scripts/coverage_ocaml.sh` writes those files under `target/`.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};
use protocol_emulator::asm::{Assembled, assemble};
use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};

/// Lists every task on its own line, so a mistyped command shows what can be run.
const USAGE: &str = "usage: cargo xtask <command>
  coverage             100% line, region and function coverage of the Rust crate
  examples [name...]   assemble examples/<name>.asm into examples/<name>.hex
  fpga                 assemble examples/spi_master.asm into target/fpga/spi_master_rom.sv
  cleanup              delete the bisect*.coverage files left by OCaml runs";
/// Names the crate whose coverage is measured. xtask is tooling, so it is left out.
const COVERED_PACKAGE: &str = "protocol_emulator";
/// Holds the coverage report under `target/`, so `cargo clean` removes it.
const REPORT_DIR: &str = "target/coverage";
/// Filters the other workspace crates out of the report. They are instrumented because the covered
/// crate depends on them, but the 100% gate covers only `COVERED_PACKAGE`.
const UNCOVERED_CRATES_REGEX: &str = "crates/(etpu|hw_marlin|partitioner|xtask)/";
/// Holds the assembly sources and the listings that the examples task writes next to them.
const EXAMPLES_DIR: &str = "examples";
/// Holds the example that the FPGA task assembles, by its name under `examples/`.
const FPGA_PROGRAM: &str = "spi_master";

/// Holds the generated FPGA files under `target/`, so `cargo clean` removes them.
const FPGA_OUT_DIR: &str = "target/fpga";

/// Runs the task that the arguments name. An unknown task prints the usage and fails, and an
/// error prints its full context chain, so the outermost message and the cause both reach the user.
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.split_first() {
        Some((task, [])) if task == "coverage" => coverage(),
        Some((task, names)) if task == "examples" => examples(names),
        Some((task, [])) if task == "fpga" => fpga(),
        Some((task, [])) if task == "cleanup" => cleanup(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Returns the repository root. xtask sits two directories below it, in `crates/`, so the root
/// comes from the manifest and not from the working directory.
fn workspace_root() -> Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .context("xtask is a workspace member under crates/, so its manifest has two parents")
}

/// Measures 100% line, region and function coverage and checks that every source file is in the
/// report. A source file that no `mod` declaration reaches is never compiled, so llvm-cov does not
/// list it and the percentages would not show it.
fn coverage() -> Result<()> {
    let root = workspace_root()?;
    let report_dir = root.join(REPORT_DIR);
    fs::create_dir_all(&report_dir)
        .with_context(|| format!("cannot create {}", report_dir.display()))?;
    let lcov = report_dir.join("lcov.info");
    let lcov_arg = lcov.to_str().context("report path is not valid UTF-8")?;

    cargo(
        root,
        &[
            "llvm-cov",
            "--package",
            COVERED_PACKAGE,
            "--all-targets",
            "--ignore-filename-regex",
            UNCOVERED_CRATES_REGEX,
            "--fail-uncovered-lines",
            "0",
            "--fail-uncovered-regions",
            "0",
            "--fail-uncovered-functions",
            "0",
            "--lcov",
            "--output-path",
            lcov_arg,
        ],
    )?;

    let report =
        fs::read_to_string(&lcov).with_context(|| format!("cannot read {}", lcov.display()))?;
    let sources = source_files(&root.join("crates/protocol_emulator/src"))
        .context("cannot list sources")?
        .into_iter()
        .map(|path| -> Result<PathBuf> { Ok(path.strip_prefix(root)?.to_path_buf()) })
        .collect::<Result<Vec<PathBuf>>>()?;
    let missing: Vec<PathBuf> = files_missing_from(&report, &sources)
        .into_iter()
        .filter(|path| {
            let text = fs::read_to_string(root.join(path)).unwrap_or_default();
            !declares_modules_only(&text)
        })
        .collect();
    if !missing.is_empty() {
        let names: Vec<String> = missing.iter().map(|p| p.display().to_string()).collect();
        bail!("not in the coverage report: {}", names.join(", "));
    }

    cargo(
        root,
        &[
            "llvm-cov",
            "report",
            "--ignore-filename-regex",
            UNCOVERED_CRATES_REGEX,
            "--html",
            "--output-dir",
            REPORT_DIR,
        ],
    )?;
    println!(
        "coverage: 100% lines, regions and functions in {} source files",
        sources.len()
    );
    println!(
        "html report: {}",
        report_dir.join("html/index.html").display()
    );
    Ok(())
}

/// Assembles the named examples, or every example when none is named, and writes each listing
/// beside its source. The listings are generated, so the `.asm` file is the one to edit.
fn examples(names: &[String]) -> Result<()> {
    let dir = workspace_root()?.join(EXAMPLES_DIR);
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

/// Assembles `fpga/<program>.asm` into a ROM module under `target/fpga/`. The module is generated
/// and never committed, so the source is the only file to edit.
fn fpga() -> Result<()> {
    let root = workspace_root()?;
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
fn cleanup() -> Result<()> {
    let root = workspace_root()?;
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
fn cargo(root: &Path, args: &[&str]) -> Result<()> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(&cargo)
        .args(args)
        .current_dir(root)
        .status()
        .with_context(|| format!("cannot run {}", cargo.to_string_lossy()))?;
    if status.success() {
        Ok(())
    } else {
        bail!("`cargo {}` failed with {status}", args.join(" "))
    }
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

/// Says whether `source` holds only `mod` declarations. llvm-cov writes no record for such a
/// file, so the presence check must not report it as missing.
fn declares_modules_only(source: &str) -> bool {
    let mut declared = false;
    for line in source.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if !(line.starts_with("pub mod ") || line.starts_with("mod ")) {
            return false;
        }
        declared = true;
    }
    declared
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_only_file_is_exempt() {
        let lib = "//! Docs.\n\npub mod cpu;\nmod helper;\n";
        assert!(declares_modules_only(lib));
    }

    #[test]
    fn file_with_code_or_nothing_is_not_exempt() {
        assert!(!declares_modules_only("pub mod cpu;\nfn main() {}\n"));
        assert!(!declares_modules_only("// only a comment\n"));
    }

    #[test]
    fn only_bisect_coverage_files_are_cleaned() {
        assert!(is_bisect_coverage("bisect104204574.coverage"));
        assert!(!is_bisect_coverage("bisect.ml"));
        assert!(!is_bisect_coverage("mybisect.coverage"));
        assert!(!is_bisect_coverage("bisect1.coverage.bak"));
    }

    #[test]
    fn hex_listing_pairs_each_word_with_its_statement() {
        let program = assemble("start: ldi r1, 1 ; load\njmp start").expect("assembles");
        assert_eq!(
            hex_listing("demo", &program).expect("listing"),
            "# Assembled from examples/demo.asm by `cargo xtask examples`. Do not edit.\n\
             C201  # ldi r1, 1\n8000  # jmp start\n"
        );
    }

    #[test]
    fn rom_module_pads_the_program_with_nops() {
        let program = assemble("ldi r1, 1\njmp 0").expect("assembles");
        let text = rom_module("demo", &program).expect("module");
        assert!(!text.contains("`timescale"));
        assert!(text.contains("6'd0: word = 16'hC201;"));
        assert!(text.contains("6'd1: word = 16'h8000;"));
        assert!(text.contains("6'd2: word = 16'hE000;"));
        assert_eq!(text.matches("6'd").count(), IMEM_WORDS);
    }

    #[test]
    fn sources_without_a_record_are_listed() {
        let report = "TN:\nSF:/home/dev/project/src/cpu.rs\nDA:1,1\nend_of_record\n";
        let sources = [PathBuf::from("src/cpu.rs"), PathBuf::from("src/isa.rs")];
        assert_eq!(
            files_missing_from(report, &sources),
            [PathBuf::from("src/isa.rs")]
        );
    }

    #[test]
    fn every_source_recorded_means_nothing_missing() {
        let report = "SF:/w/src/cpu.rs\nSF:/w/src/isa.rs\n";
        let sources = [PathBuf::from("src/cpu.rs"), PathBuf::from("src/isa.rs")];
        assert!(files_missing_from(report, &sources).is_empty());
    }
}

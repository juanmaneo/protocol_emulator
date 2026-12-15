// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::error::Context;
use crate::{Error, Result};

use crate::tools::{Scratch, run};

const CHECKER: &str = "ocaml/transpiler/test/check_error_checks.py";
const ERROR_TB: &str = "ocaml/transpiler/test/error_checks_tb.sv";
const STUB: &str = "target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv";
const HIERARCHY_CLAUSE: &str = " && (L2_LINES < L3_LINES)";

fn tool(variable: &str, default: &str) -> Result<OsString> {
    let Some(value) = env::var_os(variable).filter(|v| !v.is_empty()) else {
        return Ok(default.into());
    };
    let path = Path::new(&value);
    if path.is_relative() && value.to_string_lossy().contains('/') {
        return Ok(env::current_dir()?.join(path).into_os_string());
    }
    Ok(value)
}

fn dune(root: &Path, build: &Path, action: &str) -> Command {
    let mut command = Command::new("dune");
    command.current_dir(root.join("ocaml")).arg(action);
    if action == "runtest" {
        command.arg("--force");
    }
    command.args(["--build-dir"]).arg(build).arg("./transpiler");
    command
}

fn transpiler(build: &Path) -> PathBuf {
    build.join("default/transpiler/bin/main.exe")
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn replace_once(text: &str, from: &str, to: &str) -> Result<String> {
    if text.matches(from).count() != 1 {
        return Err(Error::ReplacementCount {
            fragment: from.to_owned(),
            count: text.matches(from).count(),
        });
    }
    Ok(text.replacen(from, to, 1))
}

fn compile(root: &Path, top: &str, output: &Path) -> Command {
    let mut command = Command::new("iverilog");
    command
        .current_dir(root)
        .args([
            "-g2012",
            "-Wall",
            "-c",
            "systemverilog/tools/timescale.f",
            "-s",
            top,
            "-o",
        ])
        .arg(output);
    command
}

pub(crate) fn spade_alu(root: &Path) -> Result<()> {
    let spade = tool("SPADE", "spade")?;
    let scratch = Scratch::new(root, "spade-alu")?;
    let work = scratch.path();
    let build = work.join("dune");
    run(&mut dune(root, &build, "build"))?;
    run(&mut dune(root, &build, "runtest"))?;
    run(Command::new(transpiler(&build)).current_dir(root).args([
        "spade",
        "spade/src",
        "systemverilog/rtl/pe_pkg.sv",
        "systemverilog/rtl/pe_alu_slice.sv",
    ]))?;
    let generated = work.join("pe_alu_slice.v");
    run(Command::new(spade)
        .current_dir(root)
        .arg("-o")
        .arg(&generated)
        .arg("spade/src/pe_alu_slice.spade"))?;
    let reference = work.join("pe_alu_slice_original.sv");
    let text = replace_once(
        &read(&root.join("systemverilog/rtl/pe_alu_slice.sv"))?,
        "module pe_alu_slice (",
        "module sv_pe_alu_slice (",
    )?;
    // Rename every identifier occurrence, including instances, but not longer identifiers.
    let mut renamed = String::new();
    for part in text.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        let identifier = part.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        if let Some(suffix) = part
            .strip_prefix("pe_carry_hop")
            .filter(|_| identifier == "pe_carry_hop")
        {
            renamed.push_str("sv_pe_carry_hop");
            renamed.push_str(suffix);
        } else {
            renamed.push_str(part);
        }
    }
    fs::write(&reference, renamed)?;
    let binary = work.join("alu.vvp");
    run(compile(root, "tb", &binary)
        .arg("systemverilog/rtl/pe_pkg.sv")
        .arg(reference)
        .arg(generated)
        .arg("spade/test/tb_alu.sv"))?;
    run(Command::new("vvp").current_dir(root).arg(binary))
}

fn diagnostics(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "warning" | "warnings" | "error" | "errors" | "fatal" | "sorry"
            )
        })
}

fn logged(command: &mut Command, log: &Path) -> Result<Output> {
    let output = command.output().map_err(|source| Error::CommandSpawn {
        command: format!("{command:?}"),
        source,
    })?;
    let mut file = fs::File::create(log)?;
    file.write_all(&output.stdout)?;
    file.write_all(&output.stderr)?;
    io::stdout().write_all(&output.stdout)?;
    io::stderr().write_all(&output.stderr)?;
    if !output.status.success() {
        return Err(Error::LoggedCommandFailed {
            command: format!("{command:?}"),
            status: output.status,
            log: log.to_owned(),
        });
    }
    if [&output.stdout, &output.stderr]
        .iter()
        .any(|stream| diagnostics(&String::from_utf8_lossy(stream)))
    {
        return Err(Error::ToolDiagnostic {
            log: log.to_owned(),
        });
    }
    Ok(output)
}

struct MemoryCase {
    words: u8,
    width: Option<u8>,
}

impl MemoryCase {
    fn check(&self, root: &Path, artifacts: &Path, transpile: &Path, spade: &OsStr) -> Result<()> {
        let words = self.words;
        let (module, top, bench, name, detail, cycles, default_words) =
            if let Some(width) = self.width {
                (
                    "br_sram",
                    "tb_spade_sram",
                    "tb_sram.sv",
                    format!("sram_{words}_{width}"),
                    format!("SRAM WORDS={words} WIDTH={width}"),
                    20000,
                    64,
                )
            } else {
                (
                    "pe_instruction_memory_bank",
                    "tb_spade_imem",
                    "tb_instruction_memory_bank.sv",
                    format!("imem_{words}"),
                    format!("imem WORDS={words}"),
                    10000,
                    8,
                )
            };
        let work = artifacts.join(name);
        fs::create_dir_all(&work)?;
        let generated = if words == default_words {
            root.join(format!("spade/src/{module}.spade"))
        } else {
            let mut text = replace_once(
                &read(&root.join(format!("systemverilog/rtl/{module}.sv")))?,
                &format!("parameter int WORDS = {default_words}"),
                &format!("parameter int WORDS = {words}"),
            )?;
            if let Some(width) = self.width {
                text = replace_once(
                    &text,
                    "parameter int WIDTH = 16",
                    &format!("parameter int WIDTH = {width}"),
                )?;
            }
            let source = work.join(format!("{module}.sv"));
            fs::write(&source, text)?;
            logged(
                Command::new(transpile)
                    .current_dir(root)
                    .arg("spade")
                    .arg(&work)
                    .arg(source),
                &work.join("transpile.log"),
            )?;
            work.join(format!("{module}.spade"))
        };
        let dut = work.join("dut.v");
        let binary = work.join("test.vvp");
        for file in [&dut, &binary] {
            match fs::remove_file(file) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => {
                    return Err(error).with_context(|| format!("remove {}", file.display()));
                }
            }
        }
        logged(
            Command::new(spade)
                .current_dir(root)
                .args(["--no-color", "-o"])
                .arg(&dut)
                .arg(generated),
            &work.join("spade.log"),
        )?;
        let mut command = compile(root, top, &binary);
        command.arg(format!("-P{top}.WORDS={words}"));
        if let Some(width) = self.width {
            command.arg(format!("-P{top}.WIDTH={width}"));
        }
        logged(
            command
                .arg(artifacts.join(format!("sv_{module}.sv")))
                .arg(dut)
                .arg(format!("spade/test/{bench}")),
            &work.join("iverilog.log"),
        )?;
        for seed in [1, 42, 999] {
            let log = work.join(format!("seed_{seed}.log"));
            let output = logged(
                Command::new("vvp")
                    .current_dir(root)
                    .arg("-N")
                    .arg(&binary)
                    .arg(format!("+seed={seed}"))
                    .arg(format!("+cycles={cycles}")),
                &log,
            )?;
            let expected = format!("PASS: Spade {detail} seed={seed}");
            if !([&output.stdout, &output.stderr].iter().any(|stream| {
                String::from_utf8_lossy(stream)
                    .lines()
                    .any(|line| line == expected)
            })) {
                return Err(Error::MissingPassMarker { expected, log });
            }
        }
        Ok(())
    }
}

pub(crate) fn spade_memory(root: &Path) -> Result<()> {
    let spade = tool("SPADE", "spade")?;
    let out = root.join("target/spade-memory");
    fs::create_dir_all(&out)?;
    let build = out.join("dune");
    logged(&mut dune(root, &build, "build"), &out.join("build.log"))?;
    logged(&mut dune(root, &build, "runtest"), &out.join("tests.log"))?;
    let transpile = transpiler(&build);
    logged(
        Command::new(&transpile).current_dir(root).args([
            "spade",
            "spade/src",
            "systemverilog/rtl/br_sram.sv",
            "systemverilog/rtl/pe_instruction_memory_bank.sv",
        ]),
        &out.join("generate.log"),
    )?;
    for module in ["br_sram", "pe_instruction_memory_bank"] {
        let text = replace_once(
            &read(&root.join(format!("systemverilog/rtl/{module}.sv")))?,
            &format!("module {module} "),
            &format!("module sv_{module} "),
        )?;
        fs::write(out.join(format!("sv_{module}.sv")), text)?;
    }
    for (words, width) in [
        (64, Some(16)),
        (2, Some(1)),
        (4, Some(7)),
        (8, Some(13)),
        (8, None),
        (4, None),
        (2, None),
    ] {
        MemoryCase { words, width }.check(root, &out, &transpile, &spade)?;
    }
    println!(
        "PASS: Spade memory suite (21 seeded runs, 330000 random cycles plus directed checks)"
    );
    Ok(())
}

pub(crate) fn veryl_brick(root: &Path, keep: bool) -> Result<()> {
    let mut command = Command::new("python3");
    command
        .current_dir(root)
        .arg("veryl/test/brick_equivalence.py");
    if keep {
        command.arg("--keep");
    }
    run(&mut command)
}

pub(crate) fn veryl_checks(root: &Path) -> Result<()> {
    crate::lint_stubs::generate(root)?;
    let scratch = Scratch::new(root, "veryl-checks")?;
    let work = scratch.path();
    let build = work.join("dune-build");
    run(&mut dune(root, &build, "build"))?;
    let project = work.join("veryl");
    let sources = project.join("src");
    fs::create_dir_all(&sources)?;
    for name in ["Veryl.toml", "Veryl.lock"] {
        fs::copy(root.join("veryl").join(name), project.join(name))?;
    }
    let rtl = root.join("systemverilog/rtl");
    let mut files = fs::read_dir(&rtl)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.retain(|file| file.extension() == Some(OsStr::new("sv")));
    files.sort();
    files.push(root.join("systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv"));
    run(Command::new(transpiler(&build))
        .current_dir(root)
        .arg("veryl")
        .arg(sources)
        .args(files))?;
    let mut veryl = tool("VERYL", "veryl")?;
    // Prefer PATH before the repository-local fallback, as in the original runner.
    if veryl == "veryl" && env::var_os("VERYL").is_none_or(|v| v.is_empty()) {
        let on_path = env::var_os("PATH")
            .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join("veryl").is_file()));
        if !on_path {
            veryl = root.join("target/tools/bin/veryl").into_os_string();
        }
    }
    // Veryl 0.23 wraps long grid indices on pass one and realigns them on pass two.
    for arguments in [
        &["fmt"][..],
        &["fmt"][..],
        &["fmt", "--check"][..],
        &["build"][..],
    ] {
        run(Command::new(&veryl).current_dir(&project).args(arguments))?;
    }
    let generated = project.join("sv");
    for (label, design) in [("generated", &generated), ("rtl", &rtl)] {
        println!("Checking {label}");
        run(Command::new("python3")
            .current_dir(root)
            .arg(CHECKER)
            .arg(design)
            .arg(ERROR_TB)
            .arg(work.join(label))
            .arg("--lib")
            .arg(STUB))?;
    }
    run(Command::new("python3")
        .current_dir(root)
        .args([CHECKER, "--self-test"]))?;
    run(Command::new("python3")
        .current_dir(root)
        .arg("ocaml/transpiler/test/check_veryl_prefix.py")
        .arg("--transpiler")
        .arg(transpiler(&build)))?;
    // The generated tree is already isolated and both baseline checks have completed.
    let path = generated.join("pe_cache_hier.sv");
    fs::write(&path, replace_once(&read(&path)?, HIERARCHY_CLAUSE, "")?)?;
    let mut command = Command::new("python3");
    command
        .current_dir(root)
        .arg(CHECKER)
        .arg(&generated)
        .arg(ERROR_TB)
        .arg(work.join("mutant-check"));
    let result = command.output().map_err(|source| Error::CommandSpawn {
        command: format!("{command:?}"),
        source,
    })?;
    io::stdout().write_all(&result.stdout)?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let mut failures = stdout.lines().filter(|line| line.starts_with("FAIL "));
    if !(result.status.code() == Some(1)
        && result.stderr.is_empty()
        && failures.next()
            == Some("FAIL tb_hier_bad_order: expected message not printed, elaboration exit 0")
        && failures.next().is_none())
    {
        return Err(Error::MutationAccepted {
            status: result.status,
            stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
        });
    }
    println!("PASS: Veryl and RTL parameter checks; mutation sensitivity verified");
    Ok(())
}

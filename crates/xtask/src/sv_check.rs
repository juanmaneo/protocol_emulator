// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::error::{Context, format_error_chain};
use crate::{Error, Result};
use protocol_emulator::isa::{IMEM_WORDS, NOP_WORD};

use crate::tools::{Scratch, clean};

const WARNINGS: &[&str] = &["warning", "sorry"];
const STUB: &str = "target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv";
const PDK: &str = "target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog";

// These exact examples cannot run from zeroed SRAM with constant input pins.
const QDF_PROGRAMS: [(&str, &str); 4] = [
    ("qdf_1001.hex", "SRAM preload prepared from qdf_1001.mem"),
    ("qdf_1002.hex", "SRAM preload prepared from qdf_1002.mem"),
    ("qdf_1003.hex", "SRAM preload prepared from qdf_1003.mem"),
    (
        "qdf_stream.hex",
        "live SRAM mailbox refills and request handshake",
    ),
];

// Requires live USB input timing and serial-host readback, not constant-pin trace comparison.
const USB_CAPTURE_PROGRAM: &str = "usb_fs_capture.hex";

// The live-refill image requires uncached Brick timing; cached RTL is not equivalent.
const USB_STREAM_TX_MODEL_PROGRAM: &str = "usb_fs_stream_tx.hex";

struct Check<'a> {
    root: &'a Path,
    work: &'a Path,
}

impl Check<'_> {
    fn lint(&self, top: &str, options: &[&str], files: &[&str]) -> Result<()> {
        clean(
            Command::new("verilator")
                .current_dir(self.root)
                .args(["--lint-only", "-Wall", "--top-module", top])
                .args(options)
                .args(files),
            WARNINGS,
            false,
        )?;
        Ok(())
    }

    fn synth(&self, script: &str, files: &[&str]) -> Result<()> {
        clean(
            Command::new("yosys")
                .current_dir(self.work)
                .args(["-q", "-e", ".*", "-p", script])
                .args(files.iter().map(|file| self.root.join(file))),
            WARNINGS,
            false,
        )?;
        Ok(())
    }

    fn design(&self, top: &str, files: &[&str]) -> Result<()> {
        self.lint(top, &[], files)?;
        self.synth(
            &format!("hierarchy -check -top {top}; synth -top {top}; check -assert"),
            files,
        )
    }

    fn compile(
        &self,
        name: &str,
        bench: &str,
        files: &[&str],
        pdk: bool,
        options: &[&str],
    ) -> Result<PathBuf> {
        let binary = self.work.join(format!("{name}.vvp"));
        let top = Path::new(bench)
            .file_stem()
            .ok_or(Error::MissingModuleName {
                description: "testbench has no module name",
            })?;
        let mut command = Command::new("iverilog");
        command
            .current_dir(self.root)
            .args([
                "-g2012",
                "-Wall",
                "-c",
                "systemverilog/tools/timescale.f",
                "-s",
            ])
            .arg(top)
            .arg("-o")
            .arg(&binary)
            .args(options);
        if pdk {
            command.args(["-DFUNCTIONAL", "systemverilog/tools/timeunit.sv"]);
        }
        command.args(files).arg(bench);
        if pdk {
            // The PDK carries its own timescale, so read these sources last.
            command.args(
                [
                    "RM_IHPSG13_1P_64x16_c2.v",
                    "RM_IHPSG13_1P_core_behavioral.v",
                ]
                .map(|file| self.root.join(PDK).join(file)),
            );
        }
        clean(&mut command, WARNINGS, false)?;
        Ok(binary)
    }

    fn sim(&self, binary: &Path, args: &[String]) -> Result<Output> {
        clean(
            Command::new("vvp")
                .current_dir(self.root)
                .arg("-n")
                .arg(binary)
                .args(args),
            WARNINGS,
            false,
        )
    }

    fn pass(&self, binary: &Path, args: &[String]) -> Result<()> {
        let output = self.sim(binary, args)?;
        if !(pass_line(&output.stdout) || pass_line(&output.stderr)) {
            return Err(Error::SimulationFailed {
                binary: binary.to_owned(),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        Ok(())
    }

    fn self_test(&self, bench: &str, files: &[&str], pdk: bool) -> Result<()> {
        let source = format!("tb/{bench}.sv");
        self.pass(&self.compile(bench, &source, files, pdk, &[])?, &[])
    }
}

fn pass_line(bytes: &[u8]) -> bool {
    bytes
        .split(|&byte| byte == b'\n')
        .any(|line| line == b"PASS")
}

/// Returns the output without its `PASS` line, so a testbench's own verdict is not compared as trace.
fn without_pass_line(bytes: &[u8]) -> Vec<u8> {
    bytes
        .split_inclusive(|&byte| byte == b'\n')
        .filter(|line| *line != b"PASS\n" && *line != b"PASS")
        .flatten()
        .copied()
        .collect()
}

struct Benches {
    core: PathBuf,
    cpu32: PathBuf,
    memory: PathBuf,
    tt: PathBuf,
    etpu: Vec<(u8, PathBuf)>,
}

fn build_benches(check: &Check<'_>) -> Result<Benches> {
    let core = [
        "systemverilog/rtl/pe_pkg.sv",
        "systemverilog/rtl/pe_alu_slice.sv",
        "systemverilog/rtl/pe_nibble.sv",
        "systemverilog/rtl/pe_instruction_memory_bank.sv",
        "systemverilog/rtl/pe_instruction_memory.sv",
        "systemverilog/rtl/protocol_emulator.sv",
    ];
    let cpu32 = [&core[..], &["systemverilog/rtl/pe_cpu32.sv"]].concat();
    let fabric = [
        "systemverilog/rtl/br_efpga.sv",
        "systemverilog/rtl/br_sram.sv",
    ];
    let sram = [
        "systemverilog/rtl/br_sram_arbiter.sv",
        "systemverilog/rtl/br_sram.sv",
    ];
    let bridge = [
        "systemverilog/rtl/br_efpga.sv",
        "systemverilog/rtl/br_efpga_client.sv",
        "systemverilog/rtl/br_sram_arbiter.sv",
        "systemverilog/rtl/br_cache.sv",
        "systemverilog/rtl/br_sram_macro.sv",
        "systemverilog/rtl/br_bridge.sv",
    ];
    let cache = [
        "systemverilog/rtl/pe_cache.sv",
        "systemverilog/rtl/pe_cache_bridge.sv",
        "systemverilog/rtl/pe_cache_hier.sv",
    ];
    let etpu = [
        "systemverilog/rtl/etpu.sv",
        "systemverilog/rtl/etpu_port.sv",
        "systemverilog/rtl/etpu_dual.sv",
    ];
    let single = [
        "systemverilog/rtl/etpu.sv",
        "systemverilog/rtl/etpu_port.sv",
        "systemverilog/rtl/etpu_single.sv",
    ];
    let grid = [&bridge[..], &etpu, &["systemverilog/rtl/br_etpu_grid.sv"]].concat();
    let brick_components = [
        "systemverilog/rtl/br_cpu_sram_client.sv",
        "systemverilog/rtl/br_efpga.sv",
        "systemverilog/rtl/br_efpga_client.sv",
        "systemverilog/rtl/br_sram_arbiter.sv",
        "systemverilog/rtl/br_sram_macro.sv",
        "systemverilog/rtl/etpu.sv",
        "systemverilog/rtl/etpu_port.sv",
        "systemverilog/rtl/etpu_single.sv",
    ];
    let brick = [
        &cpu32[..],
        &brick_components,
        &["systemverilog/rtl/br_brick.sv"],
    ]
    .concat();
    let tt = [&brick[..], &["tiny_tapeout/src/tt_um_protocol_emulator.sv"]].concat();

    check.design("protocol_emulator", &core)?;
    check.design("pe_cpu32", &cpu32)?;
    check.lint("protocol_emulator", &["-GMEM_EN=0"], &core)?;
    check.lint("br_efpga", &[], &fabric[..1])?;
    check.lint("br_sram", &[], &fabric[1..])?;
    check.synth("synth -top br_efpga -flatten; check -assert", &fabric)?;
    for module in [
        "br_sram_arbiter",
        "br_cpu_sram_client",
        "br_efpga_client",
        "br_cache",
        "pe_cache",
        "pe_cache_bridge",
        "etpu",
        "etpu_port",
    ] {
        check.design(module, &[&format!("systemverilog/rtl/{module}.sv")])?;
    }
    check.lint(
        "br_sram_macro",
        &[],
        &["systemverilog/rtl/br_sram_macro.sv", STUB],
    )?;
    check.design("pe_cache_hier", &cache)?;
    for (module, files) in [
        ("br_bridge", &bridge[..]),
        ("br_brick", &brick),
        ("tt_um_protocol_emulator", &tt),
        ("br_etpu_grid", &grid),
    ] {
        check.design(module, &[files, &[STUB]].concat())?;
    }
    check.design("etpu_single", &single)?;
    check.design("etpu_dual", &etpu)?;
    for (module, files) in [
        ("etpu", &etpu[..1]),
        ("etpu_single", &single),
        ("etpu_dual", &etpu),
        ("br_etpu_grid", &[&grid[..], &[STUB]].concat()),
    ] {
        check.lint(module, &["-GACC_W=24"], files)?;
    }
    check.lint("etpu", &["-GACC_W=8"], &etpu[..1])?;

    let core_sim = check.compile("core", "tb/tb_protocol_emulator.sv", &core, false, &[])?;
    let cpu_sim = check.compile("cpu32", "tb/tb_pe_cpu32.sv", &cpu32, false, &[])?;
    check.pass(&cpu_sim, &[])?;
    check.self_test("tb_pe_mem_off", &core, false)?;
    check.self_test("tb_bridge", &fabric, false)?;
    check.self_test("tb_br_sram_arbiter", &sram, false)?;
    for module in ["br_cpu_sram_client", "br_efpga_client", "br_cache"] {
        check.self_test(
            &format!("tb_{module}"),
            &[&[&format!("systemverilog/rtl/{module}.sv")[..]], &sram[..]].concat(),
            false,
        )?;
    }
    check.self_test(
        "tb_br_sram_macro",
        &[
            "systemverilog/rtl/br_sram.sv",
            "systemverilog/rtl/br_sram_macro.sv",
        ],
        true,
    )?;
    check.self_test("tb_br_bridge", &bridge, true)?;
    check.self_test("tb_pe_cache_hier", &[&bridge[..], &cache].concat(), true)?;
    let mem = [&bridge[..], &cpu32, &cache].concat();
    check.self_test("tb_pe_mem", &mem, true)?;
    let memory = check.compile("events", "tb/tb_pe_mem_run.sv", &mem, true, &[])?;
    check.self_test("tb_pe_link", &cpu32, false)?;
    for bench in ["tb_br_brick", "tb_brick_pair"] {
        check.self_test(bench, &brick, true)?;
    }
    let tt_sim = check.compile(
        "tt",
        "tiny_tapeout/test/tb_tt_um_protocol_emulator.sv",
        &tt,
        true,
        &[],
    )?;
    check.pass(&tt_sim, &["+SELFTEST".into()])?;
    check.self_test("tb_etpu_single", &[&single[..], &sram].concat(), false)?;
    check.self_test("tb_etpu_dual_width", &etpu, false)?;
    check.self_test("tb_br_etpu_grid", &grid, true)?;
    let mut etpu_sim = Vec::new();
    for width in [32, 24, 8] {
        let binary = check.compile(
            &format!("etpu-{width}"),
            "tb/tb_etpu.sv",
            &etpu[..1],
            false,
            &[&format!("-Ptb_etpu.ACC_W={width}")],
        )?;
        etpu_sim.push((width, binary));
    }
    Ok(Benches {
        core: core_sim,
        cpu32: cpu_sim,
        memory,
        tt: tt_sim,
        etpu: etpu_sim,
    })
}

fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("list {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|value| value == extension) {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn padded_listing(text: &str) -> Result<String> {
    let mut words = text.lines().flat_map(|line| {
        line.split('#')
            .next()
            .unwrap_or_default()
            .split_whitespace()
    });
    let mut padded = String::new();
    for _ in 0..IMEM_WORDS {
        let word = words
            .next()
            .map(|word| {
                u16::from_str_radix(word, 16).with_context(|| format!("invalid hex word {word:?}"))
            })
            .transpose()?
            .unwrap_or(NOP_WORD);
        writeln!(padded, "{word:04X}")?;
    }
    if words.next().is_some() {
        return Err(Error::ListingCapacity {
            capacity: IMEM_WORDS,
        });
    }
    Ok(padded)
}

fn model(
    root: &Path,
    binary: &Path,
    options: &[&str],
    hex: &Path,
    cycles: &str,
    pins: &str,
) -> Result<Output> {
    let output = Command::new(binary)
        .current_dir(root)
        .args(options)
        .arg(hex)
        .args([cycles, pins])
        .output()
        .map_err(|source| Error::CommandSpawn {
            command: binary.display().to_string(),
            source,
        })?;
    let expected = i32::from(!output.stderr.is_empty());
    if !(output.status.code() == Some(expected)) {
        return Err(Error::ModelStatus {
            status: output.status,
            expected,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(output)
}

fn sim_args(hex: &Path, cycles: &str, pins: &str) -> [String; 3] {
    [
        format!("+HEX={}", hex.display()),
        format!("+CYCLES={cycles}"),
        format!("+PINS={pins}"),
    ]
}

fn compare(label: &str, expected: &[u8], actual: &[u8]) -> bool {
    if expected == actual {
        return true;
    }
    let expected = String::from_utf8_lossy(expected);
    let actual = String::from_utf8_lossy(actual);
    let mut a = expected.split('\n');
    let mut b = actual.split('\n');
    for line in 1.. {
        let (left, right) = (a.next(), b.next());
        if left != right {
            eprintln!("MISMATCH {label} at line {line}: expected {left:?}, got {right:?}");
            break;
        }
        if left.is_none() {
            eprintln!("MISMATCH {label}: output bytes differ");
            break;
        }
    }
    false
}

#[derive(Default)]
struct Results {
    runs: usize,
    failures: usize,
    event_programs: usize,
    prerequisite_programs: usize,
    model_only_programs: usize,
}

impl Results {
    fn trace(&mut self, label: &str, expected: (&[u8], &[u8]), actual: &Output) {
        self.runs += 1;
        let stdout = compare(&format!("{label} stdout"), expected.0, &actual.stdout);
        let stderr = compare(&format!("{label} stderr"), expected.1, &actual.stderr);
        self.failures += usize::from(!(stdout && stderr));
    }
}

fn qdf_checks(check: &Check<'_>) -> Result<()> {
    for (name, prerequisite) in QDF_PROGRAMS {
        let path = check.root.join("examples").join(name);
        fs::metadata(&path).with_context(|| format!("required QDF example {}", path.display()))?;
        println!("{}: dedicated QDF tests ({prerequisite})", path.display());
    }
    // Include the opt-in real-Brick RTL test; generic benches cannot preload or feed QDF.
    clean(
        Command::new("cargo")
            .current_dir(check.root)
            .args(["test", "--locked", "--quiet", "--target-dir"])
            .arg(check.root.join("target"))
            .args([
                "-p",
                "protocol_emulator",
                "--test",
                "qdf_preloaded",
                "--test",
                "qdf_firmware",
                "--",
                "--include-ignored",
            ]),
        WARNINGS,
        true,
    )?;
    Ok(())
}

fn usb_capture_checks(check: &Check<'_>) -> Result<()> {
    let path = check.root.join("examples").join(USB_CAPTURE_PROGRAM);
    fs::metadata(&path)
        .with_context(|| format!("required USB capture example {}", path.display()))?;
    println!(
        "{}: pin-only TT USB capture and host packet validation",
        path.display()
    );
    clean(
        Command::new("cargo")
            .current_dir(check.root)
            .args(["test", "--locked", "--quiet", "--target-dir"])
            .arg(check.root.join("target"))
            .args([
                "-p",
                "protocol_emulator",
                "--test",
                "usb_firmware_capture",
                "--test",
                "usb_firmware_tt_capture",
                "--",
                "--include-ignored",
            ]),
        WARNINGS,
        true,
    )?;
    Ok(())
}

fn usb_stream_tx_model_checks(check: &Check<'_>) -> Result<()> {
    let path = check
        .root
        .join("examples")
        .join(USB_STREAM_TX_MODEL_PROGRAM);
    let text = fs::read_to_string(&path).with_context(|| {
        format!(
            "required model-only USB stream TX example {}",
            path.display()
        )
    })?;
    if !crate::diff_traces::has_memory_op(&text)? {
        return Err(Error::ModelOnlyExampleWithoutMemory { path });
    }
    println!(
        "{}: model-only uncached Rust Brick live-refill suite; not compared with cached RTL",
        path.display()
    );
    clean(
        Command::new("cargo")
            .current_dir(check.root)
            .args(["test", "--locked", "--quiet", "--target-dir"])
            .arg(check.root.join("target"))
            .args([
                "-p",
                "protocol_emulator",
                "--test",
                "usb_firmware_stream_tx",
            ]),
        WARNINGS,
        true,
    )?;
    Ok(())
}

fn examples(
    check: &Check<'_>,
    benches: &Benches,
    rust: &Path,
    cycles: &str,
    results: &mut Results,
) -> Result<()> {
    let hexes = files(&check.root.join("examples"), "hex")?;
    if hexes.is_empty() {
        return Err(Error::NoExamples);
    }
    qdf_checks(check)?;
    usb_stream_tx_model_checks(check)?;
    let padded = check.work.join("prog.hex");
    for hex in hexes {
        let text = fs::read_to_string(&hex)?;
        fs::write(
            &padded,
            padded_listing(&text).with_context(|| format!("read listing {}", hex.display()))?,
        )?;
        let usb_capture = hex
            .file_name()
            .is_some_and(|file| file == USB_CAPTURE_PROGRAM);
        if usb_capture {
            usb_capture_checks(check)?;
            continue;
        }
        if QDF_PROGRAMS
            .iter()
            .any(|(name, _)| hex.file_name().is_some_and(|file| file == *name))
        {
            results.prerequisite_programs += 1;
            continue;
        }
        if hex
            .file_name()
            .is_some_and(|file| file == USB_STREAM_TX_MODEL_PROGRAM)
        {
            results.model_only_programs += 1;
            continue;
        }
        let memory = crate::diff_traces::has_memory_op(&text)?;
        results.event_programs += usize::from(memory);
        for pins in ["00", "02", "A5", "FF"] {
            let name = format!("{} pins={pins}", hex.display());
            let padded_args = sim_args(&padded, cycles, pins);
            if memory {
                let expected = model(
                    check.root,
                    rust,
                    &["--slices", "8", "--events"],
                    &hex,
                    cycles,
                    pins,
                )?;
                let mut events = check.sim(&benches.memory, &sim_args(&hex, cycles, pins))?;
                if !(pass_line(&events.stdout)) {
                    return Err(Error::TraceTestFailed {
                        bench: "events",
                        name: name.clone(),
                        stdout: String::from_utf8_lossy(&events.stdout).into_owned(),
                    });
                }
                events.stdout = without_pass_line(&events.stdout);
                results.trace(
                    &format!("32-bit CPU events {name}"),
                    (&expected.stdout, &expected.stderr),
                    &events,
                );
                // The PDK SRAM is not zero-initialized; only require a clean run here.
                let mut tt = check.sim(&benches.tt, &padded_args)?;
                tt.stdout.clear();
                results.trace(&format!("Tiny Tapeout {name}"), (b"", b""), &tt);
            } else {
                let core = model(check.root, rust, &[], &hex, cycles, pins)?;
                let cpu32 = model(check.root, rust, &["--slices", "8"], &hex, cycles, pins)?;
                let mut core_run = check.sim(&benches.core, &padded_args)?;
                if !(pass_line(&core_run.stdout)) {
                    return Err(Error::TraceTestFailed {
                        bench: "core",
                        name: name.clone(),
                        stdout: String::from_utf8_lossy(&core_run.stdout).into_owned(),
                    });
                }
                core_run.stdout = without_pass_line(&core_run.stdout);
                results.trace(
                    &format!("core {name}"),
                    (&core.stdout, &core.stderr),
                    &core_run,
                );
                let cpu32_run = check.sim(&benches.cpu32, &padded_args)?;
                results.trace(
                    &format!("32-bit CPU {name}"),
                    (&cpu32.stdout, &cpu32.stderr),
                    &cpu32_run,
                );
                let tt = check.sim(&benches.tt, &padded_args)?;
                results.trace(&format!("Tiny Tapeout {name}"), (&cpu32.stdout, b""), &tt);
            }
        }
    }
    Ok(())
}

fn etpu_vectors(
    check: &Check<'_>,
    benches: &Benches,
    rust: &Path,
    results: &mut Results,
) -> Result<()> {
    let vectors = check.root.join("crates/etpu/tests/vectors");
    for (width, binary) in &benches.etpu {
        let dir = if *width == 24 {
            vectors.join("acc24")
        } else {
            vectors.clone()
        };
        let inputs = files(&dir, "ops")?;
        if inputs.is_empty() {
            return Err(Error::NoEtpuVectors {
                directory: dir.clone(),
            });
        }
        for ops in inputs {
            let output = check.work.join("vector");
            clean(
                Command::new(rust)
                    .current_dir(check.root)
                    .arg(&ops)
                    .arg("--acc-width")
                    .arg(width.to_string())
                    .arg("--hex")
                    .arg(&output),
                WARNINGS,
                false,
            )?;
            results.runs += 1;
            if let Err(error) = check.pass(
                binary,
                &[
                    format!("+OPS={}", output.join("ops.hex").display()),
                    format!("+EXPECTED={}", output.join("expected.hex").display()),
                ],
            ) {
                eprintln!(
                    "{} at ACC_W={width}: {}",
                    ops.display(),
                    format_error_chain(&error)
                );
                results.failures += 1;
            }
        }
    }
    Ok(())
}

pub(crate) fn run(root: &Path, cycles: &str) -> Result<()> {
    if !(cycles
        .parse::<i32>()
        .context("cycles must be a positive integer")?
        > 0)
    {
        return Err(Error::SvCycles);
    }
    // Design sources only. Testbenches may drive stimulus on `negedge clk`, which the rule allows.
    for dir in [
        "systemverilog/rtl",
        "systemverilog/fpga",
        "systemverilog/tiny_tapeout",
    ] {
        for path in files(&root.join(dir), "sv")? {
            let text =
                fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
            if text.contains("negedge") {
                return Err(Error::RtlNegedge { path: path.clone() });
            }
        }
    }
    if !(root.join(PDK).is_dir()) {
        return Err(Error::MissingSramModels {
            directory: PathBuf::from(PDK),
        });
    }
    crate::lint_stubs::generate(root)?;
    let scratch = Scratch::new(root, "sv-check")?;
    let check = Check {
        root,
        work: scratch.path(),
    };
    let benches = build_benches(&check)?;
    let target = root.join("target");
    let triple = "x86_64-unknown-linux-musl";
    clean(
        Command::new("cargo")
            .current_dir(root)
            .args(["build", "-q", "--target", triple, "--target-dir"])
            .arg(&target)
            .args(["-p", "protocol_emulator", "-p", "etpu"]),
        WARNINGS,
        false,
    )?;
    let bin = target.join(triple).join("debug");
    let mut results = Results::default();
    examples(
        &check,
        &benches,
        &bin.join("protocol_emulator"),
        cycles,
        &mut results,
    )?;
    etpu_vectors(&check, &benches, &bin.join("etpu"), &mut results)?;
    let Results {
        runs,
        failures,
        event_programs,
        prerequisite_programs,
        model_only_programs,
    } = results;
    if failures != 0 {
        return Err(Error::SimulationMismatch { failures, runs });
    }
    println!(
        "lint, synthesis and simulation warning-free; all {runs} core, 32-bit CPU, brick, wrapper and eTPU runs match Rust ({cycles} cycles; {event_programs} self-contained programs with LD/ST compared by events); {prerequisite_programs} QDF programs verified by preloaded Brick RTL and streaming Brick-model suites; {model_only_programs} model-only USB stream TX programs verified on the uncached Rust Brick, not compared with cached RTL"
    );
    Ok(())
}

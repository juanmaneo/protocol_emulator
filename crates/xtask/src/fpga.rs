// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::tools::{Scratch, clean, run};
use crate::{FPGA_OUT_DIR, IMEM_WORDS};

const TOP: &str = "arty_a7_top";
const WARNINGS: &[&str] = &["warning", "sorry"];

pub(crate) mod load_program;

const SOURCES: &[&str] = &[
    "systemverilog/rtl/pe_pkg.sv",
    "systemverilog/rtl/pe_alu_slice.sv",
    "systemverilog/rtl/pe_nibble.sv",
    "systemverilog/rtl/pe_instruction_memory_bank.sv",
    "systemverilog/rtl/pe_instruction_memory.sv",
    "systemverilog/rtl/protocol_emulator.sv",
    "systemverilog/rtl/pe_cpu32.sv",
    "systemverilog/rtl/br_efpga.sv",
    "systemverilog/rtl/br_efpga_client.sv",
    "systemverilog/rtl/br_cpu_sram_client.sv",
    "systemverilog/rtl/br_sram_arbiter.sv",
    "fpga/br_sram_macro.sv",
    "systemverilog/rtl/etpu.sv",
    "systemverilog/rtl/etpu_port.sv",
    "systemverilog/rtl/etpu_single.sv",
    "systemverilog/rtl/br_brick.sv",
    "fpga/arty_a7_uart_rx.sv",
    "fpga/arty_a7_brick_loader.sv",
    "fpga/arty_a7_oled_init.sv",
    "fpga/arty_a7_spi_monitor.sv",
    "fpga/arty_a7_oled_spi_demo.sv",
    "fpga/arty_a7_top.sv",
];

fn output_dir(root: &Path) -> Result<PathBuf> {
    let out = root.join(FPGA_OUT_DIR);
    fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
    Ok(out)
}

pub(crate) fn test(root: &Path) -> Result<()> {
    let out = output_dir(root)?;
    let scratch = Scratch::new(root, "fpga-test")?;
    let imem = scratch.path().join("imem.hex");
    let listing = root.join("fpga/spi_master_brick.hex");
    let text =
        fs::read_to_string(&listing).with_context(|| format!("read {}", listing.display()))?;
    let mut words: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split('#').next()?.split_whitespace().next())
        .collect();
    ensure!(
        words.len() <= IMEM_WORDS,
        "{} exceeds IMEM capacity",
        listing.display()
    );
    words.resize(IMEM_WORDS, "E000");
    fs::write(&imem, format!("{}\n", words.join("\n")))?;
    clean(
        Command::new("cargo").current_dir(root).args([
            "test",
            "-p",
            "xtask",
            "--test",
            "fpga_load",
            "--",
            "--nocapture",
        ]),
        WARNINGS,
        true,
    )?;
    clean(
        Command::new("iverilog")
            .current_dir(root)
            .args(["-g2012", "-Wall", "-c"])
            .arg(root.join("systemverilog/tools/timescale.f"))
            .args(["-s", "tb_arty_a7_top", "-o"])
            .arg(out.join("tb_arty_a7_top.vvp"))
            .args(SOURCES.iter().map(|file| root.join(file)))
            .arg(root.join("fpga/tb_arty_a7_top.sv")),
        WARNINGS,
        true,
    )?;
    let mut imem_arg = std::ffi::OsString::from("+IMEM=");
    imem_arg.push(&imem);
    let result = clean(
        Command::new("vvp")
            .current_dir(out)
            .args(["-n", "./tb_arty_a7_top.vvp"])
            .arg(imem_arg),
        WARNINGS,
        true,
    )?;
    ensure!(
        [&result.stdout, &result.stderr].iter().any(|stream| {
            String::from_utf8_lossy(stream)
                .lines()
                .any(|line| line.starts_with("PASS: "))
        }),
        "Arty A7 testbench did not pass"
    );
    Ok(())
}

pub(crate) fn synth(root: &Path) -> Result<()> {
    let out = output_dir(root)?;
    run(Command::new("verilator")
        .current_dir(root)
        .args(["--lint-only", "-Wall", "--top-module", TOP])
        .args(SOURCES.iter().map(|file| root.join(file))))?;
    for script in [
        "synth_xilinx -family xc7 -top arty_a7_top; check -assert; tee -o utilization_plain.txt stat",
        "synth_xilinx -family xc7 -nocarry -top arty_a7_top; splitnets -driver; clean -purge; setundef -zero -params; check -assert; write_verilog -noattr arty_a7_top.v; tee -o utilization.txt stat",
    ] {
        run(Command::new("yosys")
            .current_dir(&out)
            .args(["-q", "-e", ".*", "-p", script])
            .args(SOURCES.iter().map(|file| root.join(file))))?;
    }
    let report = out.join("utilization_plain.txt");
    let text = fs::read_to_string(&report).with_context(|| format!("read {}", report.display()))?;
    let mut headers = 0;
    let (mut lut, mut ff, mut ram, mut bram18, mut bram36, mut dsp) = (0, 0, 0, 0, 0, 0);
    for line in text.lines() {
        if line.contains("Count including submodules") {
            headers += 1;
        }
        if headers != 2 {
            continue;
        }
        let mut columns = line.split_whitespace();
        if let (Some(count), Some(cell), None) = (columns.next(), columns.next(), columns.next()) {
            let Ok(count) = count.parse::<u32>() else {
                continue;
            };
            if matches!(cell, "LUT1" | "LUT2" | "LUT3" | "LUT4" | "LUT5" | "LUT6") {
                lut += count;
            } else if cell.starts_with("FD") {
                ff += count;
            } else if cell.starts_with("RAMB36") {
                bram36 += count;
            } else if cell.starts_with("RAMB18") {
                bram18 += count;
            } else if cell.starts_with("DSP48") {
                dsp += count;
            } else if cell.starts_with("RAM") {
                ram += count;
            }
        }
    }
    let bram = f64::from(bram36) + f64::from(bram18) / 2.0;
    println!("Arty A7-35T (XC7A35T) utilisation from Yosys synth_xilinx, plain run:");
    println!(
        "  LUT1-6       {lut:6} of 20800  ({:.0}%)",
        f64::from(lut) / 208.0
    );
    println!("  LUTRAM cells {ram:6} (not in the LUT count)");
    println!(
        "  FF           {ff:6} of 41600  ({:.0}%)",
        f64::from(ff) / 416.0
    );
    println!(
        "  BRAM36       {bram:6.1} of 50     ({:.0}%; RAMB18 halved)",
        bram * 2.0
    );
    println!(
        "  DSP48E1      {dsp:6} of 90     ({:.0}%)",
        f64::from(dsp) / 0.9
    );
    println!("reports and Vivado netlist: {}", out.display());
    Ok(())
}

pub(crate) fn vivado(root: &Path, program: bool) -> Result<()> {
    let installation = env::var_os("VIVADO_ROOT")
        .filter(|var| !var.is_empty())
        .context("set VIVADO_ROOT to the Vivado installation directory")?;
    let installation = env::current_dir()?.join(installation);
    let binary = installation.join("bin/vivado");
    ensure!(
        binary.is_file(),
        "Vivado executable not found: {}",
        binary.display()
    );
    let mut libraries = vec![installation.join("lib/lnx64.o/Ubuntu/24")];
    if let Some(previous) = env::var_os("LD_LIBRARY_PATH").filter(|var| !var.is_empty()) {
        libraries.extend(env::split_paths(&previous));
    }
    let (script, log, journal) = if program {
        (
            "fpga/program.tcl",
            "vivado_program.log",
            "vivado_program.jou",
        )
    } else {
        ("fpga/build.tcl", "vivado.log", "vivado.jou")
    };
    run(Command::new(binary)
        .current_dir(output_dir(root)?)
        .env("LD_LIBRARY_PATH", env::join_paths(libraries)?)
        .args(["-mode", "batch", "-source"])
        .arg(root.join(script))
        .args(["-log", log, "-journal", journal]))
}

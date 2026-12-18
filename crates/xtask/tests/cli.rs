// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks how `cargo xtask` dispatches its commands, what it prints for help and errors, and the
//! exit status of each case. The binary cases only use paths that fail before any task writes.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use std::process::{Command, Output};

use xtask::diff_traces::DEFAULT_CYCLES;
use xtask::tt_precheck::Stage;
use xtask::{Task, USAGE};

/// Turns the string slices of a test into the owned arguments that `Task::parse` takes.
fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// Runs the built `xtask` binary with `args` and captures its output.
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .output()
        .expect("run xtask")
}

#[test]
fn each_command_name_selects_its_task() {
    assert_eq!(Task::parse(&words(&["coverage"])), Some(Task::Coverage));
    assert_eq!(Task::parse(&words(&["fpga"])), Some(Task::Fpga));
    assert_eq!(Task::parse(&words(&["cleanup"])), Some(Task::Cleanup));
    assert_eq!(
        Task::parse(&words(&["coverage-ocaml"])),
        Some(Task::CoverageOcaml)
    );
    assert_eq!(Task::parse(&words(&["fpga-test"])), Some(Task::FpgaTest));
    assert_eq!(Task::parse(&words(&["fpga-synth"])), Some(Task::FpgaSynth));
    assert_eq!(
        Task::parse(&words(&["fpga-vivado"])),
        Some(Task::FpgaVivado)
    );
    assert_eq!(
        Task::parse(&words(&["fpga-program"])),
        Some(Task::FpgaProgram)
    );
    assert_eq!(
        Task::parse(&words(&["fpga-load", "--view", "6", "program.hex"])),
        Some(Task::FpgaLoad(words(&["--view", "6", "program.hex"])))
    );
    assert_eq!(
        Task::parse(&words(&["examples"])),
        Some(Task::Examples(Vec::new()))
    );
    assert_eq!(
        Task::parse(&words(&["usb-fs-data", "data0", "FF", "01"])),
        Some(Task::UsbFsData(words(&["data0", "FF", "01"])))
    );
    assert_eq!(
        Task::parse(&words(&["diff-traces"])),
        Some(Task::DiffTraces(DEFAULT_CYCLES.to_owned()))
    );
    assert_eq!(
        Task::parse(&words(&["benchmark"])),
        Some(Task::Benchmark("5000000".to_owned()))
    );
    assert_eq!(Task::parse(&words(&["lint-stubs"])), Some(Task::LintStubs));
    assert_eq!(Task::parse(&words(&["hdl-check"])), Some(Task::HdlCheck));
    assert_eq!(
        Task::parse(&words(&["sv-check"])),
        Some(Task::SvCheck("200".to_owned()))
    );
    assert_eq!(
        Task::parse(&words(&["sv-check", "42"])),
        Some(Task::SvCheck("42".to_owned()))
    );
    assert_eq!(
        Task::parse(&words(&["compiler-matrix", "gcc14", "clang18"])),
        Some(Task::CompilerMatrix(words(&["gcc14", "clang18"])))
    );
    assert_eq!(
        Task::parse(&words(&["systemc"])),
        Some(Task::Systemc("all".to_owned()))
    );
    assert_eq!(
        Task::parse(&words(&["systemc", "test"])),
        Some(Task::Systemc("test".to_owned()))
    );
    assert_eq!(
        Task::parse(&words(&[
            "build-libstdcxx-backtrace",
            "gcc-source",
            "target/libbacktrace",
        ])),
        Some(Task::BuildLibstdcxxBacktrace {
            source: "gcc-source".into(),
            output: "target/libbacktrace".into(),
        })
    );
}

#[test]
fn systemc_takes_a_known_optional_action() {
    for action in [
        "all",
        "build",
        "test",
        "check",
        "format",
        "format-check",
        "header-guards",
        "lint",
        "test-compilers",
        "check-toolchain",
    ] {
        assert_eq!(
            Task::parse(&words(&["systemc", action])),
            Some(Task::Systemc(action.to_owned()))
        );
    }
    assert_eq!(Task::parse(&words(&["systemc", "unknown"])), None);
}

#[test]
fn tt_precheck_takes_no_stage_or_one_stage() {
    assert_eq!(
        Task::parse(&words(&["tt-precheck"])),
        Some(Task::TtPrecheck(Stage::All))
    );
    assert_eq!(
        Task::parse(&words(&["tt-precheck", "pdk"])),
        Some(Task::TtPrecheck(Stage::Pdk))
    );
    assert_eq!(
        Task::parse(&words(&["tt-precheck", "build"])),
        Some(Task::TtPrecheck(Stage::Build))
    );
    assert_eq!(
        Task::parse(&words(&["tt-precheck", "precheck"])),
        Some(Task::TtPrecheck(Stage::Precheck))
    );
    assert_eq!(Task::parse(&words(&["tt-precheck", "harden"])), None);
    assert_eq!(
        Task::parse(&words(&["tt-precheck", "build", "precheck"])),
        None
    );
}

#[test]
fn benchmark_takes_one_optional_cycle_count() {
    assert_eq!(
        Task::parse(&words(&["benchmark", "123"])),
        Some(Task::Benchmark("123".to_owned()))
    );
}

#[test]
fn diff_traces_takes_one_optional_cycle_count() {
    assert_eq!(
        Task::parse(&words(&["diff-traces", "5000"])),
        Some(Task::DiffTraces("5000".to_owned()))
    );
}

#[test]
fn examples_keeps_its_names_in_the_order_given() {
    assert_eq!(
        Task::parse(&words(&["examples", "uart_tx", "blink"])),
        Some(Task::Examples(words(&["uart_tx", "blink"])))
    );
}

#[test]
fn unknown_names_and_extra_arguments_select_no_task() {
    assert_eq!(Task::parse(&[]), None);
    assert_eq!(Task::parse(&words(&["help"])), None);
    assert_eq!(Task::parse(&words(&["usb-fs-data"])), None);
    assert_eq!(Task::parse(&words(&["FPGA"])), None);
    assert_eq!(Task::parse(&words(&["coverage", "now"])), None);
    assert_eq!(Task::parse(&words(&["fpga", "spi_master"])), None);
    assert_eq!(Task::parse(&words(&["cleanup", "--force"])), None);
    assert_eq!(Task::parse(&words(&["diff-traces", "1", "2"])), None);
    assert_eq!(Task::parse(&words(&["benchmark", "1", "2"])), None);
    assert_eq!(Task::parse(&words(&["sv-check", "1", "2"])), None);
    assert_eq!(Task::parse(&words(&["systemc", "clean"])), None);
    assert_eq!(Task::parse(&words(&["systemc", "test", "extra"])), None);
}

#[test]
fn usage_lists_every_command() {
    for name in [
        "coverage",
        "examples [name...]",
        "usb-fs-data <data0|data1> [hex-byte...]",
        "fpga",
        "cleanup",
        "diff-traces [cycles]",
        "coverage-ocaml",
        "fpga-test",
        "fpga-synth",
        "fpga-vivado",
        "fpga-program",
        "fpga-load [options] <program>",
        "benchmark [cycles]",
        "lint-stubs",
        "hdl-check",
        "sv-check [cycles]",
        "compiler-matrix [row...]",
        "systemc [action]",
        "tt-precheck [pdk|build|precheck]",
        "build-libstdcxx-backtrace <gcc-source-root> <output-dir>",
    ] {
        assert!(USAGE.contains(name), "usage lacks {name}");
    }
}

#[test]
fn no_arguments_print_the_usage_and_fail() {
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("{USAGE}\n")
    );
}

#[test]
fn unknown_command_prints_the_usage_and_fails() {
    for command in ["help", "--help", "frobnicate"] {
        let output = run(&[command]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("{USAGE}\n"),
            "{command}"
        );
    }
}

#[test]
fn extra_arguments_print_the_usage_and_fail() {
    let output = run(&["coverage", "now"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("{USAGE}\n")
    );
}

#[test]
fn missing_example_names_the_file_and_fails() {
    let output = run(&["examples", "no_such_example_for_xtask_tests"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr.starts_with("xtask: cannot read "), "{stderr}");
    assert!(
        stderr.contains("no_such_example_for_xtask_tests.asm"),
        "{stderr}"
    );
    let cause = std::io::Error::from_raw_os_error(nix::libc::ENOENT).to_string();
    assert_eq!(
        stderr.matches(&cause).count(),
        1,
        "the CLI must report the original I/O cause exactly once: {stderr}"
    );
}

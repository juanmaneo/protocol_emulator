// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

use common::Scratch;
use xtask::Task;

fn tool(root: &Scratch, name: &str, body: &str) {
    let relative = format!("tools/{name}");
    root.write(&relative, &format!("#!/bin/sh\nset -eu\n{body}\n"))
        .expect("write mock tool");
    fs::set_permissions(
        root.root().join(relative),
        fs::Permissions::from_mode(0o755),
    )
    .expect("make tool executable");
}

// Run each scenario in a child to isolate PATH and the mock tools' environment from other tests.
fn invoke(root: &Scratch, task: &str, mode: &str) -> Output {
    let paths = [root.root().join("tools"), "/usr/bin".into(), "/bin".into()];
    Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", "workflow_child", "--nocapture"])
        .env("PATH", env::join_paths(paths).expect("join PATH"))
        .env("XTASK_TEST_ROOT", root.root())
        .env("XTASK_TEST_COMMAND", task)
        .env("TEST_MODE", mode)
        .output()
        .expect("run isolated test")
}

#[test]
fn workflow_child() {
    let Some(root) = env::var_os("XTASK_TEST_ROOT") else {
        return;
    };
    let task =
        Task::parse(&[env::var("XTASK_TEST_COMMAND").expect("task name")]).expect("parse task");
    if let Err(error) = task.run(Path::new(&root)) {
        panic!("{error:#}");
    }
}

#[test]
fn benchmark_builds_both_models_and_writes_metadata_and_hyperfine_table() {
    let root = Scratch::new("benchmark").expect("create repository");
    fs::create_dir_all(root.root().join("ocaml")).expect("OCaml project");
    fs::create_dir_all(root.root().join("docs")).expect("docs directory");
    tool(
        &root,
        "cargo",
        "test \"$*\" = \"build -q --release --manifest-path $XTASK_TEST_ROOT/Cargo.toml\"",
    );
    tool(
        &root,
        "dune",
        r#"
        test "$DUNE_BUILD_DIR" = "$XTASK_TEST_ROOT/target/ocaml"
        case "$*" in
            clean) ;;
            'build --profile release ./bin/main.exe') test "$DUNE_CACHE" = disabled;;
            *) exit 2;;
        esac
    "#,
    );
    tool(
        &root,
        "hyperfine",
        r#"
        test "$1 $2 $3 $4 $5 $6" = '--warmup 2 --runs 10 --shell=none --export-markdown'
        case "$8" in *target/x86_64-unknown-linux-musl/release/protocol_emulator*toggle.hex*5000000) ;; *) exit 3;; esac
        case "$9" in *target/ocaml/default/bin/main.exe*toggle.hex*5000000) ;; *) exit 4;; esac
        printf '| Command | Mean |\n|---|---|\n' > "$7"
    "#,
    );
    tool(&root, "nproc", "test \"$*\" = --all; echo 8");
    tool(&root, "uname", "test \"$*\" = -sm; echo 'TestOS x86_64'");

    let output = invoke(&root, "benchmark", "ok");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read_to_string(root.root().join("docs/benchmark.md")).expect("report");
    assert!(report.contains("5000000 cycles"), "{report}");
    assert!(report.contains("8 threads, TestOS x86_64"), "{report}");
    assert!(report.contains("| Command | Mean |"), "{report}");
    assert_eq!(
        fs::read_dir(root.root().join("target/tmp"))
            .expect("scratch parent")
            .count(),
        0
    );
}

#[test]
fn benchmark_rejects_non_positive_or_non_numeric_cycle_counts() {
    let root = Scratch::new("benchmark-invalid").expect("create repository");
    for cycles in ["0", "nope"] {
        let error = Task::Benchmark(cycles.to_owned())
            .run(root.root())
            .expect_err("invalid cycle count fails");
        assert!(error.to_string().contains("positive integer"), "{error:#}");
    }
}

#[test]
fn fpga_test_pads_imem_and_rejects_warnings_missing_pass_and_errors() {
    let root = Scratch::new("fpga-test").expect("create repository");
    root.write("fpga/spi_master_brick.hex", "# header\nABCD # first word\n")
        .expect("write input");
    tool(
        &root,
        "python3",
        "test \"$*\" = '-W error -m unittest discover -s fpga -p test_*.py'",
    );
    tool(
        &root,
        "iverilog",
        "case \"$*\" in *fpga/br_sram_macro.sv*fpga/tb_arty_a7_top.sv) ;; *) exit 42;; esac",
    );
    tool(
        &root,
        "vvp",
        r#"
        imem=${3#+IMEM=}
        test "$(wc -l < "$imem")" -eq 64
        test "$(sed -n '1p' "$imem")" = ABCD
        test "$(sed -n '64p' "$imem")" = E000
        case "$TEST_MODE" in
            warning) echo 'SoRRy: unsupported' >&2;;
            missing) exit 0;;
            error) exit 17;;
        esac
        echo 'PASS: Arty testbench'
    "#,
    );
    for (mode, expected) in [
        ("ok", ""),
        ("warning", "emitted a warning"),
        ("missing", "did not pass"),
        ("error", "exit status: 17"),
    ] {
        let output = invoke(&root, "fpga-test", mode);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.success(),
            expected.is_empty(),
            "{mode}: {error}"
        );
        assert!(error.contains(expected), "{mode}: {error}");
        assert_eq!(
            fs::read_dir(root.root().join("target/tmp"))
                .expect("scratch parent")
                .count(),
            0
        );
    }
}

#[test]
fn ocaml_coverage_rejects_low_summary_and_zero_count_points() {
    let root = Scratch::new("ocaml-coverage").expect("create repository");
    fs::create_dir(root.root().join("ocaml")).expect("OCaml project");
    tool(
        &root,
        "dune",
        r#"
        test "$PWD" = "$XTASK_TEST_ROOT/ocaml"
        test "$DUNE_BUILD_DIR" = "$XTASK_TEST_ROOT/target/ocaml-coverage"
        test "$DUNE_CACHE" = disabled
        case "$*" in
            clean) ;;
            'test --force') test "$BISECT_ENABLE" = yes;;
            *) exit 2;;
        esac
    "#,
    );
    tool(
        &root,
        "bisect-ppx-report",
        r#"
        case "$*" in *--expect=hardcaml/bin/*--do-not-expect=hardcaml/src/ports.ml*) ;; *) exit 3;; esac
        if [ "$1" = summary ]; then
            if [ "$TEST_MODE" = low ]; then printf '99.99 %% src/a.ml\n'; fi
            printf '100.00 %% src/b.ml\n100.00 %% total\n'
        else
            for last do :; done
            mkdir -p "$last/src"
            if [ "$TEST_MODE" = zero ]; then
                printf 'data-count="0"\n' > "$last/src/a.ml.html"
            else
                printf 'data-count="1"\n' > "$last/src/a.ml.html"
            fi
        fi
    "#,
    );
    for (mode, expected) in [
        ("ok", ""),
        ("low", "coverage below 100%"),
        ("zero", "points with a zero count"),
    ] {
        let output = invoke(&root, "coverage-ocaml", mode);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.success(),
            expected.is_empty(),
            "{mode}: {error}"
        );
        assert!(error.contains(expected), "{mode}: {error}");
    }
}

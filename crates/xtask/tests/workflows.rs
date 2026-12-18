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

fn hdl_tools(root: &Scratch) {
    root.write(
        "crates/xtask/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv",
        "module RM_IHPSG13_1P_64x16_c2; endmodule\n",
    )
    .expect("lint stub template");
    root.write("veryl/src/core.veryl", "module core {}\n")
        .expect("Veryl source");
    root.write(
        "spade/src/demo.spade",
        "entity first = 0\nentity second = 1\n",
    )
    .expect("Spade source");
    tool(
        root,
        "veryl",
        r#"
        test "$PWD" = "$XTASK_TEST_ROOT/veryl"
        test "$*" = build
        mkdir -p sv
        if [ "$TEST_MODE" = negedge ]; then
            printf 'module core; always_ff @(negedge clk) q <= d; endmodule\n' > sv/core.sv
        else
            printf 'module core; endmodule\n' > sv/core.sv
        fi
        printf '%s\n' "$PWD/sv/core.sv" > protocol_emulator.f
        if [ "$TEST_MODE" = veryl-warning ]; then echo 'Warning: mock warning'; fi
        "#,
    );
    tool(
        root,
        "spade",
        r#"
        test "$1" = -o
        output=$2
        cat > "$output" <<'EOF'
`define SHARED_PREAMBLE
module first (input logic a);
endmodule
module second (input logic b);
endmodule
module \std::cdc::sync2[1951] (input logic c);
endmodule
EOF
        if [ "$TEST_MODE" = spade-warning ]; then echo 'Warning: mock warning'; fi
        "#,
    );
    tool(
        root,
        "verilator",
        r#"
        printf '%s\n' "$*" >> "$XTASK_TEST_ROOT/verilator.log"
        test "$1 $2 $3" = '--lint-only -Wall --top-module'
        case "$4" in
            core) test "$5" = "$XTASK_TEST_ROOT/veryl/sv/core.sv"
                  test "$6" = "$XTASK_TEST_ROOT/target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv"
                  test -s "$6";;
            first|second) test "$5" = -y
                          test "$7" = "$6/$4.sv"
                          grep -q 'SHARED_PREAMBLE' "$7"
                          grep -q 'SHARED_PREAMBLE' "$6/std::cdc::sync2[1951].sv";;
            *) exit 4;;
        esac
        if [ "$TEST_MODE" = verilator-warning ]; then echo 'Warning: mock warning'; fi
        "#,
    );
}

fn sv_check_tools(root: &Scratch) {
    for directory in [
        "systemverilog/rtl",
        "systemverilog/fpga",
        "systemverilog/tiny_tapeout",
        "tiny_tapeout/src",
        "tiny_tapeout/test",
        "systemverilog/testbench/rtl",
        "pdk/ihp-sg13cmos5l",
        "crates/etpu/tests/vectors/acc24",
        "examples",
    ] {
        fs::create_dir_all(root.root().join(directory)).expect("workflow directory");
    }
    root.write(
        "crates/xtask/templates/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv",
        "module RM_IHPSG13_1P_64x16_c2; endmodule\n",
    )
    .expect("lint stub template");
    for model in [
        "RM_IHPSG13_1P_64x16_c2.v",
        "RM_IHPSG13_1P_core_behavioral.v",
    ] {
        root.write(
            &format!("target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog/{model}"),
            "",
        )
        .expect("mock PDK simulation model");
    }
    root.write("examples/demo.hex", "1234 # comment\n\nabcd E000\n")
        .expect("hex listing");
    for name in ["qdf_1001", "qdf_1002", "qdf_1003", "qdf_stream"] {
        root.write(&format!("examples/{name}.hex"), "F000\n")
            .expect("prerequisite-dependent listing");
    }
    root.write("examples/usb_fs_stream_tx.hex", "F000\n")
        .expect("model-only uncached Brick listing");
    root.write("crates/etpu/tests/vectors/demo.ops", "vector\n")
        .expect("eTPU vector");
    root.write("crates/etpu/tests/vectors/acc24/demo.ops", "vector\n")
        .expect("24-bit eTPU vector");

    tool(root, "verilator", r#"test "$1" = --lint-only"#);
    tool(root, "yosys", ":");
    tool(
        root,
        "iverilog",
        r#"
        output=
        while [ "$#" -gt 0 ]; do
            if [ "$1" = -o ]; then output=$2; shift 2; else shift; fi
        done
        test -n "$output"
        : > "$output"
    "#,
    );
    tool(
        root,
        "vvp",
        r#"
        binary=$2
        printf '%s\n' "$*" >> "$XTASK_TEST_ROOT/simulator.log"
        hex=
        self_test=
        for argument do
            case "$argument" in
                +HEX=*) hex=${argument#+HEX=};;
                +SELFTEST) self_test=1;;
                +OPS=*) self_test=1;;
            esac
        done
        if [ "$TEST_MODE" = etpu-spawn ]; then
            # A symlink loop fails exec without falling through to a system-installed vvp.
            case "$binary" in
                *etpu-32.vvp) rm -- "$0"; ln -s vvp "$0";;
            esac
        fi
        if [ "$TEST_MODE" = bad-pass ]; then
            printf 'not PASS\nPASS extra\n'
            exit 0
        fi
        if [ -n "$self_test" ] || [ -z "$hex" ]; then
            echo PASS
            exit 0
        fi
        case "$binary" in
            *events.vvp) printf 'ld 00 00000000\nPASS\n'; exit 0;;
        esac
        test "$(wc -l < "$hex")" -eq 64
        if [ "$(sed -n '1p' "$hex")" = F000 ]; then
            case "$binary" in *tt.vvp) exit 0;; *) exit 5;; esac
        fi
        test "$(sed -n '1p' "$hex")" = 1234
        test "$(sed -n '2p' "$hex")" = ABCD
        test "$(sed -n '3p' "$hex")" = E000
        case "$binary" in
            *core.vvp) printf '0 0 0\nPASS\n';;
            *) printf '0 0 0\n';;
        esac
    "#,
    );
    tool(
        root,
        "cargo",
        r#"
        printf '%s\n' "$*" >> "$XTASK_TEST_ROOT/cargo.log"
        if [ "$1" = test ]; then
            case "$*" in
                "test --locked --quiet --target-dir $XTASK_TEST_ROOT/target -p protocol_emulator --test qdf_preloaded --test qdf_firmware -- --include-ignored")
                    case "$TEST_MODE" in
                        qdf-failure) echo 'QDF packet mismatch' >&2; exit 1;;
                        qdf-warning) echo 'warning: QDF fixture';;
                    esac;;
                "test --locked --quiet --target-dir $XTASK_TEST_ROOT/target -p protocol_emulator --test usb_firmware_stream_tx")
                    case "$TEST_MODE" in
                        usb-stream-failure) echo 'USB stream packet mismatch' >&2; exit 1;;
                        usb-stream-warning) echo 'warning: USB stream fixture';;
                    esac;;
                *) exit 4;;
            esac
            exit 0
        fi
        test "$1" = build
        bin="$XTASK_TEST_ROOT/target/x86_64-unknown-linux-musl/debug"
        mkdir -p "$bin"
        cat > "$bin/protocol_emulator" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$XTASK_TEST_ROOT/model.log"
case "$*" in
    *--events*) printf 'ld 00 00000000\n';;
    *) printf '0 0 0\n';;
esac
EOF
        cat > "$bin/etpu" <<'EOF'
#!/bin/sh
output=
while [ "$#" -gt 0 ]; do
    if [ "$1" = --hex ]; then output=$2; shift 2; else shift; fi
done
mkdir -p "$output"
: > "$output/ops.hex"
: > "$output/expected.hex"
EOF
        chmod +x "$bin/protocol_emulator" "$bin/etpu"
    "#,
    );
}

// Run each scenario in a child to isolate PATH and the mock tools' environment from other tests.
fn invoke(root: &Scratch, task: &str, mode: &str) -> Output {
    invoke_with(root, task, mode, &[])
}

fn invoke_with(root: &Scratch, task: &str, mode: &str, vars: &[(&str, &str)]) -> Output {
    let paths = [root.root().join("tools"), "/usr/bin".into(), "/bin".into()];
    Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", "workflow_child", "--nocapture"])
        .env("PATH", env::join_paths(paths).expect("join PATH"))
        .env("XTASK_TEST_ROOT", root.root())
        .env("XTASK_TEST_COMMAND", task)
        .env("TEST_MODE", mode)
        .envs(vars.iter().copied())
        .output()
        .expect("run isolated test")
}

#[test]
fn workflow_child() {
    let Some(root) = env::var_os("XTASK_TEST_ROOT") else {
        return;
    };
    let words = env::var("XTASK_TEST_COMMAND")
        .expect("task name")
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let task = Task::parse(&words).expect("parse task");
    if let Err(error) = task.run(Path::new(&root)) {
        panic!("{:#}", anyhow::Error::new(error));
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
        test "$DUNE_BUILD_DIR" = "$XTASK_TEST_ROOT/target/dune/ocaml"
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
        case "$9" in *target/dune/ocaml/default/bin/main.exe*toggle.hex*5000000) ;; *) exit 4;; esac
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
        "cargo",
        "test \"$*\" = 'test -p xtask --test fpga_load -- --nocapture'",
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

#[test]
fn hdl_check_builds_and_warning_fatal_lints_both_designs() {
    let root = Scratch::new("hdl-check").expect("create repository");
    hdl_tools(&root);

    let output = invoke(&root, "hdl-check", "ok");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let log = fs::read_to_string(root.root().join("verilator.log")).expect("Verilator log");
    for top in ["core", "first", "second"] {
        assert!(log.contains(&format!("--top-module {top}")), "{log}");
    }
    assert!(
        root.root()
            .join("target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv")
            .is_file()
    );
    assert_eq!(
        fs::read_dir(root.root().join("target/tmp"))
            .expect("temporary directory")
            .count(),
        0
    );
}

#[test]
fn sv_check_uses_public_task_to_pad_listings_and_require_an_exact_pass_line() {
    let root = Scratch::new("sv-check").expect("create repository");
    sv_check_tools(&root);

    let output = invoke(&root, "sv-check", "ok");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("runs match Rust"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    let output = invoke(&root, "sv-check", "bad-pass");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("did not print PASS"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn sv_check_delegates_all_four_exact_qdf_programs_to_prerequisite_suites() {
    let root = Scratch::new("sv-check-qdf").expect("create repository");
    sv_check_tools(&root);

    let output = invoke(&root, "sv-check", "ok");
    assert!(
        output.status.success(),
        "QDF prerequisite coverage must pass: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("4 QDF programs verified"),
        "QDF runs must not be counted as generic comparisons: {stdout}"
    );
    let cargo = fs::read_to_string(root.root().join("cargo.log")).expect("Cargo invocations");
    assert_eq!(
        cargo
            .lines()
            .filter(|line| line.contains("--test qdf_preloaded"))
            .count(),
        1,
        "the QDF prerequisite suites must run exactly once"
    );
    let model = fs::read_to_string(root.root().join("model.log")).expect("model invocations");
    let simulator =
        fs::read_to_string(root.root().join("simulator.log")).expect("simulator invocations");
    for name in ["qdf_1001", "qdf_1002", "qdf_1003", "qdf_stream"] {
        assert!(
            stdout.contains(name),
            "missing prerequisite report for {name}"
        );
        assert!(
            !model.contains(name) && !simulator.contains(name),
            "{name} must not run without its preload or live feeder"
        );
    }
}

#[test]
fn sv_check_classifies_the_real_usb_stream_image_as_model_only() {
    let root = Scratch::new("sv-check-usb-stream").expect("create repository");
    sv_check_tools(&root);
    root.write(
        "examples/usb_fs_stream_tx.hex",
        include_str!("../../../examples/usb_fs_stream_tx.hex"),
    )
    .expect("actual live-refill image");

    let output = invoke(&root, "sv-check", "ok");
    assert!(
        output.status.success(),
        "model-only prerequisite coverage must pass: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("1 model-only USB stream TX programs verified on the uncached Rust Brick, not compared with cached RTL"),
        "the summary must not claim cached RTL equivalence: {stdout}"
    );
    let cargo = fs::read_to_string(root.root().join("cargo.log")).expect("Cargo invocations");
    assert_eq!(
        cargo
            .lines()
            .filter(|line| line.contains("--test usb_firmware_stream_tx"))
            .count(),
        1,
        "the model-only suite must run exactly once, not be silently skipped"
    );
    let model = fs::read_to_string(root.root().join("model.log")).expect("model invocations");
    assert!(
        !model.contains("usb_fs_stream_tx.hex"),
        "the uncached image cannot use the generic zero-SRAM event model"
    );
    let simulator =
        fs::read_to_string(root.root().join("simulator.log")).expect("simulator invocations");
    assert!(
        !simulator.contains("usb_fs_stream_tx.hex"),
        "the model-only image cannot use cached RTL event comparisons"
    );
}

#[test]
fn sv_check_requires_the_canonical_model_only_image() {
    let root = Scratch::new("sv-check-usb-stream-location").expect("create repository");
    sv_check_tools(&root);
    fs::create_dir_all(root.root().join("programs")).expect("alternate program directory");
    fs::rename(
        root.root().join("examples/usb_fs_stream_tx.hex"),
        root.root().join("programs/usb_fs_stream_tx.hex"),
    )
    .expect("relocate canonical image");
    let output = invoke(&root, "sv-check", "ok");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "a missing canonical model-only image must fail"
    );
    assert!(
        stderr.contains("required model-only USB stream TX example")
            && stderr.contains("examples/usb_fs_stream_tx.hex"),
        "the missing canonical prerequisite must be identified: {stderr}"
    );
}

#[test]
fn sv_check_rejects_model_only_images_without_the_memory_prerequisite() {
    let root = Scratch::new("sv-check-usb-stream-memory").expect("create repository");
    sv_check_tools(&root);
    root.write("examples/usb_fs_stream_tx.hex", "E000\n")
        .expect("non-memory replacement");
    let output = invoke(&root, "sv-check", "ok");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "a renamed NOP cannot inherit model-only classification"
    );
    assert!(
        stderr.contains("usb_fs_stream_tx.hex") && stderr.contains("must use memory"),
        "classification failure must name the image and its prerequisite: {stderr}"
    );
}

#[test]
fn sv_check_does_not_exempt_usb_prefixes_or_near_matching_model_names() {
    let root = Scratch::new("sv-check-usb-prefix").expect("create repository");
    sv_check_tools(&root);
    for name in ["usb_fs_future.hex", "usb_fs_stream_tx_future.hex"] {
        root.write(&format!("examples/{name}"), "F000\n")
            .expect("unregistered memory image");
    }
    let output = invoke(&root, "sv-check", "ok");
    assert!(
        output.status.success(),
        "ordinary memory programs must still be compared: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let model = fs::read_to_string(root.root().join("model.log")).expect("model invocations");
    let simulator =
        fs::read_to_string(root.root().join("simulator.log")).expect("simulator invocations");
    for name in ["usb_fs_future.hex", "usb_fs_stream_tx_future.hex"] {
        let invocations = model
            .lines()
            .filter(|line| line.contains(name))
            .collect::<Vec<_>>();
        assert_eq!(
            invocations.len(),
            4,
            "all four pin patterns must compare {name}"
        );
        assert!(
            invocations.iter().all(|line| line.contains("--events")),
            "unknown {name} must retain memory-event validation"
        );
        assert_eq!(
            simulator.lines().filter(|line| line.contains(name)).count(),
            4,
            "unknown {name} must reach the RTL event bench"
        );
    }
}

#[test]
fn sv_check_propagates_model_only_suite_failures_and_warnings() {
    for (mode, expected) in [
        ("usb-stream-failure", "USB stream packet mismatch"),
        ("usb-stream-warning", "emitted a warning"),
    ] {
        let root = Scratch::new(mode).expect("create repository");
        sv_check_tools(&root);
        let output = invoke(&root, "sv-check", mode);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "the model-only suite must not bypass {mode}"
        );
        assert!(
            stderr.contains(expected),
            "model-only failure must propagate: {stderr}"
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("runs match Rust"),
            "no success summary is allowed after a model-only prerequisite failure"
        );
    }
}

#[test]
fn sv_check_does_not_exempt_other_programs_with_a_qdf_prefix() {
    let root = Scratch::new("sv-check-qdf-prefix").expect("create repository");
    sv_check_tools(&root);
    root.write("examples/qdf_future.hex", "F000\n")
        .expect("additional memory program");

    let output = invoke(&root, "sv-check", "ok");
    assert!(
        output.status.success(),
        "the additional memory program must receive event comparisons: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let model = fs::read_to_string(root.root().join("model.log")).expect("model invocations");
    let invocations = model
        .lines()
        .filter(|line| line.contains("qdf_future.hex"))
        .collect::<Vec<_>>();
    assert_eq!(invocations.len(), 4, "all four input patterns must run");
    assert!(
        invocations.iter().all(|line| line.contains("--events")),
        "an unregistered memory program must not be silently skipped"
    );
}

#[test]
fn sv_check_requires_every_registered_qdf_example() {
    let root = Scratch::new("sv-check-qdf-missing").expect("create repository");
    sv_check_tools(&root);
    fs::rename(
        root.root().join("examples/qdf_1002.hex"),
        root.root().join("examples/qdf_1002.disabled"),
    )
    .expect("hide required example");

    let output = invoke(&root, "sv-check", "ok");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "a missing QDF example must fail");
    assert!(
        stderr.contains("required QDF example") && stderr.contains("qdf_1002.hex"),
        "the missing prerequisite fixture must be named: {stderr}"
    );
}

#[test]
fn sv_check_propagates_prerequisite_test_failures() {
    let root = Scratch::new("sv-check-qdf-failure").expect("create repository");
    sv_check_tools(&root);

    let output = invoke(&root, "sv-check", "qdf-failure");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "a QDF test failure must fail sv-check"
    );
    assert!(stderr.contains("QDF packet mismatch"), "{stderr}");
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("runs match Rust"),
        "sv-check must not report success after prerequisite tests fail"
    );
}

#[test]
fn sv_check_rejects_warnings_from_prerequisite_tests() {
    let root = Scratch::new("sv-check-qdf-warning").expect("create repository");
    sv_check_tools(&root);

    let output = invoke(&root, "sv-check", "qdf-warning");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "QDF warnings must fail sv-check");
    assert!(stderr.contains("emitted a warning"), "{stderr}");
}

#[test]
fn sv_check_logs_the_original_source_of_a_vector_command_failure() {
    let root = Scratch::new("sv-check-command-source").expect("create repository");
    sv_check_tools(&root);

    let output = invoke(&root, "sv-check", "etpu-spawn");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "unlaunchable simulator must fail");
    let logged = stderr
        .lines()
        .find(|line| line.contains("at ACC_W=24: cannot run"))
        .expect("vector failure must name the command");
    let cause = std::io::Error::from_raw_os_error(nix::libc::ELOOP).to_string();
    assert!(logged.contains(&cause), "missing I/O source: {logged}");
}

#[test]
fn hdl_check_rejects_tool_warnings_and_negedge_output() {
    let root = Scratch::new("hdl-check-errors").expect("create repository");
    hdl_tools(&root);
    for (mode, expected) in [
        ("verilator-warning", "emitted a warning"),
        ("veryl-warning", "emitted a warning"),
        ("spade-warning", "emitted a warning"),
        ("negedge", "all state changes must be on posedge clk"),
    ] {
        let output = invoke(&root, "hdl-check", mode);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{mode} unexpectedly passed");
        assert!(stderr.contains(expected), "{mode}: {stderr}");
    }
}

// The mock python3 creates a venv whose pip and ciel log their calls; ciel fetch installs the
// version directory that marks the PDK as present.
fn pdk_tools(root: &Scratch) {
    tool(
        root,
        "python3",
        r#"
        if [ "$TEST_MODE" = venv-fails ]; then exit 23; fi
        test "$1 $2" = "-m venv"
        mkdir -p "$3/bin"
        cat > "$3/bin/python" <<'EOF'
#!/bin/sh
set -eu
echo "pip $*" >> "$XTASK_TEST_ROOT/calls.log"
EOF
        cat > "$3/bin/ciel" <<'EOF'
#!/bin/sh
set -eu
echo "ciel $* PDK_ROOT=$PDK_ROOT" >> "$XTASK_TEST_ROOT/calls.log"
if [ "$TEST_MODE" = ciel-fails ]; then exit 31; fi
if [ "$1" = fetch ]; then mkdir -p "$PDK_ROOT/ciel/ihp-sg13/versions/$6"; fi
EOF
        chmod +x "$3/bin/python" "$3/bin/ciel"
        echo "venv $3" >> "$XTASK_TEST_ROOT/calls.log"
        "#,
    );
}

#[test]
fn tt_precheck_pdk_installs_the_pinned_pdk_once_with_ciel_from_its_own_venv() {
    let root = Scratch::new("tt-pdk").expect("create repository");
    pdk_tools(&root);
    let pin = [("TT_PDK_VERSION", "pin")];
    let output = invoke_with(&root, "tt-precheck pdk", "ok", &pin);
    assert!(
        output.status.success(),
        "the PDK stage should install the PDK: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let base = root.root().display().to_string();
    let pdk = format!(
        "--pdk-root {base}/target/pdk --pdk-family ihp-sg13 pin PDK_ROOT={base}/target/pdk"
    );
    let expected = format!(
        "venv {base}/target/ciel-venv\npip -m pip install -q ciel>=3.2.0,<4\nciel fetch {pdk}\nciel enable {pdk}\n"
    );
    let calls = fs::read_to_string(root.root().join("calls.log")).expect("tool calls");
    assert_eq!(
        calls, expected,
        "ciel should fetch then enable the pinned version"
    );

    let again = invoke_with(&root, "tt-precheck pdk", "ok", &pin);
    assert!(again.status.success(), "an installed PDK should pass");
    let unchanged = fs::read_to_string(root.root().join("calls.log")).expect("tool calls");
    assert_eq!(unchanged, expected, "an installed PDK should run no tool");
}

#[test]
fn tt_precheck_pdk_propagates_venv_and_ciel_failures() {
    for (mode, expected) in [
        ("venv-fails", "exit status: 23"),
        ("ciel-fails", "exit status: 31"),
    ] {
        let root = Scratch::new(&format!("tt-pdk-{mode}")).expect("create repository");
        pdk_tools(&root);
        let output = invoke_with(&root, "tt-precheck pdk", mode, &[("TT_PDK_VERSION", "pin")]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{mode} should fail the PDK stage");
        assert!(
            stderr.contains(expected),
            "{mode} should report {expected}: {stderr}"
        );
    }
}

#[test]
fn tt_precheck_pdk_rejects_a_ciel_venv_without_python() {
    let root = Scratch::new("tt-pdk-bad-venv").expect("create repository");
    pdk_tools(&root);
    fs::create_dir_all(root.root().join("target/ciel-venv")).expect("broken venv");
    let output = invoke_with(&root, "tt-precheck pdk", "ok", &[("TT_PDK_VERSION", "pin")]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "a venv without Python should fail"
    );
    assert!(
        stderr.contains("venv exists without an executable Python"),
        "the error should name the broken venv: {stderr}"
    );
}

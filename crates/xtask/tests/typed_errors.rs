// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
#![cfg(unix)]
// Fixture setup failures and mismatched variants must fail the integration test immediately.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::error::Error as StdError;
use std::fs;
use std::io;
use std::num::ParseIntError;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::Command;

use common::Scratch;
use xtask::{BacktraceError, Error, LintStubError, Task, UsbFsDataError};

fn leaf(error: &Error) -> &Error {
    match error {
        Error::Context { source, .. } => leaf(source),
        other => other,
    }
}

fn cause<'a, T: StdError + 'static>(error: &'a (dyn StdError + 'static)) -> Option<&'a T> {
    let mut current = Some(error);
    while let Some(item) = current {
        if let Some(found) = item.downcast_ref::<T>() {
            return Some(found);
        }
        current = item.source();
    }
    None
}

#[test]
fn missing_assembly_preserves_io_kind_and_path() {
    let root = Scratch::new("typed-missing-assembly").expect("create repository");
    let error = Task::Examples(vec!["missing".into()])
        .run(root.root())
        .expect_err("missing assembly must fail");
    assert!(
        matches!(leaf(&error), Error::Io(_)),
        "expected typed I/O: {error:?}"
    );
    assert_eq!(
        cause::<io::Error>(&error).expect("I/O source").kind(),
        io::ErrorKind::NotFound
    );
    assert!(
        error.to_string().contains("examples/missing.asm"),
        "missing path context: {error}"
    );
}

#[test]
fn assembly_failure_retains_the_assembler_source() {
    let root = Scratch::new("typed-assembly").expect("create repository");
    root.write("examples/bad.asm", "not_an_instruction\n")
        .expect("write invalid assembly");
    let error = Task::Examples(vec!["bad".into()])
        .run(root.root())
        .expect_err("invalid assembly must fail");
    assert!(
        matches!(leaf(&error), Error::Assembly(_)),
        "expected assembly variant: {error:?}"
    );
    assert_eq!(
        cause::<protocol_emulator::asm::AsmError>(&error)
            .expect("assembler source")
            .line,
        1
    );
}

#[test]
fn manifest_parse_failure_retains_the_toml_source() {
    let root = Scratch::new("typed-toml").expect("create repository");
    root.write("crates/bad/Cargo.toml", "[package\n")
        .expect("write invalid TOML");
    let error = xtask::coverage_plan(root.root()).expect_err("invalid manifest must fail");
    assert!(
        matches!(leaf(&error), Error::Toml(_)),
        "expected TOML variant: {error:?}"
    );
    assert!(
        cause::<toml::de::Error>(&error).is_some(),
        "TOML cause must remain downcastable"
    );
}

#[test]
fn missing_manifest_name_is_not_a_parse_error() {
    let root = Scratch::new("typed-manifest-name").expect("create repository");
    root.write("crates/bad/Cargo.toml", "[workspace]\n")
        .expect("write manifest");
    let error = xtask::coverage_plan(root.root()).expect_err("package name is required");
    assert!(
        matches!(leaf(&error), Error::MissingPackageName),
        "expected missing-name variant: {error:?}"
    );
}

#[test]
fn coverage_rejections_expose_the_affected_paths() {
    let root = Scratch::new("typed-coverage").expect("create repository");
    root.write("crates/protocol_emulator/src/cpu.rs", "pub fn run() {}\n")
        .expect("write source");
    let outside = xtask::check_coverage_report(root.root(), "SF:/unrelated.rs\n")
        .expect_err("outside source must fail");
    assert!(
        matches!(outside, Error::CoverageOutside { paths } if paths == ["/unrelated.rs"]),
        "expected outside paths"
    );
    let missing =
        xtask::check_coverage_report(root.root(), "").expect_err("missing source must fail");
    assert!(
        matches!(missing, Error::CoverageMissing { paths } if paths == ["crates/protocol_emulator/src/cpu.rs"]),
        "expected missing paths"
    );
}

#[test]
fn non_utf8_report_path_has_a_typed_error() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;
    let root = OsString::from_vec(b"/invalid-\xff".to_vec());
    let error =
        xtask::coverage_plan(Path::new(&root)).expect_err("non-UTF-8 report path must fail");
    assert!(
        matches!(error, Error::ReportPathEncoding { .. }),
        "expected encoding variant: {error:?}"
    );
}

#[test]
fn invalid_numeric_inputs_retain_parse_int_sources() {
    let root = Scratch::new("typed-numbers").expect("create repository");
    for task in [
        Task::Benchmark("not-a-number".into()),
        Task::SvCheck("not-a-number".into()),
        Task::FpgaLoad(vec!["--view=bad".into()]),
    ] {
        let error = task
            .run(root.root())
            .expect_err("invalid number must fail before running tools");
        assert!(
            matches!(leaf(&error), Error::ParseInt(_)),
            "expected parse variant: {error:?}"
        );
        assert!(
            cause::<ParseIntError>(&error).is_some(),
            "integer parse source must remain downcastable"
        );
    }
}

#[test]
fn invalid_listing_retains_line_context_and_parse_source() {
    let error =
        xtask::diff_traces::has_memory_op("E000\nnot-hex\n").expect_err("invalid word must fail");
    assert!(
        error.to_string().contains("line 2"),
        "line context must be retained"
    );
    assert!(
        cause::<ParseIntError>(&error).is_some(),
        "hex parser cause must be retained"
    );
}

#[test]
fn invalid_task_arguments_use_domain_variants() {
    let root = Scratch::new("typed-arguments").expect("create repository");
    type Rejection = (Task, fn(&Error) -> bool);
    let cases: [Rejection; 9] = [
        (Task::Benchmark("0".into()), |e| {
            matches!(e, Error::PositiveCycles { .. })
        }),
        (Task::SvCheck("0".into()), |e| matches!(e, Error::SvCycles)),
        (Task::Systemc("unknown".into()), |e| {
            matches!(e, Error::SystemcAction { .. })
        }),
        (Task::CompilerMatrix(vec!["unknown".into()]), |e| {
            matches!(e, Error::UnknownMatrixRow { .. })
        }),
        (Task::FpgaLoad(vec![]), |e| {
            matches!(e, Error::MissingProgram)
        }),
        (Task::FpgaLoad(vec!["--unknown".into()]), |e| {
            matches!(e, Error::UnknownLoadOption { .. })
        }),
        (Task::FpgaLoad(vec!["--port".into()]), |e| {
            matches!(e, Error::MissingOptionValue { .. })
        }),
        (Task::FpgaLoad(vec!["--view=16".into()]), |e| {
            matches!(e, Error::ViewRange { value: 16 })
        }),
        (Task::FpgaLoad(vec!["--efpga=4=file".into()]), |e| {
            matches!(e, Error::EfpgaOption { .. })
        }),
    ];
    for (task, expected) in cases {
        let error = task
            .run(root.root())
            .expect_err("invalid task must fail before launching tools");
        assert!(
            expected(&error),
            "unexpected variant for {task:?}: {error:?}"
        );
    }
}

#[test]
fn loader_validation_retains_sizes_and_bit_widths() {
    let root = Scratch::new("typed-loader-validation").expect("create repository");
    root.write("word.hex", "10000\n").expect("write wide word");
    let word = root.root().join("word.hex").display().to_string();
    let error = Task::FpgaLoad(vec![word.clone()])
        .run(root.root())
        .expect_err("wide word must fail");
    assert!(
        matches!(
            error,
            Error::WordRange {
                line: 1,
                bits: 16,
                ..
            }
        ),
        "expected word range variant: {error:?}"
    );
    root.write("word.hex", &"E000\n".repeat(65))
        .expect("write long program");
    let error = Task::FpgaLoad(vec![word])
        .run(root.root())
        .expect_err("long program must fail");
    assert!(
        matches!(
            error,
            Error::ProgramSize {
                words: 65,
                capacity: 64,
                ..
            }
        ),
        "expected program size: {error:?}"
    );
    root.write("config.hex", "00").expect("write short config");
    let error = Task::FpgaLoad(vec![format!(
        "--efpga=0={}",
        root.root().join("config.hex").display()
    )])
    .run(root.root())
    .expect_err("short config must fail");
    assert!(
        matches!(
            error,
            Error::EfpgaSize {
                bytes: 1,
                expected: 22,
                ..
            }
        ),
        "expected config size: {error:?}"
    );
}

#[test]
fn serial_failures_keep_errno_instead_of_stringifying_it() {
    let root = Scratch::new("typed-serial").expect("create repository");
    root.write("program.hex", "E000\n").expect("write program");
    root.write("not-a-tty", "").expect("write regular file");
    for (port, expected) in [
        ("missing", nix::errno::Errno::ENOENT),
        ("not-a-tty", nix::errno::Errno::ENOTTY),
    ] {
        let error = Task::FpgaLoad(vec![
            "--port".into(),
            root.root().join(port).display().to_string(),
            root.root().join("program.hex").display().to_string(),
        ])
        .run(root.root())
        .expect_err("invalid serial port must fail");
        assert!(
            matches!(leaf(&error), Error::Serial(actual) if *actual == expected),
            "expected serial errno: {error:?}"
        );
        assert_eq!(
            cause::<nix::errno::Errno>(&error),
            Some(&expected),
            "errno must remain in the source chain"
        );
    }
}

#[test]
fn nested_task_failures_keep_public_concrete_types() {
    let root = Scratch::new("typed-nested").expect("create repository");
    let usb = Task::UsbFsData(vec![])
        .run(root.root())
        .expect_err("PID required");
    assert!(
        matches!(usb, Error::UsbFs(UsbFsDataError::MissingPid)),
        "expected USB variant: {usb:?}"
    );
    let lint = Task::LintStubs
        .run(root.root())
        .expect_err("template required");
    assert!(
        matches!(lint, Error::LintStubs(LintStubError::CopyTemplate { .. })),
        "expected lint variant: {lint:?}"
    );
    assert_eq!(
        cause::<io::Error>(&lint).expect("nested I/O source").kind(),
        io::ErrorKind::NotFound
    );
    let request = Task::LibreLane(vec![])
        .run(root.root())
        .expect_err("LibreLane arguments required");
    assert!(
        matches!(
            request,
            Error::LibreLaneRequest(librelane_bot::Error::Usage)
        ),
        "expected request variant: {request:?}"
    );
    let run = Task::LibreLane(vec!["missing".into(), "typed-test".into()])
        .run(root.root())
        .expect_err("LibreLane config required");
    assert!(
        matches!(
            run,
            Error::LibreLaneRun(librelane_bot::Error::MissingConfig(_))
        ),
        "expected run variant: {run:?}"
    );
}

#[test]
fn backtrace_missing_sources_are_typed() {
    let root = Scratch::new("typed-backtrace").expect("create repository");
    let error = Task::BuildLibstdcxxBacktrace {
        source: root.root().to_owned(),
        output: root.root().join("out"),
    }
    .run(root.root())
    .expect_err("incomplete GCC tree must fail");
    assert!(
        matches!(error, Error::Backtrace(BacktraceError::MissingSource { ref path, .. }) if path.ends_with("libbacktrace/configure")),
        "expected missing-source variant: {error:?}"
    );
}

fn backtrace_task(root: &Scratch, configure: &str) -> Task {
    root.write("libbacktrace/configure", configure)
        .expect("write configure script");
    fs::set_permissions(
        root.root().join("libbacktrace/configure"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("make configure executable");
    root.write("libstdc++-v3/src/libbacktrace/backtrace-rename.h", "")
        .expect("write rename header");
    root.write("libstdc++-v3/src/c++23/stacktrace.cc", "")
        .expect("write stacktrace source");
    Task::BuildLibstdcxxBacktrace {
        source: root.root().to_owned(),
        output: root.root().join("out"),
    }
}

#[test]
fn backtrace_configure_failure_preserves_status_and_raw_output() {
    let root = Scratch::new("typed-backtrace-configure").expect("create repository");
    let task = backtrace_task(&root, "#!/bin/sh\nprintf '\\377' >&2\nexit 29\n");
    let error = task.run(root.root()).expect_err("configure must fail");
    assert!(
        matches!(
            error,
            Error::Backtrace(BacktraceError::ConfigureFailed { status, ref output })
                if status.code() == Some(29) && output == &[0xff]
        ),
        "expected configure status and original output bytes: {error:?}"
    );
}

#[test]
fn backtrace_spawn_failure_preserves_the_io_source() {
    let root = Scratch::new("typed-backtrace-spawn").expect("create repository");
    let task = backtrace_task(&root, "#!/bin/sh\nexit 0\n");
    fs::set_permissions(
        root.root().join("libbacktrace/configure"),
        fs::Permissions::from_mode(0o644),
    )
    .expect("prevent configure execution");
    let error = task.run(root.root()).expect_err("configure cannot launch");
    assert!(
        matches!(error, Error::Backtrace(BacktraceError::CommandSpawn { .. })),
        "expected typed configure spawn error: {error:?}"
    );
    assert_eq!(
        cause::<io::Error>(&error)
            .expect("configure I/O source")
            .kind(),
        io::ErrorKind::PermissionDenied
    );
}

fn tool(root: &Scratch, name: &str, body: &str) {
    let path = format!("tools/{name}");
    root.write(&path, &format!("#!/bin/sh\n{body}\n"))
        .expect("write fake tool");
    fs::set_permissions(root.root().join(path), fs::Permissions::from_mode(0o755))
        .expect("make fake tool executable");
}

fn isolated(case: &str, body: &str) {
    let root = Scratch::new(&format!("typed-{case}")).expect("create isolated repository");
    root.write("systemc/cli/main.cpp", "")
        .expect("create sources");
    root.write("systemc/tests/unit.cpp", "")
        .expect("create test sources");
    root.write("systemc/include/pe/unit.h", "#pragma once\n")
        .expect("create header");
    root.write("fpga/spi_master_brick.hex", "E000\n")
        .expect("create FPGA listing");
    tool(&root, "formatter", body);
    tool(&root, "compiler", body);
    tool(&root, "cargo", "exit 0");
    tool(&root, "iverilog", body);
    tool(&root, "dune", body);
    fs::create_dir(root.root().join("ocaml")).expect("create OCaml project");
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", "command_error_child", "--nocapture"])
        .env("XTASK_ERROR_CASE", case)
        .env("XTASK_ERROR_ROOT", root.root())
        .env("PATH", root.root().join("tools"))
        .env("CLANG_FORMAT", root.root().join("tools/formatter"))
        .env("COMPILERS", root.root().join("tools/compiler"))
        .output()
        .expect("run isolated public-API test");
    assert!(
        output.status.success(),
        "{case} assertions failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn command_run_failures_retain_exit_status() {
    isolated("run-exit", "exit 17");
}

#[test]
fn command_run_failures_retain_signals() {
    isolated("run-signal", "kill -TERM $$");
}

#[test]
fn command_spawn_failures_retain_io_sources() {
    isolated("run-spawn", "exit 0");
}

#[test]
fn command_capture_failures_retain_exit_status() {
    isolated("capture-exit", "exit 19");
}

#[test]
fn command_capture_warnings_have_a_separate_variant() {
    isolated(
        "capture-warning",
        "printf 'Warning: rejected by lint policy\\n'",
    );
}

#[test]
fn logged_command_failure_preserves_status_and_log_path() {
    isolated("logged-exit", "printf 'tool failed\\n' >&2; exit 31");
}

#[test]
fn logged_command_diagnostic_is_distinct_from_exit_failure() {
    isolated("logged-warning", "printf 'Warning: detected\\n'");
}

#[test]
fn compiler_probe_preserves_invalid_utf8_output() {
    isolated(
        "compiler-utf8",
        "while read -r line; do :; done; printf '\\377'",
    );
}

#[test]
fn compiler_probe_preserves_its_failed_exit_status() {
    isolated(
        "compiler-exit",
        "while read -r line; do :; done; printf 'probe failed' >&2; exit 23",
    );
}

#[test]
fn compiler_probe_preserves_invalid_version_source() {
    isolated(
        "compiler-version",
        "while read -r line; do :; done; printf 'gcc invalid\\n'",
    );
}

#[test]
fn command_error_child() {
    let Some(case) = std::env::var_os("XTASK_ERROR_CASE") else {
        return;
    };
    let root = std::env::var_os("XTASK_ERROR_ROOT").expect("isolated root");
    let root_path = Path::new(&root);
    let task = match case.to_str().expect("case name") {
        "run-spawn" => {
            fs::remove_file(root_path.join("tools/formatter"))
                .expect("remove fake formatter to test spawning");
            Task::Systemc("format".into())
        }
        "run-exit" | "run-signal" => Task::Systemc("format".into()),
        "capture-exit" | "capture-warning" => Task::FpgaTest,
        "logged-exit" | "logged-warning" => Task::TestSpadeMemory,
        _ => Task::Systemc("check-toolchain".into()),
    };
    let error = task
        .run(root_path)
        .expect_err("fake tool must cause a failure");
    match case.to_str().expect("case name") {
        "run-exit" => assert!(
            matches!(error, Error::CommandFailed { status, .. } if status.code() == Some(17)),
            "expected command exit: {error:?}"
        ),
        "run-signal" => assert!(
            matches!(error, Error::CommandFailed { status, .. } if status.signal() == Some(15)),
            "expected signal status: {error:?}"
        ),
        "run-spawn" => {
            assert!(
                matches!(error, Error::CommandSpawn { .. }),
                "expected spawn variant: {error:?}"
            );
            assert_eq!(
                cause::<io::Error>(&error).expect("spawn I/O source").kind(),
                io::ErrorKind::NotFound
            );
        }
        "capture-exit" => assert!(
            matches!(error, Error::CommandFailed { status, .. } if status.code() == Some(19)),
            "expected captured status: {error:?}"
        ),
        "capture-warning" => assert!(
            matches!(error, Error::CommandWarning { .. }),
            "expected warning variant: {error:?}"
        ),
        "logged-exit" => {
            assert!(
                matches!(
                    error,
                    Error::LoggedCommandFailed { status, ref log, .. }
                        if status.code() == Some(31)
                            && *log == root_path.join("target/spade-memory/build.log")
                ),
                "expected logged command status and path: {error:?}"
            );
            assert_eq!(
                fs::read_to_string(root_path.join("target/spade-memory/build.log"))
                    .expect("read command failure log"),
                "tool failed\n"
            );
        }
        "logged-warning" => assert!(
            matches!(
                error,
                Error::ToolDiagnostic { ref log }
                    if *log == root_path.join("target/spade-memory/build.log")
            ),
            "expected diagnostic log path: {error:?}"
        ),
        "compiler-utf8" => assert!(
            cause::<std::string::FromUtf8Error>(&error).is_some(),
            "expected UTF-8 source: {error:?}"
        ),
        "compiler-exit" => assert!(
            matches!(error, Error::CompilerProbe { status, .. } if status.code() == Some(23)),
            "expected compiler status: {error:?}"
        ),
        "compiler-version" => assert!(
            cause::<ParseIntError>(&error).is_some(),
            "expected compiler version parse source: {error:?}"
        ),
        _ => panic!("unknown isolated case"),
    }
}

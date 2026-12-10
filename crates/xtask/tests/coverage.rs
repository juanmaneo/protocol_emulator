// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the coverage scope: the commands that the gate plans, and the report check that rejects
//! a report which names files outside the measured crate or leaves a source out.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;

use common::Scratch;
use xtask::{check_coverage_report, coverage_plan};

/// Returns the lcov record that llvm-cov writes for the file `relative` under `root`.
fn record(root: &Path, relative: &str) -> String {
    format!("SF:{}/{relative}\nend_of_record\n", root.display())
}

/// Writes a covered crate with a module-only `lib.rs` and two sources, and two sibling packages
/// that the plan must leave out of the report. Returns the scratch repository.
fn covered_crate(test: &str) -> Scratch {
    let scratch = Scratch::new(test).expect("scratch");
    scratch
        .write(
            "crates/protocol_emulator/src/lib.rs",
            "pub mod asm;\npub mod cpu;\n",
        )
        .expect("lib.rs");
    scratch
        .write(
            "crates/protocol_emulator/src/asm.rs",
            "pub fn assemble() {}\n",
        )
        .expect("asm.rs");
    scratch
        .write("crates/protocol_emulator/src/cpu.rs", "pub fn step() {}\n")
        .expect("cpu.rs");
    scratch
        .write("crates/etpu/src/lib.rs", "pub fn model() {}\n")
        .expect("etpu");
    scratch
        .write("crates/partitioner/src/lib.rs", "pub fn place() {}\n")
        .expect("partitioner");
    scratch
}

#[test]
fn plan_measures_only_the_covered_package_and_leaves_the_others_out() {
    let scratch = covered_crate("plan-measure");
    let [measure, _] = coverage_plan(scratch.root()).expect("plan");

    let lcov = scratch.root().join("target/coverage/lcov.info");
    assert_eq!(
        measure,
        [
            "llvm-cov",
            "--package",
            "protocol_emulator",
            "--all-targets",
            "--exclude-from-report",
            "etpu",
            "--exclude-from-report",
            "partitioner",
            "--fail-uncovered-lines",
            "0",
            "--fail-uncovered-regions",
            "0",
            "--fail-uncovered-functions",
            "0",
            "--lcov",
            "--output-path",
            lcov.to_str().expect("UTF-8 path"),
        ]
    );
}

#[test]
fn plan_without_sibling_packages_adds_no_exclusion() {
    let scratch = Scratch::new("plan-alone").expect("scratch");
    scratch
        .write("crates/protocol_emulator/src/lib.rs", "pub mod asm;\n")
        .expect("lib.rs");
    let [measure, _] = coverage_plan(scratch.root()).expect("plan");

    assert!(!measure.iter().any(|arg| arg == "--exclude-from-report"));
}

#[test]
fn plan_renders_the_html_report_for_the_covered_package_only() {
    let scratch = covered_crate("plan-report");
    let [_, report] = coverage_plan(scratch.root()).expect("plan");

    assert_eq!(
        report,
        [
            "llvm-cov",
            "report",
            "--package",
            "protocol_emulator",
            "--html",
            "--output-dir",
            "target/coverage",
        ]
    );
}

#[test]
fn report_that_records_every_source_is_accepted() {
    let scratch = covered_crate("report-complete");
    let root = scratch.root();
    let report = [
        record(root, "crates/protocol_emulator/src/asm.rs"),
        record(root, "crates/protocol_emulator/src/cpu.rs"),
    ]
    .concat();

    // lib.rs declares only modules, so llvm-cov writes no record for it and it is not required.
    assert_eq!(check_coverage_report(root, &report).expect("accepted"), 3);
}

#[test]
fn trailing_separator_on_the_root_changes_nothing() {
    let scratch = covered_crate("report-trailing");
    let root = format!("{}/", scratch.root().display());
    let report = [
        record(scratch.root(), "crates/protocol_emulator/src/asm.rs"),
        record(scratch.root(), "crates/protocol_emulator/src/cpu.rs"),
    ]
    .concat();

    assert_eq!(
        check_coverage_report(Path::new(&root), &report).expect("accepted"),
        3
    );
}

#[test]
fn report_that_leaves_a_source_out_is_rejected() {
    let scratch = covered_crate("report-missing");
    let root = scratch.root();
    let report = record(root, "crates/protocol_emulator/src/asm.rs");

    let error = check_coverage_report(root, &report).expect_err("cpu.rs is missing");
    assert!(
        format!("{error:#}")
            .contains("not in the coverage report: crates/protocol_emulator/src/cpu.rs"),
        "{error:#}"
    );
}

#[test]
fn unreadable_source_fails_the_check_with_its_path() {
    let scratch = covered_crate("report-unreadable");
    let root = scratch.root();
    fs::write(
        root.join("crates/protocol_emulator/src/cpu.rs"),
        [0xff, 0xfe],
    )
    .expect("write invalid UTF-8");
    let report = record(root, "crates/protocol_emulator/src/asm.rs");

    let error = check_coverage_report(root, &report).expect_err("cpu.rs cannot be read");
    assert!(format!("{error:#}").contains("cannot read "), "{error:#}");
    assert!(format!("{error:#}").contains("cpu.rs"), "{error:#}");
}

#[test]
fn report_that_names_another_package_is_rejected() {
    let scratch = covered_crate("report-outside");
    let root = scratch.root();
    let report = [
        record(root, "crates/protocol_emulator/src/asm.rs"),
        record(root, "crates/protocol_emulator/src/cpu.rs"),
        record(root, "crates/etpu/src/lib.rs"),
    ]
    .concat();

    let error = check_coverage_report(root, &report).expect_err("etpu is outside");
    assert!(
        format!("{error:#}").contains("outside the covered sources: "),
        "{error:#}"
    );
    assert!(
        format!("{error:#}").contains("crates/etpu/src/lib.rs"),
        "{error:#}"
    );
}

#[test]
fn sibling_directory_with_a_shared_prefix_is_outside_the_scope() {
    let scratch = covered_crate("report-sibling");
    let root = scratch.root();
    let report = record(root, "crates/protocol_emulator/src_old/asm.rs");

    let error = check_coverage_report(root, &report).expect_err("src_old is outside");
    assert!(format!("{error:#}").contains("src_old/asm.rs"), "{error:#}");
}

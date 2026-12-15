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
        .write("crates/etpu/Cargo.toml", "[package]\nname = \"etpu\"\n")
        .expect("etpu manifest");
    scratch
        .write(
            "crates/partitioner/Cargo.toml",
            "[package]\nname = \"partitioner\"\n",
        )
        .expect("partitioner manifest");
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

/// Returns the packages that the measured run leaves out of the report, in plan order.
fn excluded(measure: &[String]) -> Vec<&str> {
    measure
        .windows(2)
        .filter(|pair| pair[0] == "--exclude-from-report")
        .map(|pair| pair[1].as_str())
        .collect()
}

#[test]
fn plan_uses_package_metadata_names_and_ignores_extraneous_directories() {
    let scratch = covered_crate("plan-package-metadata");
    scratch
        .write(
            "crates/hw_marlin/Cargo.toml",
            "[lib]\nname = \"not_the_package\"\n\n[package]\nname = \"renamed_package\" # comment\nversion = \"0.1.0\"\n\n[package.metadata]\nname = \"not_either\"\n",
        )
        .expect("manifest");
    scratch
        .write("crates/scratch/no-package.txt", "not a package\n")
        .expect("extraneous directory");
    scratch
        .write("crates/README.md", "not a directory\n")
        .expect("extraneous file");
    let [measure, _] = coverage_plan(scratch.root()).expect("plan");

    assert_eq!(
        excluded(&measure),
        ["etpu", "partitioner", "renamed_package"],
        "coverage exclusions must name packages, not arbitrary directories or targets"
    );
}

#[test]
fn plan_accepts_literal_toml_package_names() {
    let scratch = covered_crate("plan-literal-name");
    scratch
        .write(
            "crates/renamed/Cargo.toml",
            "[package]\nname = 'actual-name'\n",
        )
        .expect("manifest");
    let [measure, _] = coverage_plan(scratch.root()).expect("plan");
    assert_eq!(
        excluded(&measure),
        ["actual-name", "etpu", "partitioner"],
        "literal TOML strings must identify the package"
    );
}

#[test]
fn plan_rejects_invalid_manifest() {
    let scratch = covered_crate("plan-invalid-toml");
    scratch
        .write(
            "crates/broken/Cargo.toml",
            "[package]\nname = \"broken\"\ninvalid = [\n",
        )
        .expect("manifest");
    let error = coverage_plan(scratch.root()).expect_err("invalid TOML must fail");
    assert!(
        format!("{error:#}").contains("crates/broken/Cargo.toml"),
        "{error:#}"
    );
}

#[test]
fn plan_keeps_the_covered_package_when_its_directory_has_another_name() {
    let scratch = covered_crate("plan-covered-moved");
    scratch
        .write(
            "crates/emulator/Cargo.toml",
            "[package]\nname = \"protocol_emulator\"\n",
        )
        .expect("manifest");
    let [measure, _] = coverage_plan(scratch.root()).expect("plan");

    assert_eq!(excluded(&measure), ["etpu", "partitioner"]);
}

#[test]
fn plan_fails_with_the_path_of_a_manifest_that_names_no_package() {
    let scratch = covered_crate("plan-nameless");
    scratch
        .write("crates/broken/Cargo.toml", "[workspace]\n")
        .expect("manifest");

    let error = coverage_plan(scratch.root()).expect_err("no package name");
    assert!(
        format!("{error:#}").contains("cannot read the package name in ")
            && format!("{error:#}").contains("crates/broken/Cargo.toml"),
        "{error:#}"
    );
}

#[test]
fn plan_fails_when_the_crates_directory_is_missing() {
    let scratch = Scratch::new("plan-no-crates").expect("scratch");

    let error = coverage_plan(scratch.root()).expect_err("no crates directory");
    assert!(format!("{error:#}").contains("cannot read "), "{error:#}");
}

#[test]
fn plan_reports_manifest_read_errors_with_the_manifest_path() {
    let scratch = covered_crate("plan-bad-manifest");
    fs::create_dir_all(scratch.root().join("crates/broken/Cargo.toml")).expect("directory");

    let error = coverage_plan(scratch.root()).expect_err("manifest is unreadable");
    assert!(
        format!("{error:#}").contains("crates/broken/Cargo.toml"),
        "{error:#}"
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

/// Exercises source classification through the real report API, with no special source filename.
fn report_without_source_record(test: &str, source: &str) -> xtask::Result<usize> {
    let scratch = covered_crate(test);
    scratch
        .write("crates/protocol_emulator/src/nested/unrecorded.rs", source)
        .expect("unrecorded source");
    let report = [
        record(scratch.root(), "crates/protocol_emulator/src/asm.rs"),
        record(scratch.root(), "crates/protocol_emulator/src/cpu.rs"),
    ]
    .concat();
    check_coverage_report(scratch.root(), &report)
}

/// Checks the typed rejection, not merely a parser or unrelated I/O failure.
fn assert_source_record_required(test: &str, source: &str) {
    let result = report_without_source_record(test, source);
    assert!(
        matches!(
            &result,
            Err(xtask::Error::CoverageMissing { paths })
                if paths == &["crates/protocol_emulator/src/nested/unrecorded.rs"]
        ),
        "{test}: executable or unexpanded source must need its own record: {result:?}\n{source}"
    );
}

#[test]
fn report_accepts_real_reexports_and_tables_under_an_unrelated_filename() {
    for source in [
        include_str!("../../protocol_emulator/src/qdf.rs"),
        include_str!("../../protocol_emulator/src/usb/superspeed_tables.rs"),
    ] {
        assert_eq!(
            report_without_source_record("report-real-declarations", source)
                .expect("actual non-executable declarations need no LLVM record"),
            4
        );
    }
}

#[test]
fn report_accepts_non_executable_rust_syntax_without_scanning_literal_contents() {
    for source in [
        "",
        "// only comments\n/* outer /* fn hidden() {} */ still a comment */",
        "pub(crate) mod cpu; pub use crate::cpu::{self as model, step};",
        "//! fn and || in documentation are not executable\nmod cpu;\npub use cpu::*;",
        "pub(in crate) const TABLE: [[u16; 2]; 2] = [[0b1010, 0xff], [1, 2]];",
        "const WORDS: [u8; 4] = [0; 4]; const NEGATIVE: i32 = -(1 + 2);",
        "const VALUE: usize = { let mut n = 0; while n < 4 { n += 1; } n };",
        "static VALUE: usize = 2_usize.pow(3);",
        "type Callback = fn() -> usize; const CALLBACK: Callback = crate::callback;",
        "type Callback = unsafe extern \"C\" fn(*const u8) -> usize;",
        "struct Data<'a, T: ?Sized>(&'a T); type Borrowed<'a> = &'a dyn Send;",
        "const VALUE: usize = { let (a, b) = (1, 2); match a { 0 | 1 => b, _ => 0 } };",
        "const VALUE: usize = { let [a, ..] = [1, 2]; if let Some(b) = Some(a) { b } else { 0 } };",
        "struct Data<const N: usize = { 1 + 1 }> { bytes: [u8; N] }",
        "enum Mode { A = { 1 + 1 }, B } union Word { bytes: [u8; 4], value: u32 }",
        "extern crate core; mod nested { pub use core::mem::size_of; const N: usize = 1; }",
        "#[cfg(feature = \"optional\")] mod optional;",
        "#![doc = \"fn hidden() {}\"]\n#[doc = \"|| {}\"] const N: usize = 1;",
        r####"const TEXT: &str = r###"fn hidden() {} /* || */"###;
const BYTE: u8 = b'|'; const CHAR: char = '\''; const QUOTE: &str = "\"fn f(){}";"####,
    ] {
        assert_eq!(
            report_without_source_record("report-declaration-syntax", source)
                .expect("known non-executable syntax must not need a record"),
            4,
            "source: {source}"
        );
    }
}

#[test]
fn report_rejects_functions_hidden_after_or_inside_module_declarations() {
    for source in [
        "pub mod cpu; pub fn missing() {}",
        "mod cpu;\n/* not a declaration-only file */\nfn missing() {}",
        "pub mod nested { pub fn missing() {} }",
        "pub mod nested { mod deeper { pub(crate) fn missing() {} } }",
        "pub use crate::cpu::step; pub fn missing() {}",
        "const TABLE: [u8; 1] = [0]; fn missing() {}",
        "pub const fn missing() -> usize { 1 }",
        "pub async fn missing() {}",
        "unsafe extern \"C\" { fn missing(); }",
        "trait Behaviour { fn missing(&self); }",
        "struct Data; impl Drop for Data { fn drop(&mut self) {} }",
        "pub extern \"C\" fn missing() {}",
        "trait Behaviour { fn missing(&self) {} }",
        "struct Data; impl Data { fn missing(&self) {} }",
    ] {
        assert_source_record_required("report-hidden-functions", source);
    }
}

#[test]
fn report_rejects_closures_and_nested_functions_in_compile_time_items() {
    for source in [
        "const CALLBACK: fn() = || {};",
        "static CALLBACK: fn() -> usize = || 1;",
        "pub mod nested { pub const CALLBACK: fn() = || {}; }",
        "const VALUE: usize = { fn missing() -> usize { 1 } 1 };",
        "static VALUE: usize = { fn missing() {} 1 };",
        "const VALUE: () = { let callback = || {}; };",
        "const VALUE: () = { let future = async {}; };",
        "const CALLBACK: fn() = async || {};",
        "const VALUE: () = { let callback = const || {}; };",
        "const VALUE: () = { let future = async move { 1 }; };",
        "type Callback = Wrapper<{ || {} }>;",
        "const VALUE: usize = const { fn missing() {} 1 };",
        "const VALUE: [u8; { fn missing() {} 1 }] = [0];",
        "type Bytes = [u8; { fn missing() {} 1 }];",
        "struct Data<const N: usize = { fn missing() {} 1 }>;",
        "enum Mode { A = { fn missing() {} 1 } }",
        "const VALUE: () = { struct Data; impl Data { fn missing() {} } };",
        "const VALUE: () = { trait Data { fn missing() {} } };",
    ] {
        assert_source_record_required("report-compile-time-functions", source);
    }
}

#[test]
fn report_requires_records_for_unexpanded_macros_and_code_generating_attributes() {
    for source in [
        "macro_rules! generated { () => { fn missing() {} } }",
        "include!(\"generated.rs\");",
        "const VALUE: usize = generated!();",
        "const VALUE: () = { generated!(); };",
        "type Generated = generated!();",
        "const VALUE: () = { let generated!() = (); };",
        "struct Data { value: generated!() }",
        "struct Data<const N: usize = { generated!() }>;",
        "#[derive(Clone)] struct Data;",
        "#[generate_functions] const VALUE: usize = 1;",
        "struct Data { #[generate_functions] value: usize }",
        "struct Data<#[generate_functions] T>(T);",
        "enum Data { #[generate_functions] Value }",
        "const VALUE: usize = { #[generate_functions] let n = 1; n };",
        "#[cfg(any())] const CALLBACK: fn() = || {};",
        "#[generate_functions] use crate::cpu::step;",
        "#![generate_functions]\nmod cpu;",
        "#[cfg_attr(feature = \"generate\", generate_functions)] mod cpu;",
        "#[coverage(off)] mod cpu;",
        "#[doc = generated!()] const VALUE: usize = 1;",
        "#[cfg(any())] fn missing() {}",
    ] {
        assert_source_record_required("report-opaque-code", source);
    }
}

#[test]
fn report_rejects_malformed_absent_sources_instead_of_assuming_declarations() {
    for source in [
        "pub mod broken {",
        "const VALUE: usize = ;",
        "pub use crate::cpu::{;",
        "/* unterminated comment",
        "const TEXT: &str = r###\"unterminated;",
    ] {
        let error = report_without_source_record("report-invalid-syntax", source)
            .expect_err("unparseable sources must not be exempted");
        assert!(
            format!("{error:#}")
                .contains("cannot parse crates/protocol_emulator/src/nested/unrecorded.rs"),
            "the invalid source path and parse failure must be retained: {error:#}"
        );
        let xtask::Error::Context { source: cause, .. } = &error else {
            panic!("parse errors must retain their typed context: {error:?}");
        };
        let xtask::Error::Io(io_error) = cause.as_ref() else {
            panic!("parse errors must retain their typed cause: {error:?}");
        };
        assert_eq!(io_error.kind(), std::io::ErrorKind::InvalidData);
        assert!(
            io_error.get_ref().expect("parser cause").is::<syn::Error>(),
            "the original parser error must not become text"
        );
    }
}

#[test]
fn report_accepts_recorded_runtime_source_even_beside_unrecorded_declarations() {
    let scratch = covered_crate("report-runtime-with-declarations");
    scratch
        .write(
            "crates/protocol_emulator/src/table.rs",
            "pub const TABLE: [u8; 2] = [1, 2];",
        )
        .expect("compile-time data");
    scratch
        .write(
            "crates/protocol_emulator/src/asm.rs",
            "pub mod nested { pub const CALLBACK: fn() = || {}; }",
        )
        .expect("runtime closure");
    let report = [
        record(scratch.root(), "crates/protocol_emulator/src/asm.rs"),
        record(scratch.root(), "crates/protocol_emulator/src/cpu.rs"),
    ]
    .concat();
    assert_eq!(
        check_coverage_report(scratch.root(), &report)
            .expect("runtime records remain valid alongside unrecorded tables"),
        4
    );
}

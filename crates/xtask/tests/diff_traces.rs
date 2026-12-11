// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Checks the model comparison on a scratch repository. The models are shell scripts that echo the
//! cycle count and pin input they are given, so the tests need no OCaml, Hardcaml or SystemC build.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use common::Scratch;
use xtask::diff_traces::{Comparison, Models, compare, has_memory_op};

/// Writes an executable shell script under the scratch root and returns its path. The body sees the
/// program, the cycle count and the pin input as `$1`, `$2` and `$3`.
fn model(scratch: &Scratch, name: &str, body: &str) -> PathBuf {
    let relative = format!("models/{name}");
    scratch
        .write(&relative, &format!("#!/bin/sh\n{body}\n"))
        .expect("write model");
    let path = scratch.root().join(relative);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("make model executable");
    path
}

/// The body of a model that agrees with the Rust model: it echoes the cycle count and pin input.
const AGREE: &str = r#"echo "rust $2 $3""#;

/// Writes two programs: `a.hex` has no LD or ST, and `b.hex` holds an LD word (0xF000).
fn programs(scratch: &Scratch) {
    scratch
        .write(
            "examples/a.hex",
            "# listing\nC201  # ldi r1, 1\n8000  # jmp 0\n",
        )
        .expect("write a.hex");
    scratch
        .write("examples/b.hex", "F000  # ld\n")
        .expect("write b.hex");
}

/// Returns four models that all agree with the Rust model.
fn agreeing_models(scratch: &Scratch) -> Models {
    Models {
        rust: model(scratch, "rust", AGREE),
        ocaml: model(scratch, "ocaml", AGREE),
        hardcaml: model(scratch, "hardcaml", AGREE),
        systemc: model(scratch, "systemc", AGREE),
    }
}

#[test]
fn memory_group_is_bit_15_with_bits_14_to_12_set() {
    assert!(has_memory_op("F000  # ld r0\n").expect("listing"));
    assert!(has_memory_op("E000\nF800  # st\n").expect("listing"));
    assert!(!has_memory_op("E000  # nop\n7000\n8000\n").expect("listing"));
}

#[test]
fn comments_do_not_count_as_memory_words() {
    assert!(!has_memory_op("# F000 is only a comment\nC201\n").expect("listing"));
}

#[test]
fn a_word_that_is_not_hex_fails_with_its_line() {
    let error = has_memory_op("C201\nZZZZ  # bad\n").expect_err("bad word");
    assert!(
        format!("{error:#}").contains("line 2: bad word"),
        "{error:#}"
    );
}

#[test]
fn agreeing_models_run_every_pin_and_skip_the_memory_program() {
    let scratch = Scratch::new("diff-agree").expect("scratch");
    programs(&scratch);
    let models = agreeing_models(&scratch);

    let comparison = compare(scratch.root(), "200", &models).expect("compare");

    assert_eq!(
        comparison,
        Comparison {
            runs: 4,
            skipped: 1,
            comparisons: 12,
            mismatches: Vec::new(),
        }
    );
}

#[test]
fn stdout_difference_names_the_model_pin_and_line() {
    let scratch = Scratch::new("diff-stdout").expect("scratch");
    programs(&scratch);
    let mut models = agreeing_models(&scratch);
    models.hardcaml = model(
        &scratch,
        "hardcaml-off",
        r#"if [ "$3" = 02 ]; then echo "other $2 $3"; else echo "rust $2 $3"; fi"#,
    );

    let comparison = compare(scratch.root(), "200", &models).expect("compare");

    assert_eq!(
        comparison.mismatches,
        ["MISMATCH: hardcaml vs rust on a.hex pins=02\n  \
             stdout line 1: rust \"rust 200 02\", hardcaml \"other 200 02\""]
    );
}

#[test]
fn stderr_difference_names_the_missing_line() {
    let scratch = Scratch::new("diff-stderr").expect("scratch");
    programs(&scratch);
    let mut models = agreeing_models(&scratch);
    models.ocaml = model(
        &scratch,
        "ocaml-warns",
        r#"echo "rust $2 $3"; if [ "$3" = A5 ]; then echo "warning" >&2; fi"#,
    );

    let comparison = compare(scratch.root(), "200", &models).expect("compare");

    assert_eq!(
        comparison.mismatches,
        ["MISMATCH: ocaml vs rust on a.hex pins=A5\n  \
             stderr line 1: rust (no line), ocaml \"warning\""]
    );
}

#[test]
fn exit_status_difference_is_reported_without_output_detail() {
    let scratch = Scratch::new("diff-status").expect("scratch");
    programs(&scratch);
    let mut models = agreeing_models(&scratch);
    models.systemc = model(
        &scratch,
        "systemc-traps",
        r#"echo "rust $2 $3"; if [ "$3" = FF ]; then exit 1; fi"#,
    );

    let comparison = compare(scratch.root(), "200", &models).expect("compare");

    assert_eq!(
        comparison.mismatches,
        ["MISMATCH: systemc vs rust on a.hex pins=FF\n  exit status: rust 0, systemc 1"]
    );
}

#[test]
fn a_model_that_cannot_run_fails_with_its_path() {
    let scratch = Scratch::new("diff-missing").expect("scratch");
    programs(&scratch);
    let mut models = agreeing_models(&scratch);
    models.hardcaml = scratch.root().join("models/no-such-model");

    let error = compare(scratch.root(), "200", &models).expect_err("missing model");

    assert!(format!("{error:#}").contains("no-such-model"), "{error:#}");
}

#[test]
fn a_cycle_count_that_is_not_a_number_is_rejected() {
    let scratch = Scratch::new("diff-cycles").expect("scratch");
    programs(&scratch);
    let models = agreeing_models(&scratch);

    let error = compare(scratch.root(), "many", &models).expect_err("bad cycles");

    assert!(
        format!("{error:#}").contains("bad cycle count"),
        "{error:#}"
    );
}

#[test]
fn a_bad_program_fails_and_names_its_file() {
    let scratch = Scratch::new("diff-bad-word").expect("scratch");
    programs(&scratch);
    scratch
        .write("examples/c.hex", "ZZZZ  # bad\n")
        .expect("write c.hex");
    let models = agreeing_models(&scratch);

    let error = compare(scratch.root(), "200", &models).expect_err("bad program");

    assert!(format!("{error:#}").contains("c.hex"), "{error:#}");
}

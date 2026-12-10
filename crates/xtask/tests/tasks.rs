// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the tasks that write files against a scratch repository, so the real tree is untouched.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::fs;

use common::Scratch;
use protocol_emulator::isa::IMEM_WORDS;
use xtask::Task;

/// Returns the text of `relative` under the scratch root.
fn read(scratch: &Scratch, relative: &str) -> String {
    fs::read_to_string(scratch.root().join(relative)).expect("read scratch file")
}

/// Says whether `relative` exists under the scratch root.
fn exists(scratch: &Scratch, relative: &str) -> bool {
    scratch.root().join(relative).exists()
}

/// Returns the sorted names of the entries of the directory `relative` under the scratch root.
fn names(scratch: &Scratch, relative: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(scratch.root().join(relative))
        .expect("read scratch directory")
        .map(|entry| {
            entry
                .expect("directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn examples_write_one_listing_per_source_in_name_order() {
    let scratch = Scratch::new("examples-all").expect("scratch");
    scratch
        .write("examples/b.asm", "ldi r1, 1\njmp 0\n")
        .expect("write b");
    scratch
        .write("examples/a.asm", "start: ldi r1, 1 ; load\njmp start\n")
        .expect("write a");

    Task::Examples(Vec::new())
        .run(scratch.root())
        .expect("examples");

    assert_eq!(
        read(&scratch, "examples/a.hex"),
        "# Assembled from examples/a.asm by `cargo xtask examples`. Do not edit.\n\
         C201  # ldi r1, 1\n8000  # jmp start\n"
    );
    assert_eq!(
        read(&scratch, "examples/b.hex"),
        "# Assembled from examples/b.asm by `cargo xtask examples`. Do not edit.\n\
         C201  # ldi r1, 1\n8000  # jmp 0\n"
    );
    assert_eq!(
        names(&scratch, "examples"),
        ["a.asm", "a.hex", "b.asm", "b.hex"]
    );
}

#[test]
fn examples_named_on_the_command_line_assemble_only_those() {
    let scratch = Scratch::new("examples-named").expect("scratch");
    scratch
        .write("examples/a.asm", "ldi r1, 1\n")
        .expect("write a");
    scratch
        .write("examples/b.asm", "ldi r1, 1\n")
        .expect("write b");

    Task::Examples(vec!["b".to_owned()])
        .run(scratch.root())
        .expect("examples b");

    assert!(exists(&scratch, "examples/b.hex"));
    assert!(!exists(&scratch, "examples/a.hex"));
}

#[test]
fn examples_missing_source_names_the_file() {
    let scratch = Scratch::new("examples-missing").expect("scratch");
    let error = Task::Examples(vec!["ghost".to_owned()])
        .run(scratch.root())
        .expect_err("a missing source fails");

    assert!(format!("{error:#}").contains("ghost.asm"), "{error:#}");
}

#[test]
fn examples_assembly_error_names_the_source_and_writes_nothing() {
    let scratch = Scratch::new("examples-bad").expect("scratch");
    scratch
        .write("examples/bad.asm", "frobnicate r1\n")
        .expect("write bad");

    let error = Task::Examples(Vec::new())
        .run(scratch.root())
        .expect_err("a bad instruction fails");

    assert!(format!("{error:#}").contains("bad.asm"), "{error:#}");
    assert!(!exists(&scratch, "examples/bad.hex"));
}

#[test]
fn fpga_writes_a_rom_with_a_case_for_every_word() {
    let scratch = Scratch::new("fpga").expect("scratch");
    scratch
        .write("examples/spi_master.asm", "ldi r1, 1\njmp 0\n")
        .expect("write program");

    Task::Fpga.run(scratch.root()).expect("fpga");

    let module = read(&scratch, "target/fpga/spi_master_rom.sv");
    assert!(module.contains("module spi_master_rom ("), "{module}");
    assert!(module.contains("6'd0: word = 16'hC201;"), "{module}");
    assert_eq!(module.matches("6'd").count(), IMEM_WORDS);
}

#[test]
fn cleanup_deletes_only_bisect_coverage_files_outside_git() {
    let scratch = Scratch::new("cleanup").expect("scratch");
    for path in [
        "target/run/bisect1.coverage",
        "bisect3.coverage",
        ".git/bisect2.coverage",
        "src/bisect.ml",
        "src/mybisect.coverage",
    ] {
        scratch.write(path, "").expect("write fixture");
    }

    Task::Cleanup.run(scratch.root()).expect("cleanup");

    assert!(!exists(&scratch, "target/run/bisect1.coverage"));
    assert!(!exists(&scratch, "bisect3.coverage"));
    assert!(exists(&scratch, ".git/bisect2.coverage"));
    assert!(exists(&scratch, "src/bisect.ml"));
    assert!(exists(&scratch, "src/mybisect.coverage"));
}

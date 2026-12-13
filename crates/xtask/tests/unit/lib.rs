// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn modules_only_file_is_exempt() {
    let lib = "//! Docs.\n\npub mod cpu;\nmod helper;\n";
    assert!(declares_modules_only(lib));
}

#[test]
fn file_with_code_or_nothing_is_not_exempt() {
    assert!(!declares_modules_only("pub mod cpu;\nfn main() {}\n"));
    assert!(!declares_modules_only("// only a comment\n"));
}

#[test]
fn only_bisect_coverage_files_are_cleaned() {
    assert!(is_bisect_coverage("bisect104204574.coverage"));
    assert!(!is_bisect_coverage("bisect.ml"));
    assert!(!is_bisect_coverage("mybisect.coverage"));
    assert!(!is_bisect_coverage("bisect1.coverage.bak"));
}

#[test]
fn hex_listing_pairs_each_word_with_its_statement() {
    let program = assemble("start: ldi r1, 1 ; load\njmp start").expect("assembles");
    assert_eq!(
        hex_listing("demo", &program).expect("listing"),
        "# Assembled from examples/demo.asm by `cargo xtask examples`. Do not edit.\n\
         C201  # ldi r1, 1\n8000  # jmp start\n"
    );
}

#[test]
fn rom_module_pads_the_program_with_nops() {
    let program = assemble("ldi r1, 1\njmp 0").expect("assembles");
    let text = rom_module("demo", &program).expect("module");
    assert!(!text.contains("`timescale"));
    assert!(text.contains("6'd0: word = 16'hC201;"));
    assert!(text.contains("6'd1: word = 16'h8000;"));
    assert!(text.contains("6'd2: word = 16'hE000;"));
    assert_eq!(text.matches("6'd").count(), IMEM_WORDS);
}

#[test]
fn sources_without_a_record_are_listed() {
    let report = "TN:\nSF:/home/dev/project/src/cpu.rs\nDA:1,1\nend_of_record\n";
    let sources = [PathBuf::from("src/cpu.rs"), PathBuf::from("src/isa.rs")];
    assert_eq!(
        files_missing_from(report, &sources),
        [PathBuf::from("src/isa.rs")]
    );
}

#[test]
fn every_source_recorded_means_nothing_missing() {
    let report = "SF:/w/src/cpu.rs\nSF:/w/src/isa.rs\n";
    let sources = [PathBuf::from("src/cpu.rs"), PathBuf::from("src/isa.rs")];
    assert!(files_missing_from(report, &sources).is_empty());
}

#[test]
fn workspace_root_holds_the_workspace_manifest() {
    let root = workspace_root().expect("root");
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("manifest");
    assert!(manifest.contains("[workspace]"));
    assert!(root.join(COVERED_SOURCES).is_dir());
}

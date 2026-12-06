// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Runs the `partitioner` binary on graph files and checks what it writes.

// Test helpers panic on failure. `allow-*-in-tests` in clippy.toml covers only `#[test]` bodies.
#![allow(clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn out_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn run(graph: &Path, out: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_partitioner"))
        .arg(graph)
        .arg(out)
        .output()
        .expect("the partitioner runs")
}

#[test]
fn writes_placement_routes_cost_and_one_listing_per_cpu() {
    let out = out_dir("uart_mac");
    let result = run(&fixture("uart_mac.graph"), &out);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let placement = fs::read_to_string(out.join("placement.txt")).expect("placement");
    assert!(
        placement.contains("uart                 program   tiny CPU 0"),
        "{placement}"
    );
    assert!(
        placement.contains("frame                buffer    North bridge"),
        "{placement}"
    );
    assert!(
        placement.contains("mac                  kernel    eTPU 0"),
        "{placement}"
    );

    let routes = fs::read_to_string(out.join("routes.txt")).expect("routes");
    assert!(
        routes.contains("uart -> frame") && routes.contains("North bridge-tiny CPU 0"),
        "{routes}"
    );

    let cost = fs::read_to_string(out.join("cost.txt")).expect("cost");
    assert!(cost.starts_with("legal placement\n"), "{cost}");

    let listing = fs::read_to_string(out.join("cpu0.hex")).expect("cpu0 listing");
    assert!(
        listing.starts_with("# Assembled from uart by the partitioner."),
        "{listing}"
    );
    assert!(!out.join("cpu1.hex").exists(), "only CPU 0 has a program");
}

#[test]
fn two_pin_programs_fail_with_a_message_and_no_files() {
    let out = out_dir("two_pins");
    let result = run(&fixture("two_pins.graph"), &out);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("task b has no site with room for it"),
        "{stderr}"
    );
    assert!(!out.join("placement.txt").exists());
}

#[test]
fn missing_graph_file_fails_and_names_the_path() {
    let out = out_dir("missing");
    let result = run(&fixture("no_such.graph"), &out);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("no_such.graph"), "{stderr}");
}

#[test]
fn broken_program_names_the_task() {
    let out = out_dir("broken");
    let result = run(&fixture("broken.graph"), &out);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("task broken"), "{stderr}");
}

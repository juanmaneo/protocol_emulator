// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// Tests assert with `expect`, which names the step that should have succeeded.
#![allow(clippy::expect_used)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use librelane_bot::{Error, Request, Result};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let root = std::env::temp_dir().join(format!(
                "librelane-bot-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&root) {
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                result => result.expect("create fixture"),
            }
            let fixture = Self(root);
            fs::create_dir_all(fixture.0.join("scripts/librelane")).expect("config directory");
            fs::create_dir_all(fixture.0.join("target/pdk/ihp-sg13cmos5l")).expect("PDK directory");
            fs::write(fixture.0.join("scripts/librelane/design.json"), "{}").expect("config");
            return fixture;
        }
    }

    fn run(&self, args: &[&str]) -> Result<()> {
        let args = args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Request::parse(&args)?.run(&self.0)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Best-effort cleanup: a leftover temp directory must not hide the test's own result.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn dry_run_leaves_no_writable_artifacts() {
    let fixture = Fixture::new();
    fixture
        .run(&[
            "--dry-run",
            "design.json",
            "day-1",
            "--to",
            "Yosys.Synthesis",
        ])
        .expect("plan run");
    assert!(!fixture.0.join("scripts/librelane/runs").exists());
    assert!(!fixture.0.join("target/librelane").exists());
    assert!(!fixture.0.join("target/tmp").exists());
}

#[test]
fn rejects_an_existing_tag_even_if_it_is_a_broken_symlink() {
    let fixture = Fixture::new();
    let runs = fixture.0.join("target/librelane/runs");
    fs::create_dir_all(&runs).expect("runs directory");
    symlink("missing", runs.join("occupied")).expect("existing tag");
    let error = fixture
        .run(&["--dry-run", "design", "occupied"])
        .expect_err("duplicate tag");
    assert!(
        matches!(error, Error::RunTagExists(_)),
        "a broken symlink at the tag must count as an existing run, got {error}"
    );
}

#[test]
fn rejects_path_components_and_managed_flags() {
    for args in [
        ["../design", "tag", "--help"],
        ["design", "../run", "--help"],
        ["design", "tag", "--overwrite"],
        ["design", "tag", "--run-tag=other"],
        ["design", "tag", "--design-dir=elsewhere"],
    ] {
        let args = args.map(str::to_owned);
        let error = Request::parse(&args).expect_err("reserved argument must be rejected");
        assert!(
            matches!(
                error,
                Error::InvalidName { .. } | Error::ManagedOption { .. }
            ),
            "{args:?} must fail validation, got {error}"
        );
    }
}

#[test]
fn refuses_to_write_runs_to_a_real_directory_in_the_source_tree() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.0.join("scripts/librelane/runs")).expect("conflicting directory");
    let error = fixture
        .run(&["design", "tag"])
        .expect_err("conflicting run destination");
    assert!(
        matches!(error, Error::InvalidRunsLink { .. }),
        "a real runs directory must be rejected, got {error}"
    );
}

// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Result, ensure};

use crate::tools::{Scratch, capture, run};

const EXPECT: &[&str] = &[
    "--expect=src/",
    "--expect=bin/",
    "--expect=hardcaml/src/",
    "--expect=hardcaml/bin/",
    "--do-not-expect=hardcaml/src/ports.ml",
];

pub(crate) fn check(root: &Path) -> Result<()> {
    let project = root.join("ocaml");
    let build = root.join("target/ocaml-coverage");
    let scratch = Scratch::new(root, "coverage-ocaml")?;
    let mut dune = Command::new("dune");
    dune.current_dir(&project)
        .env("DUNE_BUILD_DIR", &build)
        .env("DUNE_CACHE", "disabled");
    run(dune.arg("clean"))?;
    run(Command::new("dune")
        .current_dir(&project)
        .env("DUNE_BUILD_DIR", &build)
        .env("DUNE_CACHE", "disabled")
        .env("BISECT_ENABLE", "yes")
        .args(["test", "--force"]))?;
    let report = |action: &str| {
        let mut cmd = Command::new("bisect-ppx-report");
        cmd.current_dir(&project)
            .env("DUNE_BUILD_DIR", &build)
            .env("DUNE_CACHE", "disabled")
            .arg(action)
            .arg("--coverage-path")
            .arg(build.join("default"))
            .args(EXPECT);
        cmd
    };
    let output = capture(report("summary").arg("--per-file"))?;
    let summary = String::from_utf8(output.stdout)?;
    print!("{summary}");
    let rows: Vec<_> = summary.lines().filter(|line| line.contains('%')).collect();
    ensure!(
        rows.len() >= 2
            && rows
                .iter()
                .all(|row| row.split_whitespace().next() == Some("100.00")),
        "OCaml coverage below 100%"
    );

    let html = scratch.path().join("html");
    run(report("html").args(["--source-path", ".", "-o"]).arg(&html))?;
    ensure!(
        !zero_counts(&html)?,
        "OCaml coverage: points with a zero count"
    );
    println!("OCaml coverage: 100% of files, lines and branches");
    Ok(())
}

fn zero_counts(dir: &Path) -> Result<bool> {
    let mut found = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            found |= zero_counts(&path)?;
        } else if path.extension().is_some_and(|ext| ext == "html") {
            for (index, line) in fs::read_to_string(&path)?.lines().enumerate() {
                if line.contains("data-count=\"0\"") {
                    eprintln!("{}:{}: {line}", path.display(), index + 1);
                    found = true;
                }
            }
        }
    }
    Ok(found)
}

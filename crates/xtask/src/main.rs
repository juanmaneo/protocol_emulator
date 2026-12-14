// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Parses the command line of `cargo xtask` and runs the task that it names. The tasks live in
//! the library, so the tests can run them without a process.

use std::env;
use std::process::ExitCode;

use xtask::{Task, USAGE, workspace_root};

/// Runs the task that the arguments name. An unknown task prints the usage and fails, and an
/// error prints its full context chain, so the outermost message and the cause both reach the user.
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(task) = Task::parse(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    match workspace_root().and_then(|root| task.run(root)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let report = anyhow::Error::new(error);
            let mut messages: Vec<_> = report.chain().map(ToString::to_string).collect();
            // Typed wrapper variants can display the same message as their concrete cause.
            messages.dedup();
            eprintln!("xtask: {}", messages.join(": "));
            ExitCode::FAILURE
        }
    }
}

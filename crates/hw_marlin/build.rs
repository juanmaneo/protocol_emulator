// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::process::{Command, ExitStatus};

use thiserror::Error;

const VERILATOR_COMMIT: &str = "bbb60a403932a9f695cb6ff001ceb73de6ad9234";
const VERILATOR_VERSION: &str = "5.054";
const FLEX_COMMIT: &str = "ab49343b08c933e32de8de78132649f9560a3727";

/// Holds the failures of the build script. Each variant names the step that failed and keeps the
/// I/O error that caused it.
#[derive(Debug, Error)]
enum BuildError {
    #[error("{action}: could not start process")]
    Spawn {
        action: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("{action}: process exited with {status}")]
    Failed {
        action: &'static str,
        status: ExitStatus,
    },
    #[error("Cargo did not set OUT_DIR")]
    MissingOutDir,
    #[error("{action}")]
    Io {
        action: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("checking the installed Verilator version")]
    VersionProbe(#[source] io::Error),
    #[error("installed Verilator --version exited with {0}")]
    VersionStatus(ExitStatus),
    #[error("expected Verilator {VERILATOR_VERSION}, got {0}")]
    VersionMismatch(String),
    #[error("checking sccache availability")]
    SccacheProbe(#[source] io::Error),
    #[error("sccache --version exited with {0}")]
    SccacheStatus(ExitStatus),
}

fn main() -> Result<(), BuildError> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PATH");

    let compiler_cache = compiler_cache()?;
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or(BuildError::MissingOutDir)?);
    let archive = out_dir.join(format!("verilator-{VERILATOR_COMMIT}.tar.gz"));
    let source = out_dir.join("verilator-source");
    let prefix = out_dir.join("verilator-install");
    create_dir(&source, "creating Verilator source directory")?;
    create_dir(&prefix, "creating Verilator install directory")?;

    let url = format!("https://github.com/verilator/verilator/archive/{VERILATOR_COMMIT}.tar.gz");
    run(
        Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--output",
            ])
            .arg(&archive)
            .arg(url),
        "downloading the pinned Verilator source",
    )?;
    run(
        Command::new("tar")
            .args(["--extract", "--gzip", "--file"])
            .arg(&archive)
            .arg("--directory")
            .arg(&source)
            .arg("--strip-components=1"),
        "extracting the pinned Verilator source",
    )?;
    create_dir(
        &source.join("include"),
        "creating Verilator include directory",
    )?;
    let lexer_header = source.join("include/FlexLexer.h");
    let lexer_url =
        format!("https://raw.githubusercontent.com/westes/flex/{FLEX_COMMIT}/src/FlexLexer.h");
    run(
        Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--output",
            ])
            .arg(lexer_header)
            .arg(lexer_url),
        "downloading the pinned Flex C++ lexer header",
    )?;
    run(
        Command::new("autoconf").current_dir(&source),
        "generating the Verilator configure script",
    )?;
    let mut configure = Command::new(source.join("configure"));
    configure
        .arg(format!("--prefix={}", prefix.display()))
        .current_dir(&source)
        .env("OBJCACHE", compiler_cache);
    run(&mut configure, "configuring Verilator")?;
    run(
        Command::new("make")
            .args(["-j2", "VL_INST_MAN_FILES="])
            .current_dir(&source),
        "building Verilator",
    )?;
    run(
        Command::new("make")
            .args(["VL_INST_MAN_FILES=", "install"])
            .current_dir(&source),
        "installing Verilator",
    )?;

    let executable = prefix.join("bin/verilator");
    let version = Command::new(&executable)
        .arg("--version")
        .output()
        .map_err(BuildError::VersionProbe)?;
    if !version.status.success() {
        return Err(BuildError::VersionStatus(version.status));
    }
    let version_stdout = String::from_utf8_lossy(&version.stdout);
    if !version_stdout.contains(&format!("Verilator {VERILATOR_VERSION}")) {
        return Err(BuildError::VersionMismatch(version_stdout.into_owned()));
    }

    println!(
        "cargo:rustc-env=MARLIN_VERILATOR_EXECUTABLE={}",
        executable.display()
    );
    Ok(())
}

/// Creates `path` and its parents. Only the step that failed is named, so the error says what to fix.
fn create_dir(path: &std::path::Path, action: &'static str) -> Result<(), BuildError> {
    fs::create_dir_all(path).map_err(|source| BuildError::Io { action, source })
}

/// Returns the compiler cache to use for Verilator's object files. A missing sccache is not an
/// error: the build falls back to direct compilation, and says so in the build log.
fn compiler_cache() -> Result<&'static str, BuildError> {
    let output = match Command::new("sccache").arg("--version").output() {
        Ok(output) => output,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::PermissionDenied
            ) =>
        {
            println!(
                "cargo:warning=sccache is unavailable ({error}); building Verilator without a compiler cache"
            );
            return Ok("env");
        }
        Err(error) => return Err(BuildError::SccacheProbe(error)),
    };
    if !output.status.success() {
        return Err(BuildError::SccacheStatus(output.status));
    }
    Ok("sccache")
}

/// Runs `command` and fails with the step's name if it cannot start or exits non-zero.
fn run(command: &mut Command, action: &'static str) -> Result<(), BuildError> {
    let status = command
        .status()
        .map_err(|source| BuildError::Spawn { action, source })?;
    if !status.success() {
        return Err(BuildError::Failed { action, status });
    }
    Ok(())
}

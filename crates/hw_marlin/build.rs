// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, bail};

const VERILATOR_COMMIT: &str = "bbb60a403932a9f695cb6ff001ceb73de6ad9234";
const VERILATOR_VERSION: &str = "5.054";
const FLEX_COMMIT: &str = "ab49343b08c933e32de8de78132649f9560a3727";

fn main() -> anyhow::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PATH");

    let compiler_cache = compiler_cache()?;
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").context("Cargo did not set OUT_DIR")?);
    let archive = out_dir.join(format!("verilator-{VERILATOR_COMMIT}.tar.gz"));
    let source = out_dir.join("verilator-source");
    let prefix = out_dir.join("verilator-install");
    fs::create_dir_all(&source).context("creating Verilator source directory")?;
    fs::create_dir_all(&prefix).context("creating Verilator install directory")?;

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
    fs::create_dir_all(source.join("include")).context("creating Verilator include directory")?;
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
        .context("checking the installed Verilator version")?;
    if !version.status.success() {
        bail!(
            "installed Verilator --version exited with {}",
            version.status
        );
    }
    let version_stdout = String::from_utf8_lossy(&version.stdout);
    if !version_stdout.contains(&format!("Verilator {VERILATOR_VERSION}")) {
        bail!("expected Verilator {VERILATOR_VERSION}, got {version_stdout}");
    }

    println!(
        "cargo:rustc-env=MARLIN_VERILATOR_EXECUTABLE={}",
        executable.display()
    );
    Ok(())
}

fn compiler_cache() -> anyhow::Result<&'static str> {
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
        Err(error) => return Err(error).context("checking sccache availability"),
    };
    if !output.status.success() {
        bail!("sccache --version exited with {}", output.status);
    }
    Ok("sccache")
}

fn run(command: &mut Command, action: &str) -> anyhow::Result<()> {
    let status = command
        .status()
        .with_context(|| format!("{action}: could not start process"))?;
    if !status.success() {
        bail!("{action}: process exited with {status}");
    }
    Ok(())
}

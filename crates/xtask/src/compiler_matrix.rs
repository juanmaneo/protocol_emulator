// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::tools::{Scratch, capture, run};

const DEV: &str = "protocol-emulator-dev";
const ROWS: &[(&str, &str, &str, &str)] = &[
    ("dev-gcc14", DEV, "g++", ""),
    ("dev-clang19", DEV, "clang++", ""),
    ("clang17", DEV, "clang++-17", "clang-17"),
    ("clang18", DEV, "clang++-18", "clang-18"),
    ("gcc13", "gcc:13", "g++", ""),
    ("gcc14", "gcc:14", "g++", ""),
    ("gcc15", "gcc:15", "g++", ""),
    ("gcc16", "gcc:16", "g++", ""),
];

fn container(engine: &OsStr) -> Command {
    let mut command = Command::new(engine);
    command.args(["run", "--rm"]);
    command
}

fn mount(command: &mut Command, source: &Path, destination: &str) {
    let mut value = source.as_os_str().to_owned();
    value.push(":");
    value.push(destination);
    command.arg("-v").arg(value);
}

fn user() -> Result<String> {
    let mut ids = Vec::new();
    for flag in ["-u", "-g"] {
        let output = capture(Command::new("id").arg(flag))?;
        ids.push(String::from_utf8(output.stdout)?.trim().parse::<u32>()?);
    }
    Ok(format!("{}:{}", ids[0], ids[1]))
}

fn systemc(engine: &OsStr, out: &Path, user: &str) -> Result<PathBuf> {
    let target = out.join("systemc-install");
    if !target.is_dir() {
        let scratch = Scratch::new(out, "systemc")?;
        let mut command = container(engine);
        command.args(["--user", user]);
        mount(&mut command, scratch.path(), "/out");
        run(command.args([DEV, "cp", "-R", "/opt/systemc", "/out/systemc"]))?;
        fs::rename(scratch.path().join("systemc"), &target)?;
    }
    Ok(target)
}

fn gcc_version(engine: &OsStr, image: &str, cxx: &str) -> Result<(String, u32)> {
    let output = capture(container(engine).args([image, cxx, "-dumpfullversion"]))?;
    let version = String::from_utf8(output.stdout)?.trim().to_owned();
    let mut parts = version.split('.');
    let major = parts.next().context("missing GCC version")?.parse()?;
    ensure!(
        parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
        "invalid GCC version: {version}"
    );
    Ok((version, major))
}

fn archive(
    engine: &OsStr,
    root: &Path,
    out: &Path,
    image: &str,
    user: &str,
    version: &str,
) -> Result<PathBuf> {
    let directory = out.join(format!("libbacktrace-{version}"));
    let name = "libstdc++_libbacktrace.a";
    let target = directory.join(name);
    if target.is_file() {
        return Ok(target);
    }
    let scratch = Scratch::new(root, "backtrace")?;
    let tarball = out.join(format!("gcc-{version}.tar.xz"));
    if !tarball.is_file() {
        let partial = scratch.path().join("gcc.tar.xz");
        run(Command::new("curl")
            .args(["--proto", "=https", "--tlsv1.2", "-fsSL", "-o"])
            .arg(&partial)
            .arg(format!(
                "https://ftp.gnu.org/gnu/gcc/gcc-{version}/gcc-{version}.tar.xz"
            )))?;
        fs::rename(partial, &tarball)?;
    }
    let mut compile = container(engine);
    compile.args(["--user", user, "-e", "RUSTUP_HOME=/home/dev/.rustup"]);
    compile.args(["--entrypoint", "/home/dev/.cargo/bin/rustc"]);
    mount(&mut compile, &root.join("crates/xtask"), "/xtask:ro");
    mount(&mut compile, scratch.path(), "/helper");
    run(compile.args([
        DEV,
        "--edition=2021",
        "--target",
        "x86_64-unknown-linux-musl",
        "/xtask/bootstrap/backtrace.rs",
        "-o",
        "/helper/build-backtrace",
    ]))?;

    fs::create_dir_all(&directory)?;
    let mut build = container(engine);
    build.args(["--user", user]);
    mount(&mut build, &tarball, "/src/gcc.tar.xz:ro");
    mount(&mut build, scratch.path(), "/helper:ro");
    mount(&mut build, &directory, "/out");
    run(build.args([
        image,
        "sh",
        "-c",
        "tar -xJf /src/gcc.tar.xz -C /tmp && exec /helper/build-backtrace \"$1\" /out",
        "sh",
        &format!("/tmp/gcc-{version}"),
    ]))?;
    Ok(target)
}

fn field<'a>(result: &'a str, field: &str) -> &'a str {
    result
        .split_whitespace()
        .filter_map(|word| word.split_once('='))
        .find_map(|(key, value)| (field == key).then_some(value))
        .unwrap_or("missing")
}

fn verdict(result: &str, success: bool) -> (&str, [&str; 3]) {
    let fields = [
        field(result, "gate"),
        field(result, "built"),
        field(result, "tested"),
    ];
    let verdict = match (success, fields) {
        (true, ["pass", "pass", "pass"]) => "accepted",
        (true, ["fail", "fail", "fail"]) => "rejected",
        (_, ["missing", "missing", "missing"]) | (false, _) => "no-result",
        _ => "DISAGREE",
    };
    (verdict, fields)
}

pub(crate) fn matrix(root: &Path, selected: &[String]) -> Result<()> {
    for name in selected {
        ensure!(
            ROWS.iter().any(|row| row.0 == name),
            "unknown compiler matrix row {name:?}"
        );
    }
    let engine = env::var_os("CONTAINER_ENGINE")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "docker".into());
    capture(Command::new(&engine).args(["image", "inspect", DEV]))
        .context("build the protocol-emulator-dev image first (see the README)")?;
    let out = root.join("target/compiler-matrix");
    fs::create_dir_all(&out)?;
    let binary = env::current_exe()?;

    let mut failed = false;
    for &(name, image, cxx, prep) in ROWS {
        if !selected.is_empty() && !selected.iter().any(|row| row == name) {
            continue;
        }
        let mut command = container(&engine);
        command.args(["--user", "root"]);
        mount(&mut command, root, "/work:ro");
        mount(&mut command, &binary, "/xtask:ro");
        if image.starts_with("gcc:") {
            let user = user()?;
            let systemc = systemc(&engine, &out, &user)?;
            let (version, major) = gcc_version(&engine, image, cxx)?;
            mount(&mut command, &systemc, "/opt/systemc:ro");
            command.args(["-e", "SYSTEMC_HOME=/opt/systemc"]);
            if major >= 14 {
                let archive = archive(&engine, root, &out, image, &user, &version)?;
                mount(
                    &mut command,
                    &archive,
                    "/usr/local/lib/libstdc++_libbacktrace.a:ro",
                );
            }
        }
        let log = out.join(format!("{name}.log"));
        let file = fs::File::create(&log)?;
        command.args([image, "/xtask", "compiler-matrix-row", name, cxx, prep]);
        let status = command
            .stdout(file.try_clone()?)
            .stderr(file)
            .status()
            .with_context(|| format!("run {name} (log: {})", log.display()))?;
        let text = String::from_utf8_lossy(&fs::read(&log)?).into_owned();
        let result = text
            .lines()
            .filter_map(|line| line.strip_prefix("matrix-result "))
            .next_back()
            .unwrap_or_default();
        let compiler = text
            .lines()
            .filter_map(|line| line.strip_prefix("matrix-compiler: "))
            .next_back()
            .unwrap_or_default();
        let (verdict, [gate, built, tested]) = verdict(result, status.success());
        println!(
            "{name:<10} {compiler:<40} {verdict:<10} gate={gate} built={built} tested={tested}"
        );
        failed |= !matches!(verdict, "accepted" | "rejected");
    }
    ensure!(
        !failed,
        "compiler matrix failed; see logs in {}",
        out.display()
    );
    Ok(())
}

pub(crate) fn row(name: &str, cxx: &str, prep: &str) -> Result<()> {
    ensure!(
        ROWS.iter()
            .any(|row| row.0 == name && row.2 == cxx && row.3 == prep),
        "invalid compiler matrix row"
    );
    if !prep.is_empty() {
        capture(Command::new("apt-get").args(["update", "-qq"]))?;
        capture(Command::new("apt-get").args([
            "install",
            "-y",
            "-qq",
            "--no-install-recommends",
            prep,
        ]))?;
    }
    let version = capture(Command::new(cxx).arg("--version"))?;
    println!(
        "matrix-compiler: {}",
        String::from_utf8_lossy(&version.stdout)
            .lines()
            .next()
            .unwrap_or_default()
    );
    let build = format!("/tmp/build/{name}");
    let make = |targets: &[OsString]| -> Result<&str> {
        let status = Command::new("make")
            .args(["-C", "/work/systemc"])
            .arg(format!("CXX={cxx}"))
            .arg(format!("COMPILERS={cxx}"))
            .arg(format!("BUILD={build}"))
            .args(targets)
            .status()
            .context("run SystemC make")?;
        Ok(if status.success() { "pass" } else { "fail" })
    };
    let gate = make(&["check-toolchain".into()])?;
    let built =
        make(&["pe_cli", "pe_tests", "pe_unit"].map(|target| format!("{build}/{target}").into()))?;
    let tested = make(&["test".into()])?;
    println!("matrix-result gate={gate} built={built} tested={tested}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::verdict;

    #[test]
    fn classifies_matrix_agreement() {
        for (result, status, expected) in [
            ("gate=pass built=pass tested=pass", true, "accepted"),
            ("gate=fail built=fail tested=fail", true, "rejected"),
            ("gate=fail built=pass tested=fail", true, "DISAGREE"),
            ("gate=pass built=pass tested=pass", false, "no-result"),
            ("", true, "no-result"),
        ] {
            assert_eq!(verdict(result, status).0, expected);
        }
    }
}

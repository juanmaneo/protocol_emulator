// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

//! Uses only std so the development image can bootstrap this without building the workspace.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

struct BuildDir(PathBuf);

impl Drop for BuildDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl BuildDir {
    fn new(parent: &Path) -> io::Result<Self> {
        let parent = parent.canonicalize()?;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        for id in 0.. {
            let path = parent.join(format!("xtask-backtrace-{}-{id}", std::process::id()));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("no available build directory"))
    }
}

fn checked(command: &mut Command) -> io::Result<()> {
    let status = command
        .status()
        .map_err(|error| io::Error::other(format!("cannot run {command:?}: {error}")))?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "{command:?} failed with {status}"
        )));
    }
    Ok(())
}

pub(crate) fn build(source: &Path, output: &Path) -> io::Result<()> {
    let source = source.canonicalize()?;
    let lib = source.join("libbacktrace");
    let configure = lib.join("configure");
    let rename = source.join("libstdc++-v3/src/libbacktrace/backtrace-rename.h");
    let stacktrace = source.join("libstdc++-v3/src/c++23/stacktrace.cc");
    for file in [&configure, &rename, &stacktrace] {
        if !file.is_file() {
            return Err(io::Error::other(format!(
                "missing {}: is {} the GCC source root?",
                file.display(),
                source.display()
            )));
        }
    }
    fs::create_dir_all(output)?;
    let output = output.canonicalize()?;
    let cc = env::var_os("CC")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "gcc".into());
    let cxx = env::var_os("CXX")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "g++".into());
    let work = BuildDir::new(&env::temp_dir())?;
    let dir = &work.0;
    let result = Command::new(&configure)
        .current_dir(dir)
        .env("CC", &cc)
        .arg("--with-pic")
        .output()?;
    if !result.status.success() {
        let text = [result.stdout, result.stderr].concat();
        let text = String::from_utf8_lossy(&text);
        let tail = text.lines().rev().take(30).collect::<Vec<_>>();
        return Err(io::Error::other(format!(
            "libbacktrace configure failed with {}:\n{}",
            result.status,
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        )));
    }
    let makefile = fs::read_to_string(dir.join("Makefile"))?;
    for setting in [
        "FORMAT_FILE = elf.lo",
        "VIEW_FILE = mmapio.lo",
        "ALLOC_FILE = mmap.lo",
        "BACKTRACE_SUPPORTED = 1",
    ] {
        if !makefile.lines().any(|line| line == setting) {
            return Err(io::Error::other(format!(
                "configure chose another libbacktrace build: expected {setting:?}"
            )));
        }
    }
    // Force the libstdc++ symbol prefix so this archive can coexist with a system libbacktrace.
    let mut objects = Vec::new();
    for name in [
        "atomic",
        "backtrace",
        "dwarf",
        "elf",
        "fileline",
        "mmap",
        "mmapio",
        "posix",
        "print",
        "simple",
        "sort",
        "state",
    ] {
        let object = format!("{name}.o");
        checked(
            Command::new(&cc)
                .current_dir(dir)
                .args([
                    "-g",
                    "-O2",
                    "-fPIC",
                    "-funwind-tables",
                    "-DHAVE_CONFIG_H",
                    "-include",
                ])
                .arg(&rename)
                .arg("-I.")
                .arg("-I")
                .arg(&lib)
                .arg("-I")
                .arg(source.join("include"))
                .arg("-c")
                .arg(lib.join(format!("{name}.c")))
                .arg("-o")
                .arg(&object),
        )?;
        objects.push(object);
    }
    checked(
        Command::new(cxx)
            .current_dir(dir)
            .args(["-std=gnu++23", "-O2", "-fPIC", "-c"])
            .arg(stacktrace)
            .args(["-o", "stacktrace.o"]),
    )?;
    let archive = "libstdc++_libbacktrace.a";
    checked(
        Command::new("ar")
            .current_dir(dir)
            .args(["rcs", archive])
            .args(objects)
            .arg("stacktrace.o"),
    )?;
    // Stage on the destination filesystem so a failed copy cannot leave a partial archive.
    let staging = BuildDir::new(&output)?;
    let staged = staging.0.join(archive);
    fs::copy(dir.join(archive), &staged)?;
    fs::rename(staged, output.join(archive))?;
    Ok(())
}

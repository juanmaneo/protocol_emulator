// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

//! Uses only std so the development image can bootstrap this without building the workspace.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Archive builder failures. This module is also compiled directly by `rustc`, without dependencies.
#[derive(Debug)]
#[non_exhaustive]
pub enum BuildError {
    /// A filesystem operation failed.
    Io(io::Error),
    /// No unused temporary directory name was available.
    NoBuildDirectory,
    /// A tool could not be launched.
    CommandSpawn { command: String, source: io::Error },
    /// A tool exited unsuccessfully.
    CommandFailed { command: String, status: ExitStatus },
    /// The GCC source tree is incomplete.
    MissingSource { path: PathBuf, root: PathBuf },
    /// Configure exited unsuccessfully; its final output is retained.
    ConfigureFailed { status: ExitStatus, output: Vec<u8> },
    /// Configure selected an unsupported archive layout.
    ConfigureSetting { setting: &'static str },
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(source) => source.fmt(f),
            Self::NoBuildDirectory => f.write_str("no available build directory"),
            Self::CommandSpawn { command, .. } => write!(f, "cannot run {command}"),
            Self::CommandFailed { command, status } => write!(f, "{command} failed with {status}"),
            Self::MissingSource { path, root } => write!(
                f,
                "missing {}: is {} the GCC source root?",
                path.display(),
                root.display()
            ),
            Self::ConfigureFailed { status, output } => {
                let text = String::from_utf8_lossy(output);
                let tail: Vec<_> = text.lines().rev().take(30).collect();
                write!(
                    f,
                    "libbacktrace configure failed with {status}:\n{}",
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n")
                )
            }
            Self::ConfigureSetting { setting } => write!(
                f,
                "configure chose another libbacktrace build: expected {setting:?}"
            ),
        }
    }
}

impl std::error::Error for BuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(source) | Self::CommandSpawn { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<io::Error> for BuildError {
    fn from(source: io::Error) -> Self {
        Self::Io(source)
    }
}

struct BuildDir(PathBuf);

impl Drop for BuildDir {
    fn drop(&mut self) {
        // Best-effort cleanup must not hide the build's original failure.
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl BuildDir {
    fn new(parent: &Path) -> Result<Self, BuildError> {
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
                Err(error) => return Err(error.into()),
            }
        }
        Err(BuildError::NoBuildDirectory)
    }
}

fn checked(command: &mut Command) -> Result<(), BuildError> {
    let status = command
        .status()
        .map_err(|source| BuildError::CommandSpawn {
            command: format!("{command:?}"),
            source,
        })?;
    if !status.success() {
        return Err(BuildError::CommandFailed {
            command: format!("{command:?}"),
            status,
        });
    }
    Ok(())
}

pub(crate) fn build(source: &Path, output: &Path) -> Result<(), BuildError> {
    let source = source.canonicalize()?;
    let lib = source.join("libbacktrace");
    let configure = lib.join("configure");
    let rename = source.join("libstdc++-v3/src/libbacktrace/backtrace-rename.h");
    let stacktrace = source.join("libstdc++-v3/src/c++23/stacktrace.cc");
    for file in [&configure, &rename, &stacktrace] {
        if !file.is_file() {
            return Err(BuildError::MissingSource {
                path: file.clone(),
                root: source.clone(),
            });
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
    let mut command = Command::new(&configure);
    command.current_dir(dir).env("CC", &cc).arg("--with-pic");
    let result = command
        .output()
        .map_err(|source| BuildError::CommandSpawn {
            command: format!("{command:?}"),
            source,
        })?;
    if !result.status.success() {
        return Err(BuildError::ConfigureFailed {
            status: result.status,
            output: [result.stdout, result.stderr].concat(),
        });
    }
    let makefile = fs::read_to_string(dir.join("Makefile"))?;
    for setting in [
        "FORMAT_FILE = elf.lo",
        "VIEW_FILE = mmapio.lo",
        "ALLOC_FILE = mmap.lo",
        "BACKTRACE_SUPPORTED = 1",
    ] {
        if !makefile.lines().any(|line| line == setting) {
            return Err(BuildError::ConfigureSetting { setting });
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

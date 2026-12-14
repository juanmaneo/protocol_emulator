// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::error::Context;
use crate::{Error, Result};

pub(crate) fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().map_err(|source| Error::CommandSpawn {
        command: format!("{cmd:?}"),
        source,
    })?;
    if !status.success() {
        return Err(Error::CommandFailed {
            command: format!("{cmd:?}"),
            status,
        });
    }
    Ok(())
}

/// Returns the `uid:gid` of the current user, the form that `docker run --user` takes.
pub(crate) fn user() -> Result<String> {
    let mut ids = Vec::new();
    for flag in ["-u", "-g"] {
        let output = capture(Command::new("id").arg(flag))?;
        ids.push(String::from_utf8(output.stdout)?.trim().parse::<u32>()?);
    }
    Ok(format!("{}:{}", ids[0], ids[1]))
}

pub(crate) fn capture(cmd: &mut Command) -> Result<Output> {
    let output = cmd.output().map_err(|source| Error::CommandSpawn {
        command: format!("{cmd:?}"),
        source,
    })?;
    if !output.status.success() {
        show(&output)?;
        return Err(Error::CommandFailed {
            command: format!("{cmd:?}"),
            status: output.status,
        });
    }
    Ok(output)
}

pub(crate) fn clean(cmd: &mut Command, markers: &[&str], verbose: bool) -> Result<Output> {
    let output = capture(cmd)?;
    let warned = [&output.stdout, &output.stderr].iter().any(|stream| {
        let text = String::from_utf8_lossy(stream).to_ascii_lowercase();
        markers.iter().any(|marker| text.contains(marker))
    });
    if verbose || warned {
        show(&output)?;
    }
    if warned {
        return Err(Error::CommandWarning {
            command: format!("{cmd:?}"),
        });
    }
    Ok(output)
}

fn show(output: &Output) -> io::Result<()> {
    io::stdout().write_all(&output.stdout)?;
    io::stderr().write_all(&output.stderr)
}

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(root: &Path, name: &str) -> Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let parent = root.join("target/tmp");
        fs::create_dir_all(&parent)?;
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("{name}.{}.{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => {
                    return Err(error).with_context(|| format!("create {}", path.display()));
                }
            }
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best-effort cleanup must not hide the task's original failure.
        let _ = fs::remove_dir_all(&self.0);
    }
}

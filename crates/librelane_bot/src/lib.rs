// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Containerized LibreLane orchestration for repository-owned physical configs.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

pub const USAGE: &str = "librelane [--dry-run] <config-name> <run-tag> [LibreLane options...]";
const IMAGE: &str = "ghcr.io/librelane/librelane:3.1.0.dev8";
const PDK: &str = "ihp-sg13cmos5l";
const RUNS_LINK: &str = "../../target/librelane/runs";

#[derive(Debug)]
pub struct Request<'a> {
    dry_run: bool,
    config: &'a str,
    tag: &'a str,
    options: &'a [String],
}

impl<'a> Request<'a> {
    pub fn parse(args: &'a [String]) -> Result<Self> {
        let (dry_run, args) = match args {
            [flag, rest @ ..] if flag == "--dry-run" => (true, rest),
            _ => (false, args),
        };
        let [config, tag, options @ ..] = args else {
            bail!("usage: {USAGE}");
        };
        let config = config.strip_suffix(".json").unwrap_or(config);
        for (field, value) in [("config name", config), ("run tag", tag)] {
            ensure!(
                value
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                "invalid {field}: {value:?}"
            );
        }
        for option in options {
            let key = option.split('=').next().unwrap_or(option);
            ensure!(
                !matches!(
                    key,
                    "--" | "--overwrite"
                        | "--last-run"
                        | "--run-tag"
                        | "--design-dir"
                        | "--pdk-root"
                        | "--pdk"
                        | "-p"
                        | "--containerized"
                        | "--dockerized"
                        | "--volare-pdk"
                        | "--ciel-pdk"
                ) && !option.starts_with("-p"),
                "option {option:?} conflicts with runner-managed settings"
            );
        }
        Ok(Self {
            dry_run,
            config,
            tag,
            options,
        })
    }

    pub fn run(&self, root: &Path) -> Result<()> {
        let plan = Plan::new(root, self)?;
        plan.check_destination()?;
        let user = format!("{}:{}", id("-u")?, id("-g")?);
        let mut command = plan.command(self, &user);
        if self.dry_run {
            println!("Run directory: {}", plan.run_dir.display());
            println!("{command:?}");
            return Ok(());
        }
        fs::create_dir_all(&plan.scratch)?;
        fs::create_dir_all(&plan.runs)?;
        plan.ensure_runs_link()?;
        // Keep the lock outside `runs`: LibreLane must create the run directory itself.
        let lock = plan.scratch.join(format!("run-{}.lock", self.tag));
        fs::create_dir(&lock).with_context(|| format!("reserve {}", lock.display()))?;
        let _reservation = Reservation(lock);
        plan.check_destination()?;
        let status = command
            .status()
            .with_context(|| format!("launch {command:?}"))?;
        ensure!(
            status.success(),
            "LibreLane exited with {status}; see {}",
            plan.run_dir.display()
        );
        println!("LibreLane command completed: {}", plan.run_dir.display());
        Ok(())
    }
}

struct Reservation(PathBuf);

impl Drop for Reservation {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

struct Plan {
    root: PathBuf,
    config: PathBuf,
    pdk_root: PathBuf,
    scratch: PathBuf,
    runs: PathBuf,
    runs_link: PathBuf,
    run_dir: PathBuf,
}

impl Plan {
    fn new(root: &Path, request: &Request<'_>) -> Result<Self> {
        let root = root.canonicalize().context("resolve repository root")?;
        let directory = root.join("scripts/librelane");
        let config = directory.join(format!("{}.json", request.config));
        ensure!(
            config.is_file(),
            "missing LibreLane config: {}",
            config.display()
        );
        let pdk_root = root
            .join("target/pdk")
            .canonicalize()
            .context("resolve target/pdk")?;
        ensure!(
            pdk_root.join(PDK).is_dir(),
            "missing {PDK} under {}",
            pdk_root.display()
        );
        let runs = root.join("target/librelane/runs");
        Ok(Self {
            config,
            pdk_root,
            scratch: root.join("target/tmp/librelane-home"),
            runs_link: directory.join("runs"),
            run_dir: runs.join(request.tag),
            runs,
            root,
        })
    }

    fn check_destination(&self) -> Result<()> {
        match fs::symlink_metadata(&self.run_dir) {
            Ok(_) => bail!(
                "{} already exists; choose a new run tag",
                self.run_dir.display()
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).with_context(|| format!("stat {}", self.run_dir.display())),
        }
    }

    fn ensure_runs_link(&self) -> Result<()> {
        match symlink(RUNS_LINK, &self.runs_link) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                ensure!(
                    self.runs_link.is_symlink()
                        && self.runs_link.canonicalize()? == self.runs.canonicalize()?,
                    "{} must be a symlink to {}",
                    self.runs_link.display(),
                    self.runs.display()
                );
                Ok(())
            }
            Err(error) => {
                Err(error).with_context(|| format!("create {}", self.runs_link.display()))
            }
        }
    }

    fn command(&self, request: &Request<'_>, user: &str) -> Command {
        let mut command = Command::new(setting("CONTAINER_ENGINE", "docker"));
        command
            .current_dir(&self.root)
            .args(["run", "--rm", "--user", user]);
        mount(&mut command, &self.root);
        if !self.pdk_root.starts_with(&self.root) {
            mount(&mut command, &self.pdk_root);
        }
        command.arg("-w").arg(&self.root);
        for (key, value) in [
            ("HOME=", &self.scratch),
            ("TMPDIR=", &self.scratch),
            ("PDK_ROOT=", &self.pdk_root),
        ] {
            let mut assignment = OsString::from(key);
            assignment.push(value);
            command.arg("-e").arg(assignment);
        }
        command
            .arg(setting("LIBRELANE_IMAGE", IMAGE))
            .args(["librelane", "--manual-pdk", "--pdk-root"])
            .arg(&self.pdk_root)
            .args(["--pdk", PDK, "--run-tag", request.tag])
            .args(request.options)
            .arg(&self.config);
        command
    }
}

fn setting(key: &str, fallback: &str) -> OsString {
    env::var_os(key)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.into())
}

fn mount(command: &mut Command, path: &Path) {
    let mut volume = path.as_os_str().to_owned();
    volume.push(":");
    volume.push(path);
    command.arg("-v").arg(volume);
}

fn id(flag: &str) -> Result<u32> {
    let output = Command::new("id")
        .arg(flag)
        .output()
        .context("query container user ID")?;
    ensure!(
        output.status.success(),
        "id {flag} failed with {}",
        output.status
    );
    Ok(std::str::from_utf8(&output.stdout)?.trim().parse()?)
}

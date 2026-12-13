// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Containerized LibreLane orchestration for repository-owned physical configs.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::num::ParseIntError;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::str::Utf8Error;

pub const USAGE: &str = "librelane [--dry-run] <config-name> <run-tag> [LibreLane options...]";
const IMAGE: &str = "ghcr.io/librelane/librelane:3.1.0.dev8";
const PDK: &str = "ihp-sg13cmos5l";
const RUNS_LINK: &str = "../../target/librelane/runs";

/// Errors returned while validating or launching a LibreLane run.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("usage: {USAGE}")]
    Usage,
    #[error("invalid {field}: {value:?}")]
    InvalidName { field: &'static str, value: String },
    #[error("option {option:?} conflicts with runner-managed settings")]
    ManagedOption { option: String },
    #[error("resolve repository root")]
    ResolveRoot(#[source] io::Error),
    #[error("missing LibreLane config: {0}")]
    MissingConfig(PathBuf),
    #[error("resolve target/pdk")]
    ResolvePdkRoot(#[source] io::Error),
    #[error("missing {PDK} under {0}")]
    MissingPdk(PathBuf),
    #[error("{0} already exists; choose a new run tag")]
    RunTagExists(PathBuf),
    #[error("stat {path}")]
    StatRunDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("create directory {path}")]
    CreateDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("create {path}")]
    CreateRunsLink {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{link} must be a symlink to {runs}")]
    InvalidRunsLink { link: PathBuf, runs: PathBuf },
    #[error("resolve {path}")]
    ResolveRunsLink {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("reserve {path}")]
    ReserveRunTag {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("launch {command}")]
    LaunchContainer {
        command: String,
        #[source]
        source: io::Error,
    },
    #[error("LibreLane exited with {status}; see {run_dir}")]
    LibreLaneFailed {
        status: ExitStatus,
        run_dir: PathBuf,
    },
    #[error("query container user ID with `id {flag}`")]
    QueryUserId {
        flag: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("`id {flag}` failed with {status}")]
    UserIdCommandFailed {
        flag: &'static str,
        status: ExitStatus,
    },
    #[error("`id {flag}` output is not UTF-8")]
    UserIdOutputUtf8 {
        flag: &'static str,
        #[source]
        source: Utf8Error,
    },
    #[error("`id {flag}` output is not an unsigned integer")]
    UserIdOutputNumber {
        flag: &'static str,
        #[source]
        source: ParseIntError,
    },
}

/// The result type for LibreLane request operations.
pub type Result<T> = std::result::Result<T, Error>;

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
            return Err(Error::Usage);
        };
        let config = config.strip_suffix(".json").unwrap_or(config);
        for (field, value) in [("config name", config), ("run tag", tag)] {
            if !value
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_ .".contains(&byte))
            {
                return Err(Error::InvalidName {
                    field,
                    value: value.to_owned(),
                });
            }
        }
        for option in options {
            let key = option.split('=').next().unwrap_or(option);
            if matches!(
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
            ) || option.starts_with("-p")
            {
                return Err(Error::ManagedOption {
                    option: option.clone(),
                });
            }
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
        fs::create_dir_all(&plan.scratch).map_err(|source| Error::CreateDirectory {
            path: plan.scratch.clone(),
            source,
        })?;
        fs::create_dir_all(&plan.runs).map_err(|source| Error::CreateDirectory {
            path: plan.runs.clone(),
            source,
        })?;
        plan.ensure_runs_link()?;
        // Keep the lock outside `runs`: LibreLane must create the run directory itself.
        let lock = plan.scratch.join(format!("run-{}.lock", self.tag));
        fs::create_dir(&lock).map_err(|source| Error::ReserveRunTag {
            path: lock.clone(),
            source,
        })?;
        let _reservation = Reservation(lock);
        plan.check_destination()?;
        let command_description = format!("{command:?}");
        let status = command.status().map_err(|source| Error::LaunchContainer {
            command: command_description,
            source,
        })?;
        if !status.success() {
            return Err(Error::LibreLaneFailed {
                status,
                run_dir: plan.run_dir.clone(),
            });
        }
        println!("LibreLane command completed: {}", plan.run_dir.display());
        Ok(())
    }
}

struct Reservation(PathBuf);

impl Drop for Reservation {
    fn drop(&mut self) {
        // Cleanup cannot replace the command's primary error or success result.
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
        let root = root.canonicalize().map_err(Error::ResolveRoot)?;
        let directory = root.join("scripts/librelane");
        let config = directory.join(format!("{}.json", request.config));
        if !config.is_file() {
            return Err(Error::MissingConfig(config));
        }
        let pdk_root = root
            .join("target/pdk")
            .canonicalize()
            .map_err(Error::ResolvePdkRoot)?;
        if !pdk_root.join(PDK).is_dir() {
            return Err(Error::MissingPdk(pdk_root));
        }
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
            Ok(_) => Err(Error::RunTagExists(self.run_dir.clone())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(source) => Err(Error::StatRunDirectory {
                path: self.run_dir.clone(),
                source,
            }),
        }
    }

    fn ensure_runs_link(&self) -> Result<()> {
        match symlink(RUNS_LINK, &self.runs_link) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if !self.runs_link.is_symlink() {
                    return Err(Error::InvalidRunsLink {
                        link: self.runs_link.clone(),
                        runs: self.runs.clone(),
                    });
                }
                let linked_runs =
                    self.runs_link
                        .canonicalize()
                        .map_err(|source| Error::ResolveRunsLink {
                            path: self.runs_link.clone(),
                            source,
                        })?;
                let expected_runs =
                    self.runs
                        .canonicalize()
                        .map_err(|source| Error::ResolveRunsLink {
                            path: self.runs.clone(),
                            source,
                        })?;
                if linked_runs != expected_runs {
                    return Err(Error::InvalidRunsLink {
                        link: self.runs_link.clone(),
                        runs: self.runs.clone(),
                    });
                }
                Ok(())
            }
            Err(source) => Err(Error::CreateRunsLink {
                path: self.runs_link.clone(),
                source,
            }),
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

fn id(flag: &'static str) -> Result<u32> {
    let output = Command::new("id")
        .arg(flag)
        .output()
        .map_err(|source| Error::QueryUserId { flag, source })?;
    if !output.status.success() {
        return Err(Error::UserIdCommandFailed {
            flag,
            status: output.status,
        });
    }
    let value = std::str::from_utf8(&output.stdout)
        .map_err(|source| Error::UserIdOutputUtf8 { flag, source })?;
    value
        .trim()
        .parse()
        .map_err(|source| Error::UserIdOutputNumber { flag, source })
}

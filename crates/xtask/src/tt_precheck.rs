// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! The Tiny Tapeout flow for the IHP CMOS5L shuttle, in two stages. `build` hardens the project
//! with LibreLane and writes the submission. `precheck` runs the TinyTapeout precheck on that
//! submission, in the Nix environment that the TinyTapeout action uses. The project is generated
//! under `target/tt-build` from `tiny_tapeout/`, so the RTL is never copied into git.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::iter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};

use crate::tools::{self, capture, user};

const PDK: &str = "ihp-sg13cmos5l";
const PDK_FAMILY: &str = "ihp-sg13";
const TOOLS_REPOSITORY: &str = "https://github.com/TinyTapeout/tt-support-tools";
// Pins match ttihp27a and the development image. The Dockerfile sets the environment overrides,
// so the image and the host use the same versions.
const TEST_PYTHON_VERSION: &str = "3.11.14";
const TOOLS_COMMIT: &str = "53ac72e47ea11d042505263ca35e0a7683d12a86";
const PDK_COMMIT: &str = "e73adb4045731ddec21634146d536380057f6a26";
const LIBRELANE_VERSION: &str = "3.1.0.dev8";
// The base nixpkgs of precheck/default.nix. Python comes from the same pin, so it matches the
// magic and klayout that the precheck runs.
const NIXPKGS_URL: &str =
    "https://github.com/NixOS/nixpkgs/archive/cee01fe2c16da2d972b56c595d96b53fdd8ecc3f.tar.gz";
const NIX_IMAGE: &str = "nixos/nix:2.36.0";

/// Runs inside the Nix container, with this script on stdin. The container runs as root, so the
/// trap hands the files it wrote back to the user who started it.
const PRECHECK_SCRIPT: &str = r##"set -eu
trap 'chown -R "$OWNER" "$PWD" "$VENV"' EXIT
if [ ! -x "$VENV/bin/python" ]; then
    nix-shell -p python311 --run "python3 -m venv '$VENV'"
fi
"$VENV/bin/python" -m pip install -q -r requirements.txt
nix-build --no-out-link default.nix
export PATH="$VENV/bin:$PATH"
# The pip wheels of gdstk and klayout load libstdc++, which the Nix container does not put on the
# library path, so the libstdc++ of the pinned nixpkgs is added for the precheck only.
libstdcxx=$(nix-build --no-out-link '<nixpkgs>' -A stdenv.cc.cc.lib)
nix-shell --run "LD_LIBRARY_PATH='$libstdcxx/lib' python precheck.py --gds '$BUILD'/tt_submission/*.gds* --tech $PDK"
"##;

/// Which part of the flow to run. Without an argument, both run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Build,
    Precheck,
    All,
}

impl Stage {
    pub fn from_args(args: &[String]) -> Option<Self> {
        match args {
            [] => Some(Self::All),
            [stage] if stage == "build" => Some(Self::Build),
            [stage] if stage == "precheck" => Some(Self::Precheck),
            _ => None,
        }
    }

    const fn builds(self) -> bool {
        matches!(self, Self::Build | Self::All)
    }

    const fn prechecks(self) -> bool {
        matches!(self, Self::Precheck | Self::All)
    }
}

/// The paths and pins of one run. Relative directories resolve under the repository root.
struct Settings {
    root: PathBuf,
    target: PathBuf,
    tools: PathBuf,
    pdk_root: PathBuf,
    uv_python_dir: PathBuf,
    venv: PathBuf,
    precheck_venv: PathBuf,
    build: PathBuf,
    test_python_version: String,
    tools_commit: String,
    pdk_commit: String,
    librelane_version: String,
    engine: String,
    no_docker: bool,
}

impl Settings {
    fn from_env(root: &Path) -> Self {
        Self::from_lookup(root, |key| {
            env::var(key).ok().filter(|value| !value.is_empty())
        })
    }

    fn from_lookup(root: &Path, lookup: impl Fn(&str) -> Option<String>) -> Self {
        let setting = |key: &str, default: &str| lookup(key).unwrap_or_else(|| default.to_owned());
        let target = root.join("target");
        let test_python_version = setting("TT_TEST_PYTHON_VERSION", TEST_PYTHON_VERSION);
        Self {
            root: root.to_path_buf(),
            tools: target.join("tt-support-tools"),
            pdk_root: target.join("pdk"),
            uv_python_dir: target.join(format!("tt-python-{test_python_version}")),
            venv: root.join(setting(
                "TT_VENV_DIR",
                &format!("target/tt-venv-{test_python_version}"),
            )),
            precheck_venv: target.join("tt-precheck-venv"),
            build: root.join(setting("TT_BUILD_DIR", "target/tt-build")),
            tools_commit: setting("TT_SUPPORT_TOOLS_COMMIT", TOOLS_COMMIT),
            pdk_commit: setting("TT_PDK_VERSION", PDK_COMMIT),
            librelane_version: setting("TT_LIBRELANE_VERSION", LIBRELANE_VERSION),
            engine: setting("CONTAINER_ENGINE", "docker"),
            no_docker: lookup("TT_LIBRELANE_NO_DOCKER").as_deref() == Some("1"),
            test_python_version,
            target,
        }
    }

    /// The venv's `bin` directory first, then the existing `PATH`, as the build stage needs it.
    fn venv_path(&self) -> Result<OsString> {
        let existing = env::var_os("PATH").unwrap_or_default();
        Ok(env::join_paths(
            iter::once(self.venv.join("bin")).chain(env::split_paths(&existing)),
        )?)
    }
}

pub(crate) fn run(root: &Path, stage: Stage) -> Result<()> {
    let settings = Settings::from_env(root);
    setup(&settings)?;
    if stage.builds() {
        build_submission(&settings)?;
    }
    if stage.prechecks() {
        run_precheck(&settings)?;
    }
    Ok(())
}

/// Runs git against `dir` with `safe.directory` set, so a checkout owned by another user works.
fn git_in(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-c")
        .arg(format!("safe.directory={}", dir.display()))
        .arg("-C")
        .arg(dir);
    command
}

/// Checks out the tools and installs the Python and PDK that both stages use.
fn setup(s: &Settings) -> Result<()> {
    if !s.tools.is_dir() {
        tools::run(
            Command::new("git")
                .args(["clone", "-q", TOOLS_REPOSITORY])
                .arg(&s.tools),
        )?;
    }
    tools::run(
        git_in(&s.tools)
            .args(["-c", "advice.detachedHead=false", "checkout", "-q"])
            .arg(&s.tools_commit),
    )?;

    if s.venv.exists() {
        ensure!(
            s.venv.join("bin/python").is_file(),
            "venv exists without an executable Python: {} (set TT_VENV_DIR to a new path)",
            s.venv.display()
        );
    } else {
        tools::run(
            Command::new("uv")
                .env("UV_PYTHON_INSTALL_DIR", &s.uv_python_dir)
                .args(["venv", "-q", "--python"])
                .arg(&s.test_python_version)
                .arg(&s.venv),
        )?;
    }
    tools::run(
        Command::new("uv")
            .args(["pip", "install", "-q", "--python"])
            .arg(s.venv.join("bin/python"))
            .arg("-r")
            .arg(s.tools.join("requirements.txt"))
            .arg(format!("librelane=={}", s.librelane_version))
            .arg("ciel>=3.2.0,<4"),
    )?;

    // ciel stores the CMOS5L variant under the ihp-sg13 family.
    let installed = s
        .pdk_root
        .join("ciel")
        .join(PDK_FAMILY)
        .join("versions")
        .join(&s.pdk_commit);
    if !installed.is_dir() {
        for verb in ["fetch", "enable"] {
            tools::run(
                Command::new(s.venv.join("bin/ciel"))
                    .env("PDK_ROOT", &s.pdk_root)
                    .arg(verb)
                    .arg("--pdk-root")
                    .arg(&s.pdk_root)
                    .args(["--pdk-family", PDK_FAMILY])
                    .arg(&s.pdk_commit),
            )?;
        }
    }
    Ok(())
}

/// Hardens the project and writes the submission. A fresh build directory gives the tools the
/// local remote and commit they expect, and an existing one is never deleted.
fn build_submission(s: &Settings) -> Result<()> {
    let status = capture(git_in(&s.root).args([
        "status",
        "--porcelain",
        "--",
        "tiny_tapeout",
        "systemverilog/rtl",
        "LICENSE",
    ]))?;
    if !status.stdout.is_empty() {
        eprintln!(
            "warning: uncommitted changes in tiny_tapeout/, systemverilog/rtl/ or LICENSE are in this build"
        );
    }
    ensure!(
        !s.build.exists(),
        "build directory already exists: {} (move it aside before rebuilding)",
        s.build.display()
    );
    fs::create_dir_all(&s.build)?;
    tools::run(
        Command::new("cp")
            .args(["-RL", "--"])
            .arg(s.root.join("tiny_tapeout/."))
            .arg(&s.build),
    )?;
    tools::run(
        Command::new("cp")
            .arg("--")
            .arg(s.root.join("LICENSE"))
            .arg(&s.build),
    )?;
    tools::run(
        Command::new("cp")
            .args(["-r", "--"])
            .arg(&s.tools)
            .arg(s.build.join("tt")),
    )?;

    // The tools checkout sits in the build tree, so its files stay out of the build's own commit.
    tools::run(git_in(&s.build).arg("init").arg("-q"))?;
    OpenOptions::new()
        .append(true)
        .open(s.build.join(".git/info/exclude"))?
        .write_all(b"/tt/\n")?;
    tools::run(
        git_in(&s.build)
            .args(["remote", "add", "origin"])
            .arg(&s.root),
    )?;
    tools::run(git_in(&s.build).args(["add", "-A"]))?;
    let root_commit =
        String::from_utf8(capture(git_in(&s.root).args(["rev-parse", "--short", "HEAD"]))?.stdout)?;
    tools::run(
        git_in(&s.build)
            .args([
                "-c",
                "user.name=pe-build",
                "-c",
                "user.email=pe-build@localhost",
                "commit",
                "-q",
                "-m",
            ])
            .arg(format!(
                "Tiny Tapeout build of protocol_emulator {}",
                root_commit.trim()
            )),
    )?;

    let path = s.venv_path()?;
    tt_tool(s, &path, &["--create-user-config", "--pdk", PDK])?;
    if s.no_docker {
        tt_tool(s, &path, &["--no-docker", "--harden", "--pdk", PDK])?;
    } else {
        tt_tool(s, &path, &["--harden", "--pdk", PDK])?;
    }
    tt_tool(s, &path, &["--create-tt-submission", "--pdk", PDK])?;
    println!("submission: {}", s.build.join("tt_submission").display());
    Ok(())
}

/// Runs `tt/tt_tool.py` in the build directory with the venv first on `PATH`.
fn tt_tool(s: &Settings, path: &OsStr, args: &[&str]) -> Result<()> {
    tools::run(
        Command::new(s.venv.join("bin/python"))
            .arg("tt/tt_tool.py")
            .args(args)
            .current_dir(&s.build)
            .env("PATH", path)
            .env("PDK_ROOT", &s.pdk_root)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "safe.directory")
            .env("GIT_CONFIG_VALUE_0", &s.build),
    )
}

/// Runs the precheck in the Nix container. The Nix store is a named volume, so only the first run
/// downloads packages.
fn run_precheck(s: &Settings) -> Result<()> {
    ensure!(
        s.build.join("tt_submission").is_dir(),
        "no submission in {}: run the build stage first",
        s.build.display()
    );
    let owner = user()?;
    let environment = [
        ("PDK_ROOT", s.pdk_root.display().to_string()),
        ("PDK", PDK.to_owned()),
        ("BUILD", s.build.display().to_string()),
        ("VENV", s.precheck_venv.display().to_string()),
        ("NIX_PATH", format!("nixpkgs={NIXPKGS_URL}")),
        ("OWNER", owner),
    ];
    let mut command = Command::new(&s.engine);
    command.args(["run", "--rm", "-i"]);
    for (key, value) in environment {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    command
        .arg("-v")
        .arg(format!("{0}:{0}", s.target.display()))
        .args(["-v", "pe-nix-store:/nix", "-w"])
        .arg(s.tools.join("precheck"))
        .args([NIX_IMAGE, "sh", "-s"])
        .stdin(Stdio::piped());

    let mut child = command
        .spawn()
        .with_context(|| format!("cannot run {} (set CONTAINER_ENGINE)", s.engine))?;
    let mut stdin = child
        .stdin
        .take()
        .context("cannot write the precheck script")?;
    stdin.write_all(PRECHECK_SCRIPT.as_bytes())?;
    drop(stdin);
    let status = child.wait()?;
    ensure!(status.success(), "precheck container failed with {status}");
    println!("reports: {}/precheck/reports", s.tools.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(entries: &[(&str, &str)]) -> Settings {
        let entries: Vec<(String, String)> = entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        Settings::from_lookup(Path::new("/repo"), move |key| {
            entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        })
    }

    #[test]
    fn stage_names_select_the_stages() {
        let words = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(Stage::from_args(&[]), Some(Stage::All));
        assert_eq!(Stage::from_args(&words(&["build"])), Some(Stage::Build));
        assert_eq!(
            Stage::from_args(&words(&["precheck"])),
            Some(Stage::Precheck)
        );
        assert_eq!(Stage::from_args(&words(&["harden"])), None);
        assert_eq!(Stage::from_args(&words(&["build", "precheck"])), None);
    }

    #[test]
    fn defaults_keep_the_pins_under_target() {
        let s = settings(&[]);
        assert_eq!(s.venv, Path::new("/repo/target/tt-venv-3.11.14"));
        assert_eq!(s.build, Path::new("/repo/target/tt-build"));
        assert_eq!(s.tools, Path::new("/repo/target/tt-support-tools"));
        assert_eq!(s.pdk_root, Path::new("/repo/target/pdk"));
        assert_eq!(s.tools_commit, TOOLS_COMMIT);
        assert_eq!(s.pdk_commit, PDK_COMMIT);
        assert_eq!(s.librelane_version, LIBRELANE_VERSION);
        assert_eq!(s.engine, "docker");
        assert!(!s.no_docker);
    }

    #[test]
    fn relative_directories_resolve_under_the_root_and_absolute_ones_stay() {
        let s = settings(&[
            ("TT_BUILD_DIR", "scratch/build"),
            ("TT_VENV_DIR", "/opt/venv"),
        ]);
        assert_eq!(s.build, Path::new("/repo/scratch/build"));
        assert_eq!(s.venv, Path::new("/opt/venv"));
    }

    #[test]
    fn only_the_value_one_disables_docker_for_librelane() {
        assert!(settings(&[("TT_LIBRELANE_NO_DOCKER", "1")]).no_docker);
        assert!(!settings(&[("TT_LIBRELANE_NO_DOCKER", "0")]).no_docker);
    }
}

// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::Context;
use crate::{Error, Result};

use crate::tools::{capture, run as run_command};

const MIN_GCC: u32 = 14;
const MIN_CLANG: u32 = 19;
const CXXFLAGS: &[&str] = &[
    "-std=c++23",
    "-O2",
    "-MMD",
    "-MP",
    "-Wall",
    "-Wextra",
    "-Wpedantic",
    "-Wshadow",
    "-Wconversion",
    "-Wsign-conversion",
    "-Wold-style-cast",
    "-Wnull-dereference",
    "-Wformat=2",
    "-Werror",
];
const TOOLCHAIN_PROBE: &str =
    "#if defined(__clang__)\nclang __clang_major__\n#else\ngcc __GNUC__\n#endif\n";
const STACKTRACE_PROBE: &str =
    "#include <stacktrace>\nint main() { return std::stacktrace::current().empty(); }\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    All,
    Build,
    Test,
    Check,
    Format,
    FormatCheck,
    HeaderGuards,
    Lint,
    TestCompilers,
    CheckToolchain,
}

pub(crate) fn parse_action(action: &str) -> Option<Action> {
    match action {
        "all" => Some(Action::All),
        "build" => Some(Action::Build),
        "test" => Some(Action::Test),
        "check" => Some(Action::Check),
        "format" => Some(Action::Format),
        "format-check" => Some(Action::FormatCheck),
        "header-guards" => Some(Action::HeaderGuards),
        "lint" => Some(Action::Lint),
        "test-compilers" => Some(Action::TestCompilers),
        "check-toolchain" => Some(Action::CheckToolchain),
        _ => None,
    }
}

struct Config {
    systemc_dir: PathBuf,
    systemc_prefix: PathBuf,
    build_dir: PathBuf,
    examples_dir: PathBuf,
}

impl Config {
    fn from_env(root: &Path) -> Self {
        let systemc_dir = root.join("systemc");
        let prefix = env::var_os("SYSTEMC_PREFIX")
            .or_else(|| env::var_os("SYSTEMC_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("target/systemc-cxx23"));
        Self {
            systemc_prefix: from_working_dir(&systemc_dir, prefix),
            build_dir: env::var_os("BUILD")
                .map(PathBuf::from)
                .map(|path| from_working_dir(&systemc_dir, path))
                .unwrap_or_else(|| root.join("target/systemc")),
            examples_dir: env::var_os("EXAMPLES")
                .map(PathBuf::from)
                .map(|path| from_working_dir(&systemc_dir, path))
                .unwrap_or_else(|| root.join("examples")),
            systemc_dir,
        }
    }

    fn matrix(root: &Path, build_dir: &Path) -> Self {
        let mut config = Self::from_env(root);
        config.build_dir = build_dir.to_owned();
        config.examples_dir = root.join("examples");
        config
    }
}

fn from_working_dir(working_dir: &Path, path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        working_dir.join(path)
    }
}

/// Runs the selected SystemC build, style, lint, or test gate.
pub(crate) fn run(root: &Path, action: Action) -> Result<()> {
    let config = Config::from_env(root);
    let cxx = env::var_os("CXX").unwrap_or_else(|| OsString::from("g++"));
    match action {
        Action::All | Action::Build => {
            check_compilers(&config)?;
            build(&config, &cxx)
        }
        Action::Test => test(&config, &cxx),
        Action::Check => {
            format_check(&config)?;
            header_guards(&config)?;
            lint(&config)?;
            test_compilers(root, &config)
        }
        Action::Format => format(&config),
        Action::FormatCheck => format_check(&config),
        Action::HeaderGuards => header_guards(&config),
        Action::Lint => lint(&config),
        Action::TestCompilers => test_compilers(root, &config),
        Action::CheckToolchain => check_compilers(&config),
    }
}

/// Checks one compiler's minimum version and ability to link `std::stacktrace`.
pub(crate) fn matrix_check_toolchain(root: &Path, cxx: &str, build_dir: &Path) -> Result<()> {
    check_toolchain(&Config::matrix(root, build_dir), OsStr::new(cxx))
}

/// Builds the three SystemC executables without applying the minimum-version gate.
pub(crate) fn matrix_build(root: &Path, cxx: &str, build_dir: &Path) -> Result<()> {
    build(&Config::matrix(root, build_dir), OsStr::new(cxx))
}

/// Runs tests against the executables already built for a compiler-matrix row.
pub(crate) fn matrix_test(root: &Path, build_dir: &Path) -> Result<()> {
    run_tests(&Config::matrix(root, build_dir))
}

fn format(config: &Config) -> Result<()> {
    let formatter = env::var_os("CLANG_FORMAT").unwrap_or_else(|| OsString::from("clang-format"));
    run_command(
        Command::new(formatter)
            .arg("-i")
            .args(sources(config)?)
            .args(headers(config)?)
            .current_dir(&config.systemc_dir),
    )
}

fn format_check(config: &Config) -> Result<()> {
    let formatter = env::var_os("CLANG_FORMAT").unwrap_or_else(|| OsString::from("clang-format"));
    run_command(
        Command::new(formatter)
            .args(["--dry-run", "--Werror"])
            .args(sources(config)?)
            .args(headers(config)?)
            .current_dir(&config.systemc_dir),
    )
}

fn header_guards(config: &Config) -> Result<()> {
    let mut invalid = Vec::new();
    for header in headers(config)? {
        let contents = fs::read_to_string(config.systemc_dir.join(&header))
            .with_context(|| format!("read {}", header.display()))?;
        if !contents.lines().any(|line| line == "#pragma once") {
            invalid.push(format!("{}: no #pragma once", header.display()));
        }
        if contents.lines().any(|line| line.starts_with("#ifndef")) {
            invalid.push(format!(
                "{}: include guard, use #pragma once",
                header.display()
            ));
        }
    }
    if !(invalid.is_empty()) {
        return Err(Error::HeaderGuards {
            violations: invalid,
        });
    }
    Ok(())
}

fn lint(config: &Config) -> Result<()> {
    let tidy = env::var_os("CLANG_TIDY").unwrap_or_else(|| OsString::from("clang-tidy"));
    let mut command = Command::new(tidy);
    command.args(sources(config)?).arg("--").arg("-std=c++23");
    include_flags(config, &mut command);
    run_command(command.current_dir(&config.systemc_dir))
}

fn test_compilers(root: &Path, config: &Config) -> Result<()> {
    let compilers = compilers();
    for compiler in &compilers {
        check_toolchain(config, compiler)?;
    }
    for compiler in compilers {
        let compiler_name = compiler.to_string_lossy();
        let build_dir = config.build_dir.join(compiler_name.as_ref());
        let compiler_config = Config::matrix(root, &build_dir);
        build(&compiler_config, &compiler)?;
        run_tests(&compiler_config)?;
    }
    Ok(())
}

fn compilers() -> Vec<OsString> {
    env::var("COMPILERS")
        .ok()
        .map(|value| value.split_whitespace().map(OsString::from).collect())
        .filter(|compilers: &Vec<OsString>| !compilers.is_empty())
        .unwrap_or_else(|| vec!["g++".into(), "clang++".into()])
}

fn check_compilers(config: &Config) -> Result<()> {
    for compiler in compilers() {
        check_toolchain(config, &compiler)?;
    }
    Ok(())
}

fn test(config: &Config, cxx: &OsStr) -> Result<()> {
    check_compilers(config)?;
    build(config, cxx)?;
    run_tests(config)
}

fn check_toolchain(config: &Config, cxx: &OsStr) -> Result<()> {
    fs::create_dir_all(&config.build_dir)
        .with_context(|| format!("create {}", config.build_dir.display()))?;
    let output = preprocess(cxx, TOOLCHAIN_PROBE)?;
    let line = String::from_utf8(output.stdout)?;
    let mut fields = line
        .lines()
        .last()
        .ok_or(Error::MissingCompilerField {
            field: "compiler returned no version",
        })?
        .split_whitespace();
    let family = fields.next().ok_or(Error::MissingCompilerField {
        field: "compiler returned no family",
    })?;
    let version = fields
        .next()
        .ok_or(Error::MissingCompilerField {
            field: "compiler returned no version number",
        })?
        .parse::<u32>()
        .context("compiler returned an invalid version number")?;
    let minimum = match family {
        "gcc" => MIN_GCC,
        "clang" => MIN_CLANG,
        _ => {
            return Err(Error::CompilerFamily {
                compiler: cxx.to_string_lossy().into_owned(),
            });
        }
    };
    if version < minimum {
        return Err(Error::CompilerVersion {
            compiler: cxx.to_string_lossy().into_owned(),
            family: family.to_owned(),
            version,
            minimum,
        });
    }
    println!(
        "{}: {family} {version} (minimum {minimum})",
        cxx.to_string_lossy()
    );

    let source = config.build_dir.join("stacktrace_probe.cpp");
    let executable = config.build_dir.join("stacktrace_probe");
    fs::write(&source, STACKTRACE_PROBE).with_context(|| format!("write {}", source.display()))?;
    let status = Command::new(cxx)
        .args(["-std=c++23", "-o"])
        .arg(&executable)
        .arg(&source)
        .arg("-lstdc++_libbacktrace")
        .status()
        .map_err(|source| Error::CommandSpawn {
            command: format!("{} stacktrace probe", cxx.to_string_lossy()),
            source,
        })?;
    if !status.success() {
        return Err(Error::StacktraceLink {
            compiler: cxx.to_string_lossy().into_owned(),
            status,
        });
    }
    Ok(())
}

fn preprocess(cxx: &OsStr, source: &str) -> Result<std::process::Output> {
    let mut child = Command::new(cxx)
        .args(["-E", "-x", "c++", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| Error::CommandSpawn {
            command: cxx.to_string_lossy().into_owned(),
            source,
        })?;
    child
        .stdin
        .take()
        .ok_or(Error::MissingStdin {
            operation: "compiler stdin is unavailable",
        })?
        .write_all(source.as_bytes())
        .context("write compiler probe")?;
    let output = child
        .wait_with_output()
        .context("wait for compiler probe")?;
    if !output.status.success() {
        return Err(Error::CompilerProbe {
            compiler: cxx.to_string_lossy().into_owned(),
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(output)
}

fn build(config: &Config, cxx: &OsStr) -> Result<()> {
    fs::create_dir_all(&config.build_dir)
        .with_context(|| format!("create {}", config.build_dir.display()))?;
    let objects = [
        ("cli/main.cpp", "cli/main.o"),
        ("tests/scenarios.cpp", "tests/scenarios.o"),
        ("tests/unit.cpp", "tests/unit.o"),
    ];
    for (source, object) in objects {
        let output = config.build_dir.join(object);
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut command = Command::new(cxx);
        command
            .args(CXXFLAGS)
            .arg("-c")
            .arg(source)
            .arg("-o")
            .arg(output);
        include_flags(config, &mut command);
        run_command(command.current_dir(&config.systemc_dir))?;
    }

    link(
        config,
        cxx,
        &config.build_dir.join("pe_cli"),
        &[config.build_dir.join("cli/main.o")],
        true,
    )?;
    link(
        config,
        cxx,
        &config.build_dir.join("pe_tests"),
        &[config.build_dir.join("tests/scenarios.o")],
        true,
    )?;
    link(
        config,
        cxx,
        &config.build_dir.join("pe_unit"),
        &[config.build_dir.join("tests/unit.o")],
        false,
    )
}

fn link(
    config: &Config,
    cxx: &OsStr,
    output: &Path,
    objects: &[PathBuf],
    systemc: bool,
) -> Result<()> {
    let library_dir = config.systemc_prefix.join("lib");
    let mut command = Command::new(cxx);
    if systemc {
        command
            .arg(format!("-L{}", library_dir.display()))
            .arg(format!("-Wl,-rpath,{}", library_dir.display()));
    }
    command.arg("-o").arg(output).args(objects);
    if systemc {
        command.args(["-lsystemc", "-lpthread"]);
    }
    command.arg("-lstdc++_libbacktrace");
    run_command(command.current_dir(&config.systemc_dir))
}

fn run_tests(config: &Config) -> Result<()> {
    run_command(&mut Command::new(config.build_dir.join("pe_unit")))?;
    let output = capture(Command::new(config.build_dir.join("pe_tests")).arg("--list"))?;
    let listing = String::from_utf8(output.stdout).context("scenario list is not UTF-8")?;
    for line in listing.lines().filter(|line| !line.trim().is_empty()) {
        let mut words = line.split_whitespace();
        let scenario = words.next().ok_or(Error::EmptyScenario)?;
        let widths: Vec<&str> = words.collect();
        if widths.is_empty() {
            return Err(Error::ScenarioWidths {
                scenario: scenario.to_owned(),
            });
        }
        for width in widths {
            run_command(
                Command::new(config.build_dir.join("pe_tests"))
                    .arg(&config.examples_dir)
                    .arg(scenario)
                    .arg(width),
            )?;
        }
    }
    Ok(())
}

fn sources(config: &Config) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for directory in ["cli", "tests"] {
        collect_files(config, directory, "cpp", &mut files)?;
    }
    Ok(files)
}

fn headers(config: &Config) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for directory in ["include/pe", "tests"] {
        collect_files(config, directory, "h", &mut files)?;
    }
    Ok(files)
}

fn collect_files(
    config: &Config,
    directory: &str,
    extension: &str,
    files: &mut Vec<PathBuf>,
) -> Result<()> {
    let path = config.systemc_dir.join(directory);
    for entry in fs::read_dir(&path).with_context(|| format!("read {}", path.display()))? {
        let entry = entry.with_context(|| format!("read {}", path.display()))?;
        let file = entry.path();
        if file.is_file() && file.extension().is_some_and(|value| value == extension) {
            files.push(PathBuf::from(directory).join(file.file_name().ok_or(
                Error::MissingModuleName {
                    description: "source file has no name",
                },
            )?));
        }
    }
    files.sort();
    Ok(())
}

fn include_flags(config: &Config, command: &mut Command) {
    command
        .arg("-I")
        .arg(config.systemc_dir.join("include/pe"))
        .arg("-isystem")
        .arg(config.systemc_prefix.join("include"))
        .arg("-isystem")
        .arg(config.systemc_dir.join("third_party/magic_enum/include"));
}

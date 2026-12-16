// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
//! Typed failures shared by the repository tasks.

use std::path::PathBuf;
use std::process::ExitStatus;

/// A task failure, retaining the original cause and any operation context.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Context attached while propagating a typed task failure.
    #[error("{context}")]
    Context {
        context: String,
        #[source]
        source: Box<Self>,
    },
    /// A filesystem, process I/O, or output operation failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// A numeric input could not be parsed.
    #[error("{0}")]
    ParseInt(#[from] std::num::ParseIntError),
    /// A checked numeric conversion failed.
    #[error("{0}")]
    IntegerConversion(#[from] std::num::TryFromIntError),
    /// Tool output was not UTF-8.
    #[error("{0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    /// A package manifest was not valid TOML.
    #[error("{0}")]
    Toml(#[from] toml::de::Error),
    /// A generated string could not be formatted.
    #[error("{0}")]
    Format(#[from] std::fmt::Error),
    /// A source was outside the expected directory.
    #[error("{0}")]
    StripPrefix(#[from] std::path::StripPrefixError),
    /// Search paths could not be joined.
    #[error("{0}")]
    JoinPaths(#[from] std::env::JoinPathsError),
    /// A serial-port operation failed.
    #[error("{0}")]
    Serial(#[from] nix::errno::Errno),
    /// Assembly failed.
    #[error("{0}")]
    Assembly(#[from] protocol_emulator::asm::AsmError),
    /// USB firmware generation failed.
    #[error("USB Full-Speed data packet generation failed")]
    UsbFs(#[from] crate::usb_fs::UsbFsDataError),
    /// Lint stub generation failed.
    #[error("lint stub generation failed")]
    LintStubs(#[from] crate::lint_stubs::GenerateError),
    /// A LibreLane request was invalid.
    #[error("invalid LibreLane request")]
    LibreLaneRequest(#[source] librelane_bot::Error),
    /// A LibreLane run failed.
    #[error("LibreLane run failed")]
    LibreLaneRun(#[source] librelane_bot::Error),
    /// The standalone archive builder failed.
    #[error("{0}")]
    Backtrace(#[from] crate::backtrace_archive::BuildError),
    /// A command could not be launched.
    #[error("cannot run {command}")]
    CommandSpawn {
        command: String,
        #[source]
        source: std::io::Error,
    },
    /// A launched command exited unsuccessfully (including signal termination).
    #[error("{command} failed with {status}")]
    CommandFailed { command: String, status: ExitStatus },
    /// A logged command exited unsuccessfully.
    #[error("{command} failed with {status} (log: {})", .log.display())]
    LoggedCommandFailed {
        command: String,
        status: ExitStatus,
        log: PathBuf,
    },
    /// A successful command emitted a forbidden warning.
    #[error("{command} emitted a warning")]
    CommandWarning { command: String },
    /// A compiler stacktrace link probe failed.
    #[error(
        "{compiler}: cannot link std::stacktrace, -lstdc++_libbacktrace is missing; use the dev container"
    )]
    StacktraceLink {
        compiler: String,
        status: ExitStatus,
    },
    /// A compiler preprocessing probe failed.
    #[error("{compiler} failed to preprocess the toolchain probe: {stderr}")]
    CompilerProbe {
        compiler: String,
        status: ExitStatus,
        stderr: String,
    },
    /// A logged tool emitted a diagnostic.
    #[error("tool diagnostic in {}", .log.display())]
    ToolDiagnostic { log: PathBuf },
    /// No piped input handle was returned for a command.
    #[error("{operation}")]
    MissingStdin { operation: &'static str },
    /// The manifest location did not have the expected parents.
    #[error("xtask is a workspace member under crates/, so its manifest has two parents")]
    WorkspaceLayout,
    /// A coverage report path cannot be represented as UTF-8.
    #[error("report path is not valid UTF-8")]
    ReportPathEncoding { path: PathBuf },
    /// A package manifest has no string package name.
    #[error("no `package.name` key")]
    MissingPackageName,
    /// Coverage records name sources outside the measured package.
    #[error("outside the covered sources: {}", .paths.join(", "))]
    CoverageOutside { paths: Vec<String> },
    /// Sources are absent from the coverage report.
    #[error("not in the coverage report: {}", .paths.join(", "))]
    CoverageMissing { paths: Vec<String> },
    /// A requested SystemC action is unknown.
    #[error("invalid SystemC action")]
    SystemcAction { action: String },
    /// A positive cycle count was required.
    #[error("{task}cycle count must be a positive integer")]
    PositiveCycles { task: &'static str },
    /// RTL checking requires a positive cycle count.
    #[error("cycles must be a positive integer")]
    SvCycles,
    /// A model comparison found differing traces.
    #[error("{mismatches} of {comparisons} model comparisons differ")]
    ModelMismatch {
        mismatches: usize,
        comparisons: usize,
    },
    /// A compiler returned an invalid version string.
    #[error("invalid GCC version: {version}")]
    GccVersion { version: String },
    /// A compiler did not return the expected version field.
    #[error("{field}")]
    MissingCompilerField { field: &'static str },
    /// A matrix row name is unknown.
    #[error("unknown compiler matrix row {name:?}")]
    UnknownMatrixRow { name: String },
    /// A matrix row's compiler or preparation arguments do not match its definition.
    #[error("invalid compiler matrix row")]
    InvalidMatrixRow,
    /// A matrix run did not produce consistent results.
    #[error("compiler matrix failed; see logs in {}", .directory.display())]
    MatrixFailed { directory: PathBuf },
    /// A header violates the header guard policy.
    #[error("{}", .violations.join("\n"))]
    HeaderGuards { violations: Vec<String> },
    /// A compiler family is unsupported.
    #[error("{compiler}: not gcc or clang")]
    CompilerFamily { compiler: String },
    /// A compiler is older than its supported minimum.
    #[error("{compiler}: {family} {version} is older than the minimum {minimum}")]
    CompilerVersion {
        compiler: String,
        family: String,
        version: u32,
        minimum: u32,
    },
    /// A scenario row was empty.
    #[error("scenario list contains an empty row")]
    EmptyScenario,
    /// A scenario did not list any widths.
    #[error("scenario {scenario:?} has no widths")]
    ScenarioWidths { scenario: String },
    /// An HDL source path lacks its module name.
    #[error("{description}")]
    MissingModuleName { description: &'static str },
    /// A design uses a forbidden falling clock edge.
    #[error("negedge found in {name} output at {}:{line}: all state changes must be on posedge clk", .path.display())]
    HdlNegedge {
        name: String,
        path: PathBuf,
        line: usize,
    },
    /// An RTL design uses a forbidden falling clock edge.
    #[error("negedge found in {}: state changes must use posedge clk", .path.display())]
    RtlNegedge { path: PathBuf },
    /// A source transformation did not find exactly one expected fragment.
    #[error("expected exactly one {fragment:?}")]
    ReplacementCount { fragment: String, count: usize },
    /// A simulation did not print its expected pass marker.
    #[error("missing {expected:?} in {}", .log.display())]
    MissingPassMarker { expected: String, log: PathBuf },
    /// The Arty testbench did not report success.
    #[error("Arty A7 testbench did not pass")]
    ArtyTestFailed,
    /// A simulator did not print PASS.
    #[error("{} did not print PASS:\n{stdout}\n{stderr}", .binary.display())]
    SimulationFailed {
        binary: PathBuf,
        stdout: String,
        stderr: String,
    },
    /// A trace testbench did not report success.
    #[error("{bench} testbench did not print PASS for {name}:\n{stdout}")]
    TraceTestFailed {
        bench: &'static str,
        name: String,
        stdout: String,
    },
    /// A mutation was not rejected in the expected way.
    #[error("L2<L3 mutant did not fail exclusively on tb_hier_bad_order: {stderr}")]
    MutationAccepted { status: ExitStatus, stderr: String },
    /// A model returned an unexpected status.
    #[error("unexpected Rust exit status {status} (expected {expected}): {stderr}")]
    ModelStatus {
        status: ExitStatus,
        expected: i32,
        stderr: String,
    },
    /// Simulation runs differed from the reference model.
    #[error("{failures} mismatches in {runs} runs")]
    SimulationMismatch { failures: usize, runs: usize },
    /// No example listings were found.
    #[error("no examples/*.hex files found")]
    NoExamples,
    /// A registered live-refill example lost the memory prerequisite that defines its category.
    #[error("model-only example {} must use memory for its uncached live-refill prerequisite", .path.display())]
    ModelOnlyExampleWithoutMemory { path: PathBuf },
    /// No eTPU input vectors were found.
    #[error("no eTPU vectors in {}", .directory.display())]
    NoEtpuVectors { directory: PathBuf },
    /// Required SRAM simulation models are absent.
    #[error("missing SRAM simulation models under {}; install the Tiny Tapeout PDK first", .directory.display())]
    MissingSramModels { directory: PathBuf },
    /// OCaml line coverage is incomplete.
    #[error("OCaml coverage below 100%")]
    OcamlCoverage,
    /// OCaml branch coverage is incomplete.
    #[error("OCaml coverage: points with a zero count")]
    OcamlZeroCounts,
    /// An existing virtual environment has no Python executable.
    #[error("venv exists without an executable Python: {} (set TT_VENV_DIR to a new path)", .path.display())]
    InvalidVenv { path: PathBuf },
    /// A Tiny Tapeout build would overwrite an existing directory.
    #[error("build directory already exists: {} (move it aside before rebuilding)", .path.display())]
    BuildDirectoryExists { path: PathBuf },
    /// No submission is available for precheck.
    #[error("no submission in {}: run the build stage first", .path.display())]
    MissingSubmission { path: PathBuf },
    /// Vivado's installation has not been configured.
    #[error("set VIVADO_ROOT to the Vivado installation directory")]
    MissingVivadoRoot,
    /// Vivado's executable is absent.
    #[error("Vivado executable not found: {}", .path.display())]
    MissingVivado { path: PathBuf },
    /// No program listing was supplied to the loader.
    #[error(
        "usage: cargo xtask fpga-load [--port PORT] [--efpga BRIDGE=FILE]... [--view N] [--dump FILE] <program>"
    )]
    MissingProgram,
    /// A loader option requires a value.
    #[error("{option} requires a value")]
    MissingOptionValue { option: String },
    /// An option was supplied another option instead of a value.
    #[error("{option} requires a value, not {value:?}")]
    InvalidOptionValue { option: String, value: String },
    /// The requested display view is out of range.
    #[error("--view takes 0 to 15")]
    ViewRange { value: u8 },
    /// An eFPGA bridge specification is malformed.
    #[error("--efpga takes BRIDGE=FILE with BRIDGE 0 to 3, not {value:?}")]
    EfpgaOption { value: String },
    /// The loader option is unknown.
    #[error("unknown fpga-load option {argument:?}")]
    UnknownLoadOption { argument: String },
    /// More than one program listing was supplied.
    #[error("expected only one program listing")]
    MultiplePrograms,
    /// A loader word exceeds the target bit width.
    #[error("{}:{line}: {word} does not fit in {bits} bits", .path.display())]
    WordRange {
        path: PathBuf,
        line: usize,
        word: String,
        bits: u8,
    },
    /// A loader program exceeds instruction memory.
    #[error("{}: {words} words, but the IMEM holds {capacity}", .path.display())]
    ProgramSize {
        path: PathBuf,
        words: usize,
        capacity: usize,
    },
    /// An eFPGA configuration has the wrong length.
    #[error("{}: {bytes} bytes, but an eFPGA chain takes {expected}", .path.display())]
    EfpgaSize {
        path: PathBuf,
        bytes: usize,
        expected: usize,
    },
    /// An FPGA test program exceeds instruction memory.
    #[error("{} exceeds IMEM capacity", .path.display())]
    ImemCapacity { path: PathBuf },
    /// An RTL simulation listing exceeds instruction memory.
    #[error("listing exceeds {capacity} words")]
    ListingCapacity { capacity: usize },
}

/// The result of a repository task.
pub type Result<T> = std::result::Result<T, Error>;

/// Formats the cause chain at a logging edge without changing the propagated error.
pub(crate) fn format_error_chain(error: &dyn std::error::Error) -> String {
    let mut messages = Vec::new();
    let mut current = Some(error);
    while let Some(cause) = current {
        messages.push(cause.to_string());
        current = cause.source();
    }
    // Typed wrapper variants can display the same message as their concrete cause.
    messages.dedup();
    messages.join(": ")
}

/// Adds operation context without erasing the concrete source error.
pub(crate) trait Context<T> {
    fn context(self, context: impl Into<String>) -> Result<T>;
    fn with_context(self, context: impl FnOnce() -> String) -> Result<T>;
}

impl<T, E> Context<T> for std::result::Result<T, E>
where
    Error: From<E>,
{
    fn context(self, context: impl Into<String>) -> Result<T> {
        self.with_context(|| context.into())
    }

    fn with_context(self, context: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|source| Error::Context {
            context: context(),
            source: Box::new(Error::from(source)),
        })
    }
}

#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Launch one bounded LibreLane stage at a time (Python stdlib only).

Generate configs separately with configure.py <stage> (or all). Its
staged_flow_class() API preserves the custom floorplan fences. This
script never generates or edits configs/RTL. --dry-run never starts a
container or writes files. Actual execution requires --confirm-ready
from the coordinator. Writable artifacts live in target/tmp/staged-run/.

Placement metrics are progress evidence, NOT a signoff pass.
"""

import argparse
import fcntl
import hashlib
import importlib
import json
import logging
import math
import os
import re
import shutil
import signal
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- bounded argv, never a shell.
import sys
import time
import uuid
from collections.abc import (
    Callable,
    Mapping,
    Sequence,
)
from concurrent.futures import ThreadPoolExecutor
from contextlib import suppress
from dataclasses import dataclass
from datetime import (
    UTC,
    datetime,
)
from pathlib import Path
from types import (
    FrameType,
    MappingProxyType,
)
from typing import (
    ClassVar,
    NoReturn,
    Protocol,
    TypeAlias,
    TypedDict,
    cast,
)

ROOT = Path(__file__).resolve().parents[3]
STAGES = ("cpu", "bridge", "etpu", "full")
# Repo's 3.1.0.dev8 image, pinned to its inspected repository digest.
IMAGE = (
    "ghcr.io/librelane/librelane@sha256:"
    "84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa"
)
GIB = 1024**3
MIN_FREE = 4 * GIB
HEADROOM = 4 * GIB
MIN_CONTAINER_MEMORY = 256 * 1024**2
MAX_TIMEOUT = 1200
MAX_EXIT_CODE = 255
THREAD_ENV = MappingProxyType(
    dict.fromkeys(
        (
            "MAX_CORES",
            "_OPENLANE_MAX_CORES",
            "OMP_NUM_THREADS",
            "OMP_THREAD_LIMIT",
            "OPENBLAS_NUM_THREADS",
            "MKL_NUM_THREADS",
            "NUMEXPR_NUM_THREADS",
            "VECLIB_MAXIMUM_THREADS",
            "BLIS_NUM_THREADS",
            "RAYON_NUM_THREADS",
        ),
        "4",
    )
)
# Exact IDs checked against LibreLane; stop before routing and signoff.
STEPS = (
    "Verilator.Lint",
    "Checker.LintTimingConstructs",
    "Checker.LintErrors",
    "Checker.LintWarnings",
    "Yosys.JsonHeader",
    "Yosys.Synthesis",
    "Checker.YosysUnmappedCells",
    "Checker.YosysSynthChecks",
    "Checker.NetlistAssignStatements",
    "OpenROAD.CheckSDCFiles",
    "OpenROAD.CheckMacroInstances",
    "OpenROAD.STAPrePNR",
    "OpenROAD.Floorplan",
    "OpenROAD.DumpRCValues",
    "Odb.CheckMacroAntennaProperties",
    "Odb.SetPowerConnections",
    "Odb.ManualMacroPlacement",
    "OpenROAD.CutRows",
    "OpenROAD.TapEndcapInsertion",
    "Odb.AddPDNObstructions",
    "OpenROAD.GeneratePDN",
    "Odb.RemovePDNObstructions",
    "Odb.AddRoutingObstructions",
    "OpenROAD.GlobalPlacementSkipIO",
    "OpenROAD.IOPlacement",
    "Odb.CustomIOPlacement",
    "Odb.ApplyDEFTemplate",
    "OpenROAD.GlobalPlacement",
    "Odb.WriteVerilogHeader",
    "Checker.PowerGridViolations",
    "OpenROAD.STAMidPNR",
    "OpenROAD.RepairDesignPostGPL",
    "Odb.ManualGlobalPlacement",
    "OpenROAD.DetailedPlacement",
)
PLACEMENT = re.compile(r"^\d+-openroad-detailedplacement$")
DISCLAIMER = (
    "Placement progress only; no DRC, LVS, timing closure, "
    "or signoff pass is claimed."
)
_LOGGER = logging.getLogger(__name__)
JsonValue: TypeAlias = (
    str
    | int
    | float
    | bool
    | list["JsonValue"]
    | dict[str, "JsonValue"]
    | None
)


class RunError(Exception):
    """Report a staged-run failure without losing its cause."""


class MissingConfigError(RunError):
    """Report a config that must be generated before launching."""

    def __init__(self, path: Path) -> None:
        """Include the missing path and generation instructions."""
        super().__init__(
            f"Missing generated config: {path}. Generate configs separately; "
            "consult scripts/librelane/staged/configure.py --help "
            "when available."
        )


class ConfigShapeError(RunError):
    """Report a generated config without its required design name."""

    def __init__(self, path: Path) -> None:
        """Identify the config that lacks a design name."""
        super().__init__(f"Config must be an object with DESIGN_NAME: {path}")


class JsonObjectError(RunError):
    """Report a non-object where a JSON object is required."""

    def __init__(self) -> None:
        """Explain the required JSON shape."""
        super().__init__("Expected a JSON object.")


class UnsupportedFlowError(RunError):
    """Reject flows outside the validated placement sequence."""

    def __init__(self) -> None:
        """Name the supported generated flows."""
        super().__init__(
            "Only Classic or configure.py's StagedClassic flow is supported."
        )


class MissingStageInputError(RunError):
    """Report an absent generated stage input."""

    def __init__(self, path: Path) -> None:
        """Identify the missing hook or manifest."""
        super().__init__(f"Missing generated stage input: {path}")


class StaleManifestError(RunError):
    """Report source contents that no longer match their manifest."""

    def __init__(self, source: str) -> None:
        """Identify the source whose fingerprint changed."""
        super().__init__(
            f"Generated manifest is stale; source changed: {source}"
        )


class DiskPreflightError(RunError):
    """Report insufficient free space on the output filesystem."""

    def __init__(self, free: int) -> None:
        """Include measured free bytes and the required disk budget."""
        super().__init__(
            f"Disk preflight: {free / GIB:.2f} GiB free; need at least 4 GiB."
        )


class MemoryPreflightError(RunError):
    """Report insufficient memory after preserving host headroom."""

    def __init__(self, available: int) -> None:
        """Include available bytes and the host-headroom requirement."""
        super().__init__(
            f"Memory preflight: {available / GIB:.2f} GiB available; "
            "need 4 GiB headroom plus at least 256 MiB for the container."
        )


class ImageUnavailableError(RunError):
    """Report a failed local image inspection without pulling images."""

    def __init__(self, error: OSError | subprocess.SubprocessError) -> None:
        """Include inspection details alongside the chained cause."""
        super().__init__(
            f"Pinned Docker image unavailable (no auto-pull/install): {error}"
        )


class ImageDigestError(RunError):
    """Reject an inspected image without the pinned digest."""

    def __init__(self) -> None:
        """Explain the failed image-integrity check."""
        super().__init__(
            "Docker inspect did not confirm the pinned image digest."
        )


class MissingReceiptError(RunError):
    """Report missing evidence for a prerequisite stage."""

    def __init__(self, stage: str) -> None:
        """Identify the stage with no archived receipt."""
        super().__init__(f"No run receipt for stage {stage}.")


class PriorStageError(RunError):
    """Reject stale or unsuccessful prerequisite placement evidence."""

    def __init__(self, stage: str, prior: str, path: Path) -> None:
        """Identify the blocked stage and prerequisite evidence."""
        super().__init__(
            f"Stage {stage} blocked: latest {prior} run must have rc=0, "
            "completed DetailedPlacement with zero reported legalization "
            "violations, zero reported power-grid violations, and an "
            f"unchanged generated config. Inspect {path}"
        )


class WorkerLaunchError(RunError):
    """Reject an internal worker outside a confirmed Docker launch."""

    def __init__(self) -> None:
        """Explain the worker's launcher-only precondition."""
        super().__init__(
            "Internal flow worker requires the confirmed Docker launcher."
        )


class WorkerDirectoryError(RunError):
    """Reject worker directories that could overwrite artifacts."""

    def __init__(self) -> None:
        """Describe the required empty flow-directory location."""
        super().__init__(
            "Worker requires a new, empty flow directory under "
            "staged-run/runs/<stage>."
        )


class FlowStepsError(RunError):
    """Reject a LibreLane version with unvalidated placement steps."""

    def __init__(self) -> None:
        """Explain the mismatched pinned flow sequence."""
        super().__init__(
            "Pinned flow step IDs differ from validated placement stop IDs."
        )


class LaunchDisabledError(RunError):
    """Require coordinator confirmation before any launch work."""

    def __init__(self) -> None:
        """Describe confirmation and the read-only alternative."""
        super().__init__(
            "Launch disabled: coordinator must confirm configs/RTL readiness "
            "with --confirm-ready. Use --dry-run for read-only planning."
        )


class MissingPdkError(RunError):
    """Report an absent process design kit."""

    def __init__(self, pdk: Path) -> None:
        """Identify the PDK root missing the required process."""
        super().__init__(f"PDK missing ihp-sg13cmos5l: {pdk}")


class ConcurrentRunError(RunError):
    """Reject concurrent flows sharing the staged-run scratch area."""

    def __init__(self) -> None:
        """Explain that another process holds the active-run lock."""
        super().__init__(
            "Another staged run is active; refusing concurrent flows."
        )


class InputsChangedError(RunError):
    """Reject inputs that changed while waiting for the launch lock."""

    def __init__(self) -> None:
        """Explain why generation must finish before retrying."""
        super().__init__(
            "Inputs changed during preflight; "
            "retry after generation completes."
        )


class RunInterruptedError(RunError, InterruptedError):
    """Carry an operating-system signal through bounded cleanup."""

    def __init__(self, signum: int) -> None:
        """Include the signal number that interrupted execution."""
        super().__init__(f"Received signal {signum}")


class TimeoutArgumentError(argparse.ArgumentTypeError):
    """Explain timeout bounds while retaining argparse handling."""

    def __init__(self, *, integer: bool = False) -> None:
        """Distinguish invalid syntax from out-of-range values."""
        qualifier = "an integer in" if integer else "in"
        super().__init__(f"timeout must be {qualifier} 1..1200 seconds")


class Resources(TypedDict):
    """Describe the preflight byte budgets recorded in each receipt."""

    disk_free_bytes: int
    memory_available_bytes: int
    memory_limit_bytes: int
    memory_headroom_bytes: int


class Metrics(TypedDict):
    """Describe diagnostic and completed-placement metric artifacts."""

    last_metrics: dict[str, JsonValue]
    last_metrics_source: str | None
    placement_metrics: dict[str, JsonValue]
    placement_metrics_source: str | None


class _Arguments(argparse.Namespace):
    stage: str
    to: str
    timeout: int
    dry_run: bool
    status: bool
    confirm_ready: bool
    worker_flow_dir: Path | None


class _Step(Protocol):
    id: str


class _Flow(Protocol):
    def start(
        self,
        *,
        tag: str,
        to: str,
        _force_run_dir: str,
        overwrite: bool,
    ) -> object: ...


class _FlowClass(Protocol):
    Steps: Sequence[_Step]

    def __call__(
        self,
        config: str,
        *,
        pdk_root: str,
        pdk: str,
        config_override_strings: list[str],
    ) -> _Flow: ...


class _FlowFactory(Protocol):
    def get(self, name: str) -> _FlowClass: ...


class _FlowRegistry(Protocol):
    factory: ClassVar[_FlowFactory]


@dataclass(frozen=True, slots=True, kw_only=True)
class _Plan:
    config: Path
    inputs: dict[str, str]
    pdk: Path
    job: Path
    name: str
    image_id: str
    # Execution fills the JSON receipt without changing the launch plan.
    receipt: dict[str, object]


def read_json(path: Path) -> JsonValue:
    """Read JSON, propagating filesystem and decoding errors."""
    with path.open(encoding="utf-8") as stream:
        return cast("JsonValue", json.load(stream))


def _json_object(value: object) -> dict[str, JsonValue]:
    if not isinstance(value, dict):
        raise JsonObjectError
    # JSON decoding guarantees string keys and recursively JSON values.
    return cast("dict[str, JsonValue]", value)


def clean_json(value: object) -> object:
    """Convert LibreLane's nonfinite floats to portable JSON strings."""
    if isinstance(value, float) and not math.isfinite(value):
        return str(value)
    if isinstance(value, dict):
        items = cast("dict[object, object]", value)
        return {key: clean_json(item) for key, item in items.items()}
    if isinstance(value, list):
        elements = cast("list[object]", value)
        return [clean_json(item) for item in elements]
    return value


def dump_json(value: object) -> str:
    """Serialize portable JSON, rejecting unsupported values."""
    return json.dumps(
        clean_json(value), indent=2, sort_keys=True, allow_nan=False
    )


def save_receipt(path: Path, receipt: Mapping[str, object]) -> None:
    """Save a receipt atomically or propagate the failure."""
    temporary = path.with_suffix(".tmp")
    temporary.write_text(dump_json(receipt) + "\n", encoding="utf-8")
    temporary.replace(path)


def fingerprint(path: Path) -> str:
    """Hash file contents with SHA-256; propagate filesystem errors."""
    return hashlib.sha256(path.read_bytes()).hexdigest()


def config_path(root: Path, stage: str) -> Path:
    """Locate a generated config without creating directories."""
    return root / "target" / "brick-stages" / stage / "config.json"


def check_config(path: Path) -> str:
    """Validate a generated config and sources, or raise RunError."""
    if not path.is_file():
        raise MissingConfigError(path)
    config = read_json(path)
    if not isinstance(config, dict) or not config.get("DESIGN_NAME"):
        raise ConfigShapeError(path)
    meta = config.get("meta", {})
    if not isinstance(meta, dict):
        raise UnsupportedFlowError
    flow_name = meta.get("flow", "Classic")
    if (
        not isinstance(flow_name, str)
        or flow_name not in {"Classic", "StagedClassic"}
        or meta.get("substituting_steps")
    ):
        raise UnsupportedFlowError
    if meta.get("flow") == "StagedClassic":
        for name in ("floorplan-wrapper.tcl", "regions.tcl", "manifest.json"):
            if not (path.parent / name).is_file():
                raise MissingStageInputError(path.parent / name)
        manifest = _json_object(read_json(path.parent / "manifest.json"))
        for source, expected in _json_object(
            manifest["source_sha256"]
        ).items():
            if fingerprint(Path(source)) != expected:
                raise StaleManifestError(source)
    return fingerprint(path)


def input_fingerprints(path: Path) -> dict[str, str]:
    """Bind prior evidence to generated hooks and source manifests."""
    paths = [path]
    manifest_path = path.parent / "manifest.json"
    if manifest_path.is_file():
        manifest = _json_object(read_json(manifest_path))
        paths.extend(
            [
                manifest_path,
                path.parent / "floorplan-wrapper.tcl",
                path.parent / "regions.tcl",
            ]
        )
        paths.extend(
            Path(source)
            for source in _json_object(manifest.get("source_sha256", {}))
        )
        paths.extend(
            [
                ROOT / "scripts/librelane/staged/configure.py",
                Path(__file__).resolve(),
            ]
        )
    return {str(source): fingerprint(source) for source in paths}


def _cgroup_remaining(path: Path, files: tuple[str, str]) -> int | None:
    limit, current = (path / name for name in files)
    if not (limit.is_file() and current.is_file()):
        return None
    text = limit.read_text(encoding="utf-8").strip()
    if text == "max":
        return None
    return max(0, int(text) - int(current.read_text(encoding="utf-8")))


def _cgroup_v2_memory(cgroup: Path, available: int) -> int:
    paths = {cgroup}
    for line in (
        Path("/proc/self/cgroup").read_text(encoding="utf-8").splitlines()
    ):
        if line.startswith("0::"):
            candidate = cgroup / line[3:].lstrip("/")
            if ".." not in candidate.parts:
                paths.update([candidate, *candidate.parents])
    remaining = available
    for path in paths:
        if path != cgroup and cgroup not in path.parents:
            continue
        budget = _cgroup_remaining(path, ("memory.max", "memory.current"))
        if budget is not None:
            remaining = min(remaining, budget)
    return remaining


def _cgroup_v1_memory(cgroup: Path, available: int) -> int:
    remaining = available
    for line in (
        Path("/proc/self/cgroup").read_text(encoding="utf-8").splitlines()
    ):
        _, controllers, relative = line.split(":", 2)
        if "memory" not in controllers.split(","):
            continue
        base = cgroup / "memory"
        candidate = base / relative.lstrip("/")
        if ".." in candidate.parts:
            continue
        for path in (candidate, *candidate.parents):
            if path != base and base not in path.parents:
                continue
            budget = _cgroup_remaining(
                path, ("memory.limit_in_bytes", "memory.usage_in_bytes")
            )
            if budget is not None:
                remaining = min(remaining, budget)
    return remaining


def available_memory() -> int:
    """Bound MemAvailable by cgroup v1/v2 limits and ancestors."""
    fields = dict(
        line.split(":", 1)
        for line in Path("/proc/meminfo")
        .read_text(encoding="utf-8")
        .splitlines()
    )
    available = int(fields["MemAvailable"].split()[0]) * 1024
    cgroup = Path("/sys/fs/cgroup")
    return _cgroup_v1_memory(cgroup, _cgroup_v2_memory(cgroup, available))


def preflight(root: Path) -> Resources:
    """Check disk and memory budgets without creating directories."""
    # Account for symlinks when locating the output filesystem.
    disk_path = root / "target" / "tmp" / "staged-run"
    while not disk_path.exists():
        disk_path = disk_path.parent
    free = shutil.disk_usage(disk_path).free
    available = available_memory()
    if free < MIN_FREE:
        raise DiskPreflightError(free)
    budget = available - HEADROOM
    if budget < MIN_CONTAINER_MEMORY:
        raise MemoryPreflightError(available)
    return {
        "disk_free_bytes": free,
        "memory_available_bytes": available,
        "memory_limit_bytes": budget,
        "memory_headroom_bytes": HEADROOM,
    }


def inspect_image() -> str:
    """Inspect the pinned local image or raise RunError; never pull."""
    try:
        result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- fixed argv, no shell.
            # Preserve lookup of the host's Docker CLI on PATH.
            ["docker", "image", "inspect", IMAGE],  # ruff: ignore[start-process-with-partial-path]
            check=True,
            capture_output=True,
            text=True,
            timeout=15,
        )
    except (OSError, subprocess.SubprocessError) as error:
        raise ImageUnavailableError(error) from error
    images = cast("list[JsonValue]", json.loads(result.stdout))
    image = _json_object(images[0])
    if IMAGE not in cast("list[JsonValue]", image.get("RepoDigests", [])):
        raise ImageDigestError
    return cast("str", image["Id"])


def artifact_order(path: Path, flow: Path) -> tuple[int, int, str]:
    """Order artifacts by step ordinal, then mtime and relative path."""
    relative = path.relative_to(flow)
    ordinal = 0
    for part in relative.parts[:-1]:
        match = re.match(r"^(\d+)-", part)
        if match:
            ordinal = int(match[1])
            break
    return ordinal, path.stat().st_mtime_ns, str(relative)


def _completed_placement(
    path: Path, data: Mapping[str, JsonValue], metrics: Mapping[str, JsonValue]
) -> bool:
    # Require a completed legalization state with an emitted database.
    if path.name != "state_out.json" or not PLACEMENT.fullmatch(
        path.parent.name
    ):
        return False
    area = metrics.get("design__instance__area")
    odb = data.get("odb")
    return (
        isinstance(area, (int, float))
        and math.isfinite(area)
        and area > 0
        and isinstance(odb, str)
        and Path(odb).is_file()
    )


def collect_metrics(flow: Path) -> Metrics:
    """Collect progress evidence, logging unreadable artifacts."""
    result: Metrics = {
        "last_metrics": {},
        "last_metrics_source": None,
        "placement_metrics": {},
        "placement_metrics_source": None,
    }
    if not flow.is_dir():
        return result
    files = set(flow.rglob("state_out.json")) | set(
        flow.rglob("*metrics*.json")
    )
    for path in sorted(files, key=lambda item: artifact_order(item, flow)):
        try:
            data = read_json(path)
        except (OSError, ValueError) as error:
            _LOGGER.warning("Skipping unreadable metrics %s: %s", path, error)
            continue
        if not isinstance(data, dict):
            continue
        metrics = (
            data.get("metrics", {})
            if path.name == "state_out.json"
            else data.get("metrics", data)
        )
        if not isinstance(metrics, dict) or not metrics:
            continue
        result["last_metrics"] = metrics
        result["last_metrics_source"] = str(path)
        if _completed_placement(path, data, metrics):
            result["placement_metrics"] = metrics
            result["placement_metrics_source"] = str(path)
    return result


def _zero_count(value: object) -> bool:
    # bool is an int subclass, but it is not a reported numeric counter.
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
        and value == 0
    )


def successful_placement(
    receipt: Mapping[str, object], metrics: Mapping[str, object]
) -> bool:
    """Require completed placement and zero legalization/PDN errors."""
    if not (
        receipt.get("status") == "succeeded"
        and receipt.get("rc") == 0
        and not receipt.get("timed_out")
        and metrics["placement_metrics_source"]
    ):
        return False
    placement = _json_object(metrics["placement_metrics"])
    # Missing counters are unknown, not evidence of legalization.
    for counter in (
        "design__violations",
        "design__power_grid_violation__count",
    ):
        if not _zero_count(placement.get(counter)):
            return False
    for key, value in placement.items():
        normalized = key.lower()
        # Honor explicit errors, not configured padding widths.
        is_violation = (
            normalized == "design__violations"
            or "overlap" in normalized
            or normalized.startswith("design__power_grid_violation__count")
            or (
                "padding" in normalized
                and any(
                    token in normalized
                    for token in ("count", "violation", "error")
                )
            )
        )
        if is_violation and not _zero_count(value):
            return False
    return True


def latest_receipt(
    scratch: Path, stage: str
) -> tuple[Path, dict[str, object]]:
    """Read the latest receipt, or raise RunError if none exists."""
    receipts = sorted((scratch / "runs" / stage).glob("*/receipt.json"))
    if not receipts:
        raise MissingReceiptError(stage)
    path = receipts[-1]
    return path, dict(_json_object(read_json(path)))


def check_prior(root: Path, scratch: Path, stage: str) -> dict[str, str]:
    """Require unchanged success evidence for prerequisite stages."""
    evidence = {}
    for prior in STAGES[: STAGES.index(stage)]:
        path, receipt = latest_receipt(scratch, prior)
        metrics = collect_metrics(path.parent / "flow")
        config = config_path(root, prior)
        if not (
            successful_placement(receipt, metrics)
            and config.is_file()
            and receipt.get("config_sha256") == fingerprint(config)
            and (
                not receipt.get("input_sha256")
                or receipt["input_sha256"] == input_fingerprints(config)
            )
        ):
            raise PriorStageError(stage, prior, path)
        evidence[prior] = str(path)
    return evidence


# Preserve the existing named-options API instead of bundling arguments.
def docker_argv(  # ruff: ignore[too-many-arguments] -- preserve named-options API.
    *,
    root: Path,
    pdk: Path,
    job: Path,
    name: str,
    image_id: str,
    stage: str,
    to: str,
    resources: Resources,
) -> list[str]:
    """Build shell-free Docker argv with bounded memory and threads."""
    argv = [
        "docker",
        "run",
        "--rm",
        "--pull=never",
        "--name",
        name,
        "--user",
        f"{os.getuid()}:{os.getgid()}",
        "--cpus",
        "4",
        "--memory",
        str(resources["memory_limit_bytes"]),
        "--memory-swap",
        str(resources["memory_limit_bytes"]),
        "-v",
        f"{root}:{root}",
    ]
    if not pdk.is_relative_to(root):
        argv.extend(["-v", f"{pdk}:{pdk}:ro"])
    argv.extend(["-w", str(root)])
    environment = {
        **THREAD_ENV,
        "HOME": str(job / "home"),
        "TMPDIR": str(job / "tmp"),
        "PDK_ROOT": str(pdk),
        "STAGED_RUN_CONTAINER": "1",
        "PYTHONDONTWRITEBYTECODE": "1",
    }
    for key, value in environment.items():
        argv.extend(["-e", f"{key}={value}"])
    argv.extend(
        [
            image_id,
            "python3",
            "-B",
            str(root / "scripts/librelane/staged/run.py"),
            "--stage",
            stage,
            "--to",
            to,
            "--confirm-ready",
            "--_flow-dir",
            str(job / "flow"),
        ]
    )
    return argv


def _flow_class(path: Path) -> _FlowClass:
    config = _json_object(read_json(path))
    if _json_object(config.get("meta", {})).get("flow") == "StagedClassic":
        factory = cast(
            "Callable[[], _FlowClass]",
            importlib.import_module("configure").staged_flow_class,
        )
        return factory()
    registry = cast(
        "type[_FlowRegistry]", importlib.import_module("librelane.flows").Flow
    )
    return registry.factory.get("Classic")


def container_worker(args: _Arguments) -> int:
    """Run in the confirmed container without regenerating configs."""
    if not args.confirm_ready or os.environ.get("STAGED_RUN_CONTAINER") != "1":
        raise WorkerLaunchError
    if args.worker_flow_dir is None:
        raise WorkerDirectoryError
    flow_dir = args.worker_flow_dir.resolve(strict=True)
    parent = ROOT / "target/tmp/staged-run/runs" / args.stage
    if (
        flow_dir.name != "flow"
        or flow_dir.parent.parent != parent.resolve()
        or any(flow_dir.iterdir())
    ):
        raise WorkerDirectoryError
    path = config_path(ROOT, args.stage)
    check_config(path)
    # Set limits before imports; MAX_CORES is not a config variable.
    # Match --jobs via set_tpe and cap explicit tool settings as well.
    os.environ.update(THREAD_ENV)
    set_tpe = cast(
        "Callable[[ThreadPoolExecutor], None]",
        importlib.import_module("librelane.common").set_tpe,
    )
    with ThreadPoolExecutor(max_workers=4) as executor:
        set_tpe(executor)
        flow_class = _flow_class(path)
        actual = tuple(step.id for step in flow_class.Steps)
        if actual[: len(STEPS)] != STEPS:
            raise FlowStepsError
        flow = flow_class(
            str(path),
            pdk_root=os.environ["PDK_ROOT"],
            pdk="ihp-sg13cmos5l",
            config_override_strings=["OPENROAD_THREADS=4", "STA_THREADS=4"],
        )
        flow.start(
            tag=flow_dir.parent.name,
            to=args.to,
            _force_run_dir=str(flow_dir),
            overwrite=False,
        )
    return 0


def stop_container(name: str) -> dict[str, object]:
    """Attempt bounded daemon cleanup and record its result."""
    # Killing only the CLI does not kill a daemon-managed container.
    try:
        result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- argv, no shell.
            # Preserve host Docker CLI lookup via PATH during cleanup.
            ["docker", "rm", "--force", name],  # ruff: ignore[start-process-with-partial-path]
            check=False,  # Nonzero cleanup status is preserved in the receipt.
            capture_output=True,
            text=True,
            timeout=15,
        )
    except (OSError, subprocess.SubprocessError) as error:
        # Best-effort cleanup must not hide the original run failure.
        return {"rc": None, "error": str(error)}
    else:
        return {
            "rc": result.returncode,
            "output": (result.stdout + result.stderr).strip(),
        }


def interrupt(signum: int, frame: FrameType | None) -> NoReturn:
    """Raise a typed interruption to allow receipt finalization."""
    raise RunInterruptedError(signum)


def _finish_client(
    process: subprocess.Popen[bytes], receipt: dict[str, object]
) -> None:
    if process.poll() is not None:
        return
    # Best-effort cleanup: the client may exit between poll and killpg.
    with suppress(ProcessLookupError):
        os.killpg(process.pid, signal.SIGKILL)
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        receipt["client_cleanup_error"] = (
            "Docker CLI did not exit after SIGKILL"
        )


def execute(
    *,
    argv: Sequence[str],
    job: Path,
    receipt: dict[str, object],
    timeout: int,
    name: str,
) -> int:
    """Execute bounded Docker work, saving status after interruption."""
    receipt_path = job / "receipt.json"
    started = time.monotonic()
    process: subprocess.Popen[bytes] | None = None
    handlers = {
        sig: signal.signal(sig, interrupt)
        for sig in (signal.SIGINT, signal.SIGTERM)
    }
    save_receipt(receipt_path, receipt)
    try:
        with (job / "docker.log").open("xb") as log:
            # Docker argv is passed directly, never through a shell.
            process = subprocess.Popen(  # ruff: ignore[subprocess-without-shell-equals-true]
                argv,
                stdout=log,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        rc = process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        receipt.update(status="timed_out", timed_out=True, rc=124)
    except (KeyboardInterrupt, InterruptedError) as error:
        receipt.update(status="interrupted", rc=130, error=str(error))
    except OSError as error:
        receipt.update(status="failed", rc=127, error=str(error))
    else:
        receipt.update(
            docker_rc=rc, rc=rc, status="succeeded" if rc == 0 else "failed"
        )
    finally:
        # A second signal must not interrupt bounded daemon cleanup.
        for sig in handlers:
            signal.signal(sig, signal.SIG_IGN)
        if receipt["status"] != "succeeded":
            receipt["container_cleanup"] = stop_container(name)
        if process is not None:
            _finish_client(process, receipt)
            receipt["docker_rc"] = process.returncode
        receipt.update(
            finished_at=datetime.now(UTC).isoformat(),
            elapsed_seconds=round(time.monotonic() - started, 3),
        )
        receipt.update(collect_metrics(job / "flow"))
        receipt["placement_successful"] = successful_placement(
            receipt, receipt
        )
        save_receipt(receipt_path, receipt)
        for sig, handler in handlers.items():
            signal.signal(sig, handler)
    return cast("int", receipt["rc"])


def timeout_arg(text: str) -> int:
    """Parse a bounded timeout or raise argparse's typed error."""
    try:
        value = int(text)
    except ValueError as error:
        raise TimeoutArgumentError(integer=True) from error
    if not 1 <= value <= MAX_TIMEOUT:
        raise TimeoutArgumentError
    return value


def parser() -> argparse.ArgumentParser:
    """Build the CLI parser with exact stage and placement choices."""
    result = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    result.add_argument(
        "--stage",
        required=True,
        choices=STAGES,
        help="execute exactly this one stage",
    )
    result.add_argument(
        "--to",
        choices=STEPS,
        default="OpenROAD.DetailedPlacement",
        help=(
            "exact Classic step ID, at or before DetailedPlacement "
            "(default: %(default)s)"
        ),
    )
    result.add_argument(
        "--timeout",
        type=timeout_arg,
        default=1200,
        help="flow wall-time seconds, 1..1200",
    )
    mode = result.add_mutually_exclusive_group()
    mode.add_argument(
        "--dry-run",
        action="store_true",
        help="preflight and print planned argv; no container or writes",
    )
    mode.add_argument(
        "--status",
        action="store_true",
        help="print latest stage receipt and current on-disk metrics",
    )
    result.add_argument(
        "--confirm-ready",
        action="store_true",
        help=(
            "coordinator confirms generated configs and RTL are ready; "
            "allow launch"
        ),
    )
    result.add_argument(
        "--_flow-dir",
        dest="worker_flow_dir",
        type=Path,
        help=argparse.SUPPRESS,
    )
    return result


def _prepare_plan(root: Path, scratch: Path, args: _Arguments) -> _Plan:
    config = config_path(root, args.stage)
    config_hash = check_config(config)
    inputs = input_fingerprints(config)
    prior = check_prior(root, scratch, args.stage)
    manifest_path = config.parent / "manifest.json"
    manifest = (
        _json_object(read_json(manifest_path))
        if manifest_path.is_file()
        else {}
    )
    pdk = Path(
        cast("str | Path", manifest.get("pdk_root", root / "target" / "pdk"))
    ).resolve(strict=True)
    if not (pdk / "ihp-sg13cmos5l").is_dir():
        raise MissingPdkError(pdk)
    resources = preflight(root)
    image_id = inspect_image()
    tag = (
        datetime.now(UTC).strftime("%Y%m%dT%H%M%S.%fZ")
        + "-"
        + uuid.uuid4().hex[:10]
    )
    job = scratch / "runs" / args.stage / tag
    name = f"ll-staged-{args.stage}-{tag.lower()}"
    command = docker_argv(
        root=root,
        pdk=pdk,
        job=job,
        name=name,
        image_id=image_id,
        stage=args.stage,
        to=args.to,
        resources=resources,
    )
    receipt: dict[str, object] = {
        "schema_version": 1,
        "stage": args.stage,
        "to": args.to,
        "status": "running",
        "rc": None,
        "docker_rc": None,
        "timed_out": False,
        "timeout_seconds": args.timeout,
        "started_at": datetime.now(UTC).isoformat(),
        "docker_argv": command,
        "image": IMAGE,
        "image_id": image_id,
        "pdk_root": str(pdk),
        "config": str(config),
        "config_sha256": config_hash,
        "input_sha256": inputs,
        "prior_receipts": prior,
        "resources": resources,
        "disclaimer": DISCLAIMER,
        "placement_successful": False,
    }
    return _Plan(
        config=config,
        inputs=inputs,
        pdk=pdk,
        job=job,
        name=name,
        image_id=image_id,
        receipt=receipt,
    )


def _launch_plan(root: Path, plan: _Plan, args: _Arguments) -> int:
    # Recheck after locking; an earlier flow may just have completed.
    check_prior(root, root / "target/tmp/staged-run", args.stage)
    resources = preflight(root)
    plan.receipt["resources"] = resources
    command = docker_argv(
        root=root,
        pdk=plan.pdk,
        job=plan.job,
        name=plan.name,
        image_id=plan.image_id,
        stage=args.stage,
        to=args.to,
        resources=resources,
    )
    plan.receipt["docker_argv"] = command
    if input_fingerprints(plan.config) != plan.inputs:
        raise InputsChangedError
    plan.job.parent.mkdir(parents=True, exist_ok=True)
    plan.job.mkdir(exist_ok=False)
    for directory in ("flow", "home", "tmp"):
        (plan.job / directory).mkdir()
    sys.stdout.write(
        f"Receipt: {plan.job / 'receipt.json'}\n"
        f"Log: {plan.job / 'docker.log'}\n"
    )
    sys.stdout.flush()
    rc = execute(
        argv=command,
        job=plan.job,
        receipt=plan.receipt,
        timeout=args.timeout,
        name=plan.name,
    )
    sys.stdout.write(
        f"Status: {plan.receipt['status']}; rc={rc}; "
        f"placement_successful={plan.receipt['placement_successful']}\n"
        f"{DISCLAIMER}\n"
    )
    return rc if 0 <= rc <= MAX_EXIT_CODE else 1


def _run(args: _Arguments) -> int:
    root = ROOT
    scratch = root / "target" / "tmp" / "staged-run"
    if args.worker_flow_dir is not None:
        return container_worker(args)
    if args.status:
        path, receipt = latest_receipt(scratch, args.stage)
        receipt.update(collect_metrics(path.parent / "flow"))
        receipt["placement_successful"] = successful_placement(
            receipt, receipt
        )
        sys.stdout.write(
            dump_json({"receipt_path": str(path), **receipt}) + "\n"
        )
        return 0
    if not args.dry_run and not args.confirm_ready:
        raise LaunchDisabledError
    plan = _prepare_plan(root, scratch, args)
    if args.dry_run:
        sys.stdout.write(
            dump_json(
                {
                    **plan.receipt,
                    "status": "planned",
                    "run_directory": str(plan.job),
                    "note": (
                        "Planned argv array; no shell and no Docker launch."
                    ),
                }
            )
            + "\n"
        )
        return 0
    scratch.mkdir(parents=True, exist_ok=True)
    with (scratch / "active.lock").open("a", encoding="utf-8") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise ConcurrentRunError from error
        return _launch_plan(root, plan, args)


def main(argv: Sequence[str] | None = None) -> int:
    """Run the CLI; report expected failures on stderr with code 2."""
    args = parser().parse_args(argv, namespace=_Arguments())
    try:
        return _run(args)
    except (RunError, OSError, ValueError, KeyError) as error:
        sys.stderr.write(f"error: {error}\n")
        return 2


if __name__ == "__main__":
    sys.exit(main())

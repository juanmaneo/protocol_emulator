#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Bounded, one-stage-at-a-time LibreLane launcher (Python stdlib only).

Generate configs separately with configure.py <stage> (or all). Its
staged_flow_class() API preserves the custom floorplan fences. This script
never generates or edits configs/RTL. --dry-run never starts a container or
writes files. Actual execution requires --confirm-ready from the coordinator.
All writable runner artifacts live in target/tmp/staged-run/.

Placement metrics are progress evidence, NOT a DRC/LVS/timing/signoff pass.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import fcntl
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import time
import uuid

ROOT = Path(__file__).resolve().parents[3]
STAGES = ("cpu", "bridge", "etpu", "full")
# Repo's 3.1.0.dev8 image, pinned to the locally inspected repository digest.
IMAGE = "ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa"
GIB = 1024 ** 3
MIN_FREE = 4 * GIB
HEADROOM = 4 * GIB
MAX_TIMEOUT = 1200
THREAD_ENV = {
    key: "4" for key in (
        "MAX_CORES", "_OPENLANE_MAX_CORES", "OMP_NUM_THREADS", "OMP_THREAD_LIMIT", "OPENBLAS_NUM_THREADS",
        "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS", "VECLIB_MAXIMUM_THREADS",
        "BLIS_NUM_THREADS", "RAYON_NUM_THREADS",
    )
}
# Exact Classic IDs checked against the repo's LibreLane installation. Limit
# this incremental launcher to synthesis/floorplan/placement, never signoff.
STEPS = tuple("""
Verilator.Lint Checker.LintTimingConstructs Checker.LintErrors Checker.LintWarnings
Yosys.JsonHeader Yosys.Synthesis Checker.YosysUnmappedCells Checker.YosysSynthChecks
Checker.NetlistAssignStatements OpenROAD.CheckSDCFiles OpenROAD.CheckMacroInstances
OpenROAD.STAPrePNR OpenROAD.Floorplan OpenROAD.DumpRCValues
Odb.CheckMacroAntennaProperties Odb.SetPowerConnections Odb.ManualMacroPlacement
OpenROAD.CutRows OpenROAD.TapEndcapInsertion Odb.AddPDNObstructions
OpenROAD.GeneratePDN Odb.RemovePDNObstructions Odb.AddRoutingObstructions
OpenROAD.GlobalPlacementSkipIO OpenROAD.IOPlacement Odb.CustomIOPlacement
Odb.ApplyDEFTemplate OpenROAD.GlobalPlacement Odb.WriteVerilogHeader
Checker.PowerGridViolations OpenROAD.STAMidPNR OpenROAD.RepairDesignPostGPL
Odb.ManualGlobalPlacement OpenROAD.DetailedPlacement
""".split())
PLACEMENT = re.compile(r"^\d+-openroad-detailedplacement$")
DISCLAIMER = "Placement progress only; no DRC, LVS, timing closure, or signoff pass is claimed."


class RunError(Exception):
    pass


def read_json(path):
    with path.open(encoding="utf-8") as stream:
        return json.load(stream)


def clean_json(value):
    # LibreLane state files can contain non-standard JSON Infinity/NaN values.
    if isinstance(value, float) and not math.isfinite(value):
        return str(value)
    if isinstance(value, dict):
        return {key: clean_json(item) for key, item in value.items()}
    if isinstance(value, list):
        return [clean_json(item) for item in value]
    return value


def dump_json(value):
    return json.dumps(clean_json(value), indent=2, sort_keys=True, allow_nan=False)


def save_receipt(path, receipt):
    temporary = path.with_suffix(".tmp")
    temporary.write_text(dump_json(receipt) + "\n", encoding="utf-8")
    temporary.replace(path)


def fingerprint(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def config_path(root, stage):
    return root / "target" / "brick-stages" / stage / "config.json"


def check_config(path):
    if not path.is_file():
        raise RunError(f"Missing generated config: {path}. Generate configs separately; "
                       "consult scripts/librelane/staged/configure.py --help when available.")
    config = read_json(path)
    if not isinstance(config, dict) or not config.get("DESIGN_NAME"):
        raise RunError(f"Config must be an object with DESIGN_NAME: {path}")
    meta = config.get("meta", {})
    if (not isinstance(meta, dict) or meta.get("flow", "Classic") not in ("Classic", "StagedClassic")
            or meta.get("substituting_steps")):
        raise RunError("Only Classic or configure.py's StagedClassic flow is supported.")
    if meta.get("flow") == "StagedClassic":
        for name in ("floorplan-wrapper.tcl", "regions.tcl", "manifest.json"):
            if not (path.parent / name).is_file():
                raise RunError(f"Missing generated stage input: {path.parent / name}")
        manifest = read_json(path.parent / "manifest.json")
        for source, expected in manifest["source_sha256"].items():
            if fingerprint(Path(source)) != expected:
                raise RunError(f"Generated manifest is stale; source changed: {source}")
    return fingerprint(path)


def input_fingerprints(path):
    """Bind prior-stage evidence to generated hooks and their source manifest."""
    paths = [path]
    manifest_path = path.parent / "manifest.json"
    if manifest_path.is_file():
        manifest = read_json(manifest_path)
        paths.extend([manifest_path, path.parent / "floorplan-wrapper.tcl", path.parent / "regions.tcl"])
        paths.extend(Path(source) for source in manifest.get("source_sha256", {}))
        paths.extend([ROOT / "scripts/librelane/staged/configure.py", Path(__file__).resolve()])
    return {str(source): fingerprint(source) for source in paths}


def available_memory():
    """MemAvailable bounded by cgroup limits, including ancestor cgroup v2 limits."""
    fields = dict(line.split(":", 1) for line in Path("/proc/meminfo").read_text().splitlines())
    available = int(fields["MemAvailable"].split()[0]) * 1024
    cgroup = Path("/sys/fs/cgroup")
    paths = {cgroup}
    for line in Path("/proc/self/cgroup").read_text().splitlines():
        if line.startswith("0::"):
            candidate = cgroup / line[3:].lstrip("/")
            if ".." not in candidate.parts:
                paths.update([candidate, *candidate.parents])
    for path in paths:
        if path != cgroup and cgroup not in path.parents:
            continue
        limit, current = path / "memory.max", path / "memory.current"
        if limit.is_file() and current.is_file():
            text = limit.read_text().strip()
            if text != "max":
                available = min(available, max(0, int(text) - int(current.read_text())))
    # Legacy cgroup v1: inspect the process's memory controller and ancestors.
    for line in Path("/proc/self/cgroup").read_text().splitlines():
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
            limit, current = path / "memory.limit_in_bytes", path / "memory.usage_in_bytes"
            if limit.is_file() and current.is_file():
                available = min(available, max(0, int(limit.read_text()) - int(current.read_text())))
    return available


def preflight(root):
    # Check the actual output filesystem, including a symlinked scratch dir.
    # Dry runs must not create missing directories.
    disk_path = root / "target" / "tmp" / "staged-run"
    while not disk_path.exists():
        disk_path = disk_path.parent
    free = shutil.disk_usage(disk_path).free
    available = available_memory()
    if free < MIN_FREE:
        raise RunError(f"Disk preflight: {free / GIB:.2f} GiB free; need at least 4 GiB.")
    budget = available - HEADROOM
    if budget < 256 * 1024 ** 2:
        raise RunError(f"Memory preflight: {available / GIB:.2f} GiB available; "
                       "need 4 GiB headroom plus at least 256 MiB for the container.")
    return {"disk_free_bytes": free, "memory_available_bytes": available,
            "memory_limit_bytes": budget, "memory_headroom_bytes": HEADROOM}


def inspect_image():
    try:
        result = subprocess.run(["docker", "image", "inspect", IMAGE], check=True,
                                capture_output=True, text=True, timeout=15)
    except (OSError, subprocess.SubprocessError) as error:
        raise RunError(f"Pinned Docker image unavailable (no auto-pull/install): {error}") from error
    image = json.loads(result.stdout)[0]
    if IMAGE not in image.get("RepoDigests", []):
        raise RunError("Docker inspect did not confirm the pinned image digest.")
    return image["Id"]


def artifact_order(path, flow):
    relative = path.relative_to(flow)
    ordinal = 0
    for part in relative.parts[:-1]:
        match = re.match(r"^(\d+)-", part)
        if match:
            ordinal = int(match[1])
            break
    return ordinal, path.stat().st_mtime_ns, str(relative)


def collect_metrics(flow):
    result = {"last_metrics": {}, "last_metrics_source": None,
              "placement_metrics": {}, "placement_metrics_source": None}
    if not flow.is_dir():
        return result
    files = set(flow.rglob("state_out.json")) | set(flow.rglob("*metrics*.json"))
    for path in sorted(files, key=lambda item: artifact_order(item, flow)):
        try:
            data = read_json(path)
        except (OSError, ValueError):
            continue
        if not isinstance(data, dict):
            continue
        metrics = data.get("metrics", {}) if path.name == "state_out.json" else data.get("metrics", data)
        if not isinstance(metrics, dict) or not metrics:
            continue
        result.update(last_metrics=metrics, last_metrics_source=str(path))
        # Only a completed legalization state qualifies, never global placement
        # or a partial metrics dump. An emitted physical database is required.
        area = metrics.get("design__instance__area")
        odb = data.get("odb")
        if (path.name == "state_out.json" and PLACEMENT.fullmatch(path.parent.name)
                and isinstance(area, (int, float)) and math.isfinite(area) and area > 0
                and isinstance(odb, str) and Path(odb).is_file()):
            result.update(placement_metrics=metrics, placement_metrics_source=str(path))
    return result


def successful_placement(receipt, metrics):
    """Completed detailed placement with no reported legalization or PDN violations."""
    if not (receipt.get("status") == "succeeded" and receipt.get("rc") == 0
            and not receipt.get("timed_out") and metrics["placement_metrics_source"]):
        return False
    placement = metrics["placement_metrics"]
    # Missing counters are unknown, not evidence of a clean completed state.
    for key in ("design__violations", "design__power_grid_violation__count"):
        value = placement.get(key)
        if not (type(value) in (int, float) and math.isfinite(value) and value == 0):
            return False
    for key, value in placement.items():
        key = key.lower()
        # check_placement emits design__violations in the pinned OpenROAD.
        # Also honor explicit overlap/padding error counts when available, but
        # do not confuse configured padding widths with padding violations.
        is_violation = (key == "design__violations" or "overlap" in key
                        or key.startswith("design__power_grid_violation__count")
                        or ("padding" in key and any(
                            token in key for token in ("count", "violation", "error"))))
        if is_violation and not (type(value) in (int, float) and math.isfinite(value) and value == 0):
            return False
    return True


def latest_receipt(scratch, stage):
    receipts = sorted((scratch / "runs" / stage).glob("*/receipt.json"))
    if not receipts:
        raise RunError(f"No run receipt for stage {stage}.")
    path = receipts[-1]
    return path, read_json(path)


def check_prior(root, scratch, stage):
    evidence = {}
    for prior in STAGES[:STAGES.index(stage)]:
        path, receipt = latest_receipt(scratch, prior)
        metrics = collect_metrics(path.parent / "flow")
        config = config_path(root, prior)
        if not (successful_placement(receipt, metrics)
                and config.is_file() and receipt.get("config_sha256") == fingerprint(config)
                and (not receipt.get("input_sha256")
                     or receipt["input_sha256"] == input_fingerprints(config))):
            raise RunError(f"Stage {stage} blocked: latest {prior} run must have rc=0, "
                           "completed DetailedPlacement with zero reported legalization violations, "
                           "zero reported power-grid violations, and an unchanged generated config. "
                           f"Inspect {path}")
        evidence[prior] = str(path)
    return evidence


def docker_argv(root, pdk, job, name, image_id, stage, to, resources):
    argv = ["docker", "run", "--rm", "--pull=never", "--name", name,
            "--user", f"{os.getuid()}:{os.getgid()}", "--cpus", "4",
            "--memory", str(resources["memory_limit_bytes"]),
            "--memory-swap", str(resources["memory_limit_bytes"]),
            "-v", f"{root}:{root}"]
    if not pdk.is_relative_to(root):
        argv.extend(["-v", f"{pdk}:{pdk}:ro"])
    argv.extend(["-w", str(root)])
    environment = {**THREAD_ENV, "HOME": str(job / "home"),
                   "TMPDIR": str(job / "tmp"), "PDK_ROOT": str(pdk),
                   "STAGED_RUN_CONTAINER": "1", "PYTHONDONTWRITEBYTECODE": "1"}
    for key, value in environment.items():
        argv.extend(["-e", f"{key}={value}"])
    argv.extend([image_id, "python3", "-B", str(root / "scripts/librelane/staged/run.py"),
                 "--stage", stage, "--to", to, "--confirm-ready",
                 "--_flow-dir", str(job / "flow")])
    return argv


def container_worker(args):
    """Called only by the bounded host launcher; never regenerate configs."""
    if not args.confirm_ready or os.environ.get("STAGED_RUN_CONTAINER") != "1":
        raise RunError("Internal flow worker requires the confirmed Docker launcher.")
    flow_dir = args.worker_flow_dir.resolve(strict=True)
    parent = ROOT / "target/tmp/staged-run/runs" / args.stage
    if (flow_dir.name != "flow" or flow_dir.parent.parent != parent.resolve()
            or any(flow_dir.iterdir())):
        raise RunError("Worker requires a new, empty flow directory under staged-run/runs/<stage>.")
    path = config_path(ROOT, args.stage)
    check_config(path)
    # Set the default process limit before LibreLane imports; MAX_CORES is not
    # a config variable. Match --jobs via set_tpe, and cap explicit tool settings.
    os.environ.update(THREAD_ENV)
    from librelane.common import set_tpe

    with ThreadPoolExecutor(max_workers=4) as executor:
        set_tpe(executor)
        if read_json(path).get("meta", {}).get("flow") == "StagedClassic":
            from configure import staged_flow_class
            flow_class = staged_flow_class()
        else:
            from librelane.flows import Flow
            flow_class = Flow.factory.get("Classic")
        actual = tuple(step.id for step in flow_class.Steps)
        if actual[:len(STEPS)] != STEPS:
            raise RunError("Pinned flow step IDs differ from validated placement stop IDs.")
        flow = flow_class(str(path), pdk_root=os.environ["PDK_ROOT"], pdk="ihp-sg13cmos5l",
                          config_override_strings=["OPENROAD_THREADS=4", "STA_THREADS=4"])
        flow.start(tag=flow_dir.parent.name, to=args.to, _force_run_dir=str(flow_dir), overwrite=False)
    return 0


def stop_container(name):
    # Killing only the Docker CLI does not kill a daemon-managed container.
    try:
        result = subprocess.run(["docker", "rm", "--force", name],
                                capture_output=True, text=True, timeout=15)
        return {"rc": result.returncode, "output": (result.stdout + result.stderr).strip()}
    except (OSError, subprocess.SubprocessError) as error:
        return {"rc": None, "error": str(error)}


def interrupt(signum, frame):
    raise InterruptedError(f"Received signal {signum}")


def execute(argv, job, receipt, timeout, name):
    receipt_path = job / "receipt.json"
    started = time.monotonic()
    process = None
    handlers = {sig: signal.signal(sig, interrupt) for sig in (signal.SIGINT, signal.SIGTERM)}
    save_receipt(receipt_path, receipt)
    try:
        with (job / "docker.log").open("xb") as log:
            process = subprocess.Popen(argv, stdout=log, stderr=subprocess.STDOUT,
                                       start_new_session=True)
            receipt["docker_rc"] = process.wait(timeout=timeout)
            receipt["rc"] = receipt["docker_rc"]
            receipt["status"] = "succeeded" if receipt["rc"] == 0 else "failed"
    except subprocess.TimeoutExpired:
        receipt.update(status="timed_out", timed_out=True, rc=124)
    except (KeyboardInterrupt, InterruptedError) as error:
        receipt.update(status="interrupted", rc=130, error=str(error))
    except OSError as error:
        receipt.update(status="failed", rc=127, error=str(error))
    finally:
        # A second signal must not interrupt bounded daemon-side cleanup.
        for sig in handlers:
            signal.signal(sig, signal.SIG_IGN)
        if receipt["status"] != "succeeded":
            receipt["container_cleanup"] = stop_container(name)
        if process is not None and process.poll() is None:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                receipt["client_cleanup_error"] = "Docker CLI did not exit after SIGKILL"
        if process is not None:
            receipt["docker_rc"] = process.returncode
        receipt.update(finished_at=datetime.now(timezone.utc).isoformat(),
                       elapsed_seconds=round(time.monotonic() - started, 3))
        receipt.update(collect_metrics(job / "flow"))
        receipt["placement_successful"] = successful_placement(receipt, receipt)
        save_receipt(receipt_path, receipt)
        for sig, handler in handlers.items():
            signal.signal(sig, handler)
    return receipt["rc"]


def timeout_arg(text):
    try:
        value = int(text)
    except ValueError as error:
        raise argparse.ArgumentTypeError("timeout must be an integer in 1..1200 seconds") from error
    if not 1 <= value <= MAX_TIMEOUT:
        raise argparse.ArgumentTypeError("timeout must be in 1..1200 seconds")
    return value


def parser():
    result = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    result.add_argument("--stage", required=True, choices=STAGES, help="execute exactly this one stage")
    result.add_argument("--to", choices=STEPS, default="OpenROAD.DetailedPlacement",
                        help="exact Classic step ID, at or before DetailedPlacement (default: %(default)s)")
    result.add_argument("--timeout", type=timeout_arg, default=1200, help="flow wall-time seconds, 1..1200")
    mode = result.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true", help="preflight and print planned argv; no container or writes")
    mode.add_argument("--status", action="store_true", help="print latest stage receipt and current on-disk metrics")
    result.add_argument("--confirm-ready", action="store_true",
                        help="coordinator confirms generated configs and RTL are ready; allow launch")
    result.add_argument("--_flow-dir", dest="worker_flow_dir", type=Path, help=argparse.SUPPRESS)
    return result


def main(argv=None):
    args = parser().parse_args(argv)
    root = ROOT
    scratch = root / "target" / "tmp" / "staged-run"
    try:
        if args.worker_flow_dir is not None:
            return container_worker(args)
        if args.status:
            path, receipt = latest_receipt(scratch, args.stage)
            receipt.update(collect_metrics(path.parent / "flow"))
            receipt["placement_successful"] = successful_placement(receipt, receipt)
            print(dump_json({"receipt_path": str(path), **receipt}))
            return 0
        if not args.dry_run and not args.confirm_ready:
            raise RunError("Launch disabled: coordinator must confirm configs/RTL readiness with --confirm-ready. "
                           "Use --dry-run for read-only planning.")
        config = config_path(root, args.stage)
        config_hash = check_config(config)
        inputs = input_fingerprints(config)
        prior = check_prior(root, scratch, args.stage)
        manifest_path = config.parent / "manifest.json"
        manifest = read_json(manifest_path) if manifest_path.is_file() else {}
        pdk = Path(manifest.get("pdk_root", root / "target" / "pdk")).resolve(strict=True)
        if not (pdk / "ihp-sg13cmos5l").is_dir():
            raise RunError(f"PDK missing ihp-sg13cmos5l: {pdk}")
        resources = preflight(root)
        image_id = inspect_image()
        tag = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-" + uuid.uuid4().hex[:10]
        job = scratch / "runs" / args.stage / tag
        name = f"ll-staged-{args.stage}-{tag.lower()}"
        command = docker_argv(root, pdk, job, name, image_id, args.stage, args.to, resources)
        receipt = {"schema_version": 1, "stage": args.stage, "to": args.to, "status": "running",
                   "rc": None, "docker_rc": None, "timed_out": False, "timeout_seconds": args.timeout,
                   "started_at": datetime.now(timezone.utc).isoformat(), "docker_argv": command,
                   "image": IMAGE, "image_id": image_id, "pdk_root": str(pdk),
                   "config": str(config), "config_sha256": config_hash, "input_sha256": inputs,
                   "prior_receipts": prior, "resources": resources, "disclaimer": DISCLAIMER,
                   "placement_successful": False}
        if args.dry_run:
            print(dump_json({**receipt, "status": "planned", "run_directory": str(job),
                             "note": "Planned argv array; no shell and no Docker launch."}))
            return 0
        scratch.mkdir(parents=True, exist_ok=True)
        with (scratch / "active.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise RunError("Another staged run is active; refusing concurrent flows.") from error
            # Recheck after locking; an earlier flow may just have completed.
            check_prior(root, scratch, args.stage)
            receipt["resources"] = preflight(root)
            command = docker_argv(root, pdk, job, name, image_id, args.stage, args.to, receipt["resources"])
            receipt["docker_argv"] = command
            if input_fingerprints(config) != inputs:
                raise RunError("Inputs changed during preflight; retry after generation completes.")
            job.parent.mkdir(parents=True, exist_ok=True)
            job.mkdir(exist_ok=False)
            for directory in ("flow", "home", "tmp"):
                (job / directory).mkdir()
            print(f"Receipt: {job / 'receipt.json'}\nLog: {job / 'docker.log'}", flush=True)
            rc = execute(command, job, receipt, args.timeout, name)
            print(f"Status: {receipt['status']}; rc={rc}; placement_successful={receipt['placement_successful']}")
            print(DISCLAIMER)
            return rc if 0 <= rc <= 255 else 1
    except (RunError, OSError, ValueError, KeyError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generate isolated stage configs; never synthesize unless asked.

  python3 scripts/librelane/staged/configure.py cpu
  python3 scripts/librelane/staged/configure.py all \
      --pdk-root target/pdk
  # Inside the repository's LibreLane image:
  python3 scripts/librelane/staged/configure.py cpu \
      --check-schema
  python3 scripts/librelane/staged/configure.py cpu --run \
      --to OpenROAD.Floorplan

Floorplan.get_script_path() is the supported LibreLane hook, with
Classic.Steps substituting a Floorplan subclass of the same step
ID.
There is no FP_PRE/POST_* Tcl hook in 3.1.0.dev8. The wrapper sources
the built-in floorplan, applies our fences, then writes views again.
Config meta names StagedClassic so plain `librelane` refuses rather
than silently omitting fences. Launchers must call
staged_flow_class() or this --run entry point. No heavy flow runs on
generation or tests.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import importlib
import json
import math
import os
import re
import sys
from collections.abc import Sequence
from pathlib import Path
from typing import Any, Protocol

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
STAGES = ("cpu", "bridge", "etpu", "full")
SRAM = "RM_IHPSG13_1P_64x16_c2"
RTL = (
    "pe_pkg.sv",
    "br_efpga.sv",
    "br_efpga_client.sv",
    "br_sram_arbiter.sv",
    "br_cache.sv",
    "br_sram_macro.sv",
    "br_bridge.sv",
    "pe_alu_slice.sv",
    "pe_nibble.sv",
    "pe_instruction_memory_bank.sv",
    "pe_instruction_memory.sv",
    "protocol_emulator.sv",
    "pe_cpu32.sv",
    "pe_cache.sv",
    "pe_cache_bridge.sv",
    "pe_cache_hier.sv",
    "etpu.sv",
    "etpu_port.sv",
    "etpu_dual.sv",
)
_IGNORED_DIRS = frozenset(
    {
        ".git",
        "__pycache__",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
    }
)
_IGNORED_SUFFIXES = frozenset({".pyc", ".pyo"})
_RECT_LEN = 4
_LIB_CORNERS = (
    ("nom_typ_1p20V_25C", "typ_1p20V_25C"),
    ("nom_fast_1p32V_m40C", "fast_1p32V_m55C"),
    ("nom_slow_1p08V_125C", "slow_1p08V_125C"),
)
_TECH_TREES = (
    "librelane",
    "openroad",
    "klayout",
    "magic",
    "netgen",
    "parasitics",
)
_DPL_STEPS = frozenset(
    {
        "OpenROAD.RepairDesignPostGPL",
        "OpenROAD.DetailedPlacement",
        "OpenROAD.CTS",
        "OpenROAD.ResizerTimingPostCTS",
        "OpenROAD.RepairDesignPostGRT",
        "OpenROAD.ResizerTimingPostGRT",
    }
)


class StageConfigError(ValueError):
    """Invalid stage configuration or missing stage input."""

    @classmethod
    def unknown_stage(cls, stage: str) -> StageConfigError:
        """Build an error for an unknown stage name."""
        allowed = ", ".join(STAGES)
        return cls(f"unknown stage {stage!r}; choose {allowed}")

    @classmethod
    def unknown_region_kind(cls, kind: str) -> StageConfigError:
        """Build an error for an unknown region kind."""
        return cls(f"unknown region kind: {kind}")

    @classmethod
    def region_count_mismatch(cls) -> StageConfigError:
        """Build an error when region count disagrees with masks."""
        return cls("region count does not cover stage masks")

    @classmethod
    def invalid_rect(
        cls, stage: str, name: str, rect: object
    ) -> StageConfigError:
        """Build an error for an invalid or out-of-die rectangle."""
        return cls(f"{stage}/{name}: invalid or out-of-die rectangle {rect}")

    @classmethod
    def rotated_region(cls, name: str) -> StageConfigError:
        """Build an error for a rotated standard-cell region."""
        return cls(f"{name}: standard-cell regions cannot be rotated")

    @classmethod
    def overlapping_regions(
        cls, stage: str, first: str, second: str
    ) -> StageConfigError:
        """Build an error for overlapping stage regions."""
        return cls(f"{stage}: overlapping regions {first} and {second}")

    @classmethod
    def unsupported_tcl_atom(cls, text: str) -> StageConfigError:
        """Build an error for unsafe Tcl atom characters."""
        return cls(f"unsupported Tcl path/name: {text!r}")

    @classmethod
    def missing_lef_size(cls, path: Path) -> StageConfigError:
        """Build an error when a LEF file lacks a SIZE statement."""
        return cls(f"missing LEF SIZE: {path}")

    @classmethod
    def missing_inputs(cls, missing: Sequence[str]) -> StageConfigError:
        """Build an error listing missing stage input paths."""
        return cls("missing stage inputs:\n  " + "\n  ".join(missing))

    @classmethod
    def missing_stdcell_lib(cls, path: Path) -> StageConfigError:
        """Build an error for a missing installed stdcell library."""
        return cls(f"missing installed standard-cell library: {path}")

    @classmethod
    def non_tcl_legalizer(cls, step_id: str, path: str) -> StageConfigError:
        """Build an error when a DPL wrapper sees a non-Tcl script."""
        return cls(f"{step_id}: legalizer wrapper requires Tcl: {path}")


class StageOutputExistsError(FileExistsError):
    """Refusal to overwrite differing stage or run outputs."""

    @classmethod
    def differing_file(cls, path: Path) -> StageOutputExistsError:
        """Build an error for a differing existing stage file."""
        return cls(
            f"refusing to overwrite {path}; move the old stage directory first"
        )

    @classmethod
    def existing_run(cls) -> StageOutputExistsError:
        """Build an error when a target run directory already exists."""
        return cls("run already exists; choose another --run-tag")


def _emit(message: object) -> None:
    sys.stdout.write(f"{message}\n")


def load_plan(path: Path = HERE / "plan.json") -> dict[str, Any]:
    """Load and parse the JSON floorplan specification."""
    plan: dict[str, Any] = json.loads(Path(path).read_text(encoding="utf-8"))
    return plan


def overlaps(a: Sequence[float], b: Sequence[float]) -> bool:
    """Return whether two [x0, y0, x1, y1] rectangles overlap."""
    return a[0] < b[2] and b[0] < a[2] and a[1] < b[3] and b[1] < a[3]


def contains(outer: Sequence[float], inner: Sequence[float]) -> bool:
    """Return whether outer contains inner with positive inner area."""
    return (
        outer[0] <= inner[0] < inner[2] <= outer[2]
        and outer[1] <= inner[1] < inner[3] <= outer[3]
    )


def _validate_stage_regions(
    plan: dict[str, Any],
    stage: str,
    regions: dict[str, dict[str, Any]],
) -> None:
    masks = plan["stages"][stage]
    expected = (
        1 + masks["bridge_mask"].bit_count() + masks["etpu_mask"].bit_count()
    )
    if len(regions) != expected:
        raise StageConfigError.region_count_mismatch()
    for name, region in regions.items():
        rect = region["rect"]
        if (
            len(rect) != _RECT_LEN
            or not all(math.isfinite(v) for v in rect)
            or not contains(plan["die"], rect)
        ):
            raise StageConfigError.invalid_rect(stage, name, rect)
        if "orientation" in region:
            raise StageConfigError.rotated_region(name)
        for other_name, other in regions.items():
            if name < other_name and overlaps(rect, other["rect"]):
                raise StageConfigError.overlapping_regions(
                    stage, name, other_name
                )


def stage_regions(
    plan: dict[str, Any], stage: str
) -> dict[str, dict[str, Any]]:
    """Select and validate floorplan regions active for a stage."""
    if stage not in STAGES:
        raise StageConfigError.unknown_stage(stage)
    masks = plan["stages"][stage]
    result: dict[str, dict[str, Any]] = {}
    for name, original in plan["regions"].items():
        region = copy.deepcopy(original)
        kind = region["kind"]
        if kind not in {"cpu", "bridge", "etpu"}:
            raise StageConfigError.unknown_region_kind(kind)
        if kind != "cpu" and not (
            masks[f"{kind}_mask"] & (1 << region["bit"])
        ):
            continue
        if stage == "full" and "full_rect" in region:
            region["rect"] = region["full_rect"]
        result[name] = region
    _validate_stage_regions(plan, stage, result)
    return result


def tcl_atom(text: object) -> str:
    """Brace-quote a literal Tcl atom, rejecting metacharacters."""
    raw = str(text)
    if any(ch in raw for ch in "{}\\\n\r"):
        raise StageConfigError.unsupported_tcl_atom(raw)
    return "{" + raw + "}"


def lef_size(path: Path) -> list[float]:
    """Extract [width, height] from a LEF macro SIZE statement."""
    match = re.search(
        r"\bSIZE\s+([0-9.]+)\s+BY\s+([0-9.]+)\s*;",
        path.read_text(encoding="utf-8"),
    )
    if not match:
        raise StageConfigError.missing_lef_size(path)
    return [float(match[1]), float(match[2])]


def macro_inventory(root: Path) -> list[dict[str, Any]]:
    """Read hardened macro outputs when present; they are optional."""
    result: list[dict[str, Any]] = []
    for lef in sorted((root / "target/librelane/macros").glob("*/*.lef")):
        libs: list[dict[str, Any]] = []
        for lib in sorted(lef.parent.glob("*.lib")):
            match = re.search(
                r"\barea\s*:\s*([0-9.]+)", lib.read_text(encoding="utf-8")
            )
            libs.append(
                {
                    "path": str(lib.resolve()),
                    "area_um2": float(match[1]) if match else None,
                }
            )
        result.append(
            {
                "lef": str(lef.resolve()),
                "size_um": lef_size(lef),
                "liberties": libs,
                "used_in_this_flow": False,
            }
        )
    return result


def make_config(
    *,
    root: Path,
    pdk_root: Path,
    stage: str,
    plan: dict[str, Any],
) -> tuple[dict[str, Any], dict[str, dict[str, Any]]]:
    """Build LibreLane config and region map for one staged run."""
    root = Path(root).resolve()
    pdk_root = Path(pdk_root).resolve()
    regions = stage_regions(plan, stage)
    staged = root / "scripts/librelane/staged"
    sources = [root / "systemverilog/rtl" / name for name in RTL]
    sources += [staged / "br_stage_grid.sv", staged / "br_stage.sv"]
    pdk = pdk_root / plan["pdk"]
    sram = pdk / "libs.ref/sg13cmos5l_sram"
    masks = plan["stages"][stage]
    config: dict[str, Any] = {
        "meta": {"version": 2, "flow": "StagedClassic"},
        "DESIGN_NAME": "br_stage",
        "PDK": plan["pdk"],
        "STD_CELL_LIBRARY": plan["std_cell_library"],
        "CLOCK_PORT": "clk",
        "CLOCK_PERIOD": plan["clock_period_ns"],
        "VERILOG_FILES": [str(p.resolve()) for p in sources],
        "VERILOG_INCLUDE_DIRS": [
            str((root / "systemverilog/rtl").resolve()),
            str(staged.resolve()),
        ],
        # LibreLane 3.1.0.dev8 Optional[List[str]], not a dict.
        "SYNTH_PARAMETERS": [
            f"BRIDGE_MASK={masks['bridge_mask']}",
            f"ETPU_MASK={masks['etpu_mask']}",
        ],
        # Deferred flatten maps submodules then keeps prefix names.
        "SYNTH_HIERARCHY_MODE": "deferred_flatten",
        "SYNTH_STRATEGY": "AREA 0",
        "FP_SIZING": "absolute",
        "DIE_AREA": list(plan["die"]),
        "TOP_MARGIN_MULT": 1,
        "BOTTOM_MARGIN_MULT": 1,
        "LEFT_MARGIN_MULT": 6,
        "RIGHT_MARGIN_MULT": 6,
        "PL_TARGET_DENSITY_PCT": 85,
        "PNR_SDC_FILE": str((staged / "staged.sdc").resolve()),
        "SIGNOFF_SDC_FILE": str((staged / "staged.sdc").resolve()),
        "RUN_LINTER": True,
        "RUN_MAGIC_DRC": True,
        "RUN_KLAYOUT_DRC": True,
        "RUN_KLAYOUT_XOR": True,
        "KLAYOUT_DRC_RUNSET": str(
            (pdk / "libs.tech/klayout/tech/drc/ihp-sg13cmos5l.drc").resolve()
        ),
        "MAX_FANOUT_CONSTRAINT": 8,
    }
    if masks["bridge_mask"]:
        config["MACROS"] = {
            SRAM: {
                "gds": [str((sram / "gds" / f"{SRAM}.gds").resolve())],
                "lef": [str((sram / "lef" / f"{SRAM}.lef").resolve())],
                "vh": [
                    str((root / "scripts/librelane" / f"{SRAM}.v").resolve())
                ],
                "lib": {
                    corner: [
                        str((sram / "lib" / f"{SRAM}_{suffix}.lib").resolve())
                    ]
                    for corner, suffix in _LIB_CORNERS
                },
            }
        }
        # OpenDB retains backslashes around generated-name brackets.
        sram_instance = (
            r"fabric[./]g_bridge\\?\[[0-3]\\?\][./]g_present[./]bridge"
            r"[./]sram[./]u_macro"
        )
        config["PDN_MACRO_CONNECTIONS"] = [
            f"{sram_instance} VPWR VGND VDD! VSS!",
            f"{sram_instance} VPWR VGND VDDARRAY! VSS!",
        ]
        config["MAGIC_DRC_MAGLEFS"] = [
            str((root / "scripts/librelane/maglef" / f"{SRAM}.mag").resolve())
        ]
    if stage == "full":
        # Both SRAM rows need a VPWR landing inside VDDARRAY!.
        config["PDN_HPITCH"] = 20
    return config, regions


def configured_input_files(config: dict[str, Any]) -> list[Path]:
    """Return every file path referenced by a generated stage config."""
    paths: list[str] = list(config["VERILOG_FILES"])
    paths += [
        config[key]
        for key in ("PNR_SDC_FILE", "SIGNOFF_SDC_FILE", "KLAYOUT_DRC_RUNSET")
    ]
    paths.extend(config.get("MAGIC_DRC_MAGLEFS", []))
    for macro in config.get("MACROS", {}).values():
        for key in ("gds", "lef", "vh"):
            paths.extend(macro[key])
        for libs in macro["lib"].values():
            paths.extend(libs)
    return list(map(Path, paths))


def check_input_paths(config: dict[str, Any]) -> None:
    """Verify that all configured input files and include dirs exist."""
    paths = configured_input_files(config) + list(
        map(Path, config["VERILOG_INCLUDE_DIRS"])
    )
    missing = [str(path) for path in paths if not path.exists()]
    if missing:
        raise StageConfigError.missing_inputs(missing)


def source_fingerprints(
    config: dict[str, Any],
    pdk_root: Path,
    extra_files: Sequence[Path] = (),
) -> dict[str, str]:
    """Compute SHA-256 digests for all stage RTL and PDK inputs."""
    pdk = (Path(pdk_root) / config["PDK"]).resolve(strict=True)
    trees = [
        pdk / "libs.ref" / config["STD_CELL_LIBRARY"],
        pdk / "libs.ref/sg13cmos5l_io",
        *(pdk / "libs.tech" / name for name in _TECH_TREES),
    ]
    if not trees[0].is_dir():
        raise StageConfigError.missing_stdcell_lib(trees[0])
    pending = configured_input_files(config) + list(map(Path, extra_files))
    pending.extend(tree for tree in trees if tree.exists())
    seen: set[Path] = set()
    files: set[Path] = set()
    while pending:
        path = pending.pop()
        if path.name in _IGNORED_DIRS or path.suffix in _IGNORED_SUFFIXES:
            continue
        resolved = path.resolve(strict=True)
        if resolved in seen:
            continue
        seen.add(resolved)
        if resolved.is_dir():
            pending.extend(resolved.iterdir())
        elif resolved.is_file():
            files.add(resolved)
    return {
        str(path): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(files)
    }


def region_data(
    plan: dict[str, Any],
    stage: str,
    regions: dict[str, dict[str, Any]],
) -> str:
    """Serialize stage region bounds and prefixes into Tcl variables."""
    lines = [
        f"set ::staged_stage {tcl_atom(stage)}",
        f"set ::staged_max_util {plan['max_region_utilization']}",
        "set ::staged_regions {}",
    ]
    for name, region in regions.items():
        rect = " ".join(map(str, region["rect"]))
        prefixes = " ".join(tcl_atom(p) for p in region["prefixes"])
        lines.append(
            "lappend ::staged_regions "
            f"[list {tcl_atom(name)} {{{rect}}} {{{prefixes}}}]"
        )
    srams = plan["stages"][stage]["bridge_mask"].bit_count()
    lines.append(f"set ::staged_expected_srams {srams}")
    return "\n".join(lines) + "\n"


def _write_stage_files(output: Path, files: dict[str, str]) -> None:
    for name, content in files.items():
        path = output / name
        if path.exists() and (
            not path.is_file() or path.read_text(encoding="utf-8") != content
        ):
            raise StageOutputExistsError.differing_file(path)
    output.mkdir(parents=True, exist_ok=True)
    for name, content in files.items():
        path = output / name
        if not path.exists():
            with path.open("x", encoding="utf-8") as stream:
                stream.write(content)


def generate(
    stage: str,
    pdk_root: Path | None = None,
    root: Path = ROOT,
    plan: dict[str, Any] | None = None,
) -> Path:
    """Generate config, Tcl wrappers, and manifest for one stage."""
    resolved_root = Path(root).resolve()
    resolved_plan = load_plan() if plan is None else plan
    raw_pdk = (
        Path(pdk_root)
        if pdk_root is not None
        else Path(os.environ.get("PDK_ROOT", resolved_root / "target/pdk"))
    )
    resolved_pdk = raw_pdk.resolve(strict=True)
    for name in STAGES:
        stage_regions(resolved_plan, name)
    output = resolved_root / "target/brick-stages" / stage
    config, regions = make_config(
        root=resolved_root,
        pdk_root=resolved_pdk,
        stage=stage,
        plan=resolved_plan,
    )
    check_input_paths(config)
    hook = resolved_root / "scripts/librelane/staged/floorplan.tcl"
    wrapper = (
        "source $::env(SCRIPTS_DIR)/openroad/floorplan.tcl\n"
        f"source {tcl_atom(output / 'regions.tcl')}\n"
        f"source {tcl_atom(hook)}\nwrite_views\n"
    )
    manifest = {
        "stage": stage,
        "pdk_root": str(resolved_pdk),
        "regions": regions,
        "status": resolved_plan["status"],
        "hardened_macro_inventory": macro_inventory(resolved_root),
        "hook": (
            "Floorplan.get_script_path() subclass; "
            "execute with configure.py --run"
        ),
        "source_sha256": source_fingerprints(
            config, resolved_pdk, (hook, HERE / "plan.json")
        ),
    }
    files = {
        "config.json": json.dumps(config, indent=2, sort_keys=True) + "\n",
        "regions.tcl": region_data(resolved_plan, stage, regions),
        "floorplan-wrapper.tcl": wrapper,
        "manifest.json": json.dumps(manifest, indent=2, sort_keys=True) + "\n",
    }
    _write_stage_files(output, files)
    return output / "config.json"


class _MacroLegalizer:
    config: dict[str, Any]
    id: str
    step_dir: str

    def get_script_path(self) -> str:
        original = str(super().get_script_path())  # type: ignore[misc]
        if not self.config.get("MACROS"):
            return original
        # 26Q4's negotiation legalizer strands fenced cells around SRAM.
        if Path(original).suffix != ".tcl":
            raise StageConfigError.non_tcl_legalizer(self.id, original)
        wrapper = Path(self.step_dir) / "staged-legalizer.tcl"
        regions_tcl = Path(self.config["DESIGN_DIR"]) / "regions.tcl"
        wrapper.write_text(
            "set ::staged_helpers_only 1\n"
            f"source {tcl_atom(HERE / 'floorplan.tcl')}\n"
            "unset ::staged_helpers_only\n"
            f"source {tcl_atom(regions_tcl)}\n"
            "rename detailed_placement staged_detailed_placement\n"
            "proc detailed_placement {args} {\n"
            "    staged::repair_membership\n"
            "    uplevel 1 [list staged_detailed_placement "
            "-use_diamond_legalizer {*}$args]\n"
            "}\n"
            f"source {tcl_atom(original)}\n",
            encoding="utf-8",
        )
        return str(wrapper)


class _HasConfig(Protocol):
    config: dict[str, Any]


def _floorplan_script_path(step: _HasConfig) -> str:
    return str(Path(step.config["DESIGN_DIR"]) / "floorplan-wrapper.tcl")


def staged_flow_class() -> type[Any]:
    """Return the LibreLane Classic flow class with staged hooks."""
    flows_mod = importlib.import_module("librelane.flows")
    openroad_mod = importlib.import_module("librelane.steps.openroad")
    classic_cls: type[Any] = flows_mod.Flow.factory.get("Classic")
    floorplan_cls: type[Any] = openroad_mod.Floorplan

    staged_floorplan = type(
        "StagedFloorplan",
        (floorplan_cls,),
        {"get_script_path": _floorplan_script_path},
    )
    steps = [
        type(f"Staged{step.__name__}", (_MacroLegalizer, step), {})
        if getattr(step, "id", "") in _DPL_STEPS
        else step
        for step in (
            staged_floorplan if step is floorplan_cls else step
            for step in classic_cls.Steps
        )
    ]
    return type("StagedClassic", (classic_cls,), {"Steps": steps})


def _execute_cli_stages(args: argparse.Namespace) -> None:
    stages = STAGES if args.stage == "all" else (args.stage,)
    for stage in stages:
        path = generate(stage, args.pdk_root)
        _emit(path)
        if args.check_schema or args.run:
            manifest = json.loads(
                (path.parent / "manifest.json").read_text(encoding="utf-8")
            )
            flow = staged_flow_class()(
                str(path), pdk_root=manifest["pdk_root"]
            )
            if args.check_schema:
                _emit("LibreLane schema accepted (no synthesis/placement run)")
            if args.run:
                if (path.parent / "runs" / args.run_tag).exists():
                    raise StageOutputExistsError.existing_run()
                flow.start(tag=args.run_tag, to=args.to)


def main(argv: Sequence[str] | None = None) -> int:
    """Parse arguments, write stage files, and optionally run."""
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("stage", choices=(*STAGES, "all"))
    parser.add_argument("--pdk-root", type=Path)
    parser.add_argument(
        "--check-schema",
        action="store_true",
        help="load using installed LibreLane; no tools run",
    )
    parser.add_argument(
        "--run",
        action="store_true",
        help=(
            "explicitly run the custom Classic flow inside LibreLane "
            "environment"
        ),
    )
    parser.add_argument(
        "--to",
        default="OpenROAD.Floorplan",
        help="last step for explicit --run",
    )
    parser.add_argument(
        "--run-tag",
        default="staged",
        help="new run tag; existing runs are refused",
    )
    args = parser.parse_args(argv)
    if args.stage == "all" and args.run:
        parser.error("run one stage at a time")
    try:
        _execute_cli_stages(args)
    except (OSError, ValueError, ImportError) as error:
        parser.exit(1, f"error: {error}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

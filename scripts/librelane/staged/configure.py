#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generate isolated stage configs; never synthesize unless explicitly asked.

  python3 scripts/librelane/staged/configure.py cpu
  python3 scripts/librelane/staged/configure.py all --pdk-root target/pdk
  # Inside the repository's LibreLane image (NOT plain `librelane config.json`):
  python3 scripts/librelane/staged/configure.py cpu --check-schema
  python3 scripts/librelane/staged/configure.py cpu --run --to OpenROAD.Floorplan

The supported LibreLane Python extension is Floorplan.get_script_path(), with
Classic.Steps substituting a Floorplan subclass of the SAME step ID. There is no
FP_PRE/POST_* Tcl hook in 3.1.0.dev8. The wrapper sources the built-in floorplan,
applies our fences, then writes views again. Config meta deliberately names
StagedClassic so unmodified `librelane` fails rather than silently omitting fences.
A coordinator launcher must call staged_flow_class() (or this --run entry point).
No heavy flow is started by generation, schema checking, or unit tests.
"""

import argparse
import copy
import hashlib
import json
import math
import os
import re
import sys
from collections.abc import Sequence
from pathlib import Path
from typing import Any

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


def load_plan(path: Path = HERE / "plan.json") -> dict[str, Any]:
    plan: dict[str, Any] = json.loads(Path(path).read_text())
    return plan


def overlaps(a: Sequence[float], b: Sequence[float]) -> bool:
    return a[0] < b[2] and b[0] < a[2] and a[1] < b[3] and b[1] < a[3]


def contains(outer: Sequence[float], inner: Sequence[float]) -> bool:
    return (
        outer[0] <= inner[0] < inner[2] <= outer[2]
        and outer[1] <= inner[1] < inner[3] <= outer[3]
    )


def stage_regions(
    plan: dict[str, Any], stage: str
) -> dict[str, dict[str, Any]]:
    if stage not in STAGES:
        raise ValueError(
            f"unknown stage {stage!r}; choose {', '.join(STAGES)}"
        )
    masks = plan["stages"][stage]
    result = {}
    for name, original in plan["regions"].items():
        region = copy.deepcopy(original)
        kind = region["kind"]
        if kind not in ("cpu", "bridge", "etpu"):
            raise ValueError(f"unknown region kind: {kind}")
        if kind != "cpu" and not (
            masks[f"{kind}_mask"] & (1 << region["bit"])
        ):
            continue
        if stage == "full" and "full_rect" in region:
            region["rect"] = region["full_rect"]
        result[name] = region
    expected = (
        1 + masks["bridge_mask"].bit_count() + masks["etpu_mask"].bit_count()
    )
    if len(result) != expected:
        raise ValueError("region count does not cover stage masks")
    for name, region in result.items():
        rect = region["rect"]
        if (
            len(rect) != 4
            or not all(math.isfinite(v) for v in rect)
            or not contains(plan["die"], rect)
        ):
            raise ValueError(
                f"{stage}/{name}: invalid or out-of-die rectangle {rect}"
            )
        if "orientation" in region:
            raise ValueError(
                f"{name}: standard-cell regions cannot be rotated"
            )
        for other_name, other in result.items():
            if name < other_name and overlaps(rect, other["rect"]):
                raise ValueError(
                    f"{stage}: overlapping regions {name} and {other_name}"
                )
    return result


def tcl_atom(text: object) -> str:
    # Braced values preserve square brackets in generated instance names.
    text = str(text)
    if any(c in text for c in "{}\\\n\r"):
        raise ValueError(f"unsupported Tcl path/name: {text!r}")
    return "{" + text + "}"


def lef_size(path: Path) -> list[float]:
    match = re.search(
        r"\bSIZE\s+([0-9.]+)\s+BY\s+([0-9.]+)\s*;", path.read_text()
    )
    if not match:
        raise ValueError(f"missing LEF SIZE: {path}")
    return [float(match[1]), float(match[2])]


def macro_inventory(root: Path) -> list[dict[str, Any]]:
    """Read actual hardened outputs when present; never require CPU/eTPU macros."""
    result = []
    for lef in sorted((root / "target/librelane/macros").glob("*/*.lef")):
        libs = []
        for lib in sorted(lef.parent.glob("*.lib")):
            match = re.search(r"\barea\s*:\s*([0-9.]+)", lib.read_text())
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
    root: Path,
    pdk_root: Path,
    stage: str,
    plan: dict[str, Any],
    output: Path,
) -> tuple[dict[str, Any], dict[str, dict[str, Any]]]:
    root, pdk_root, output = map(
        lambda p: Path(p).resolve(), (root, pdk_root, output)
    )
    regions = stage_regions(plan, stage)
    staged = root / "scripts/librelane/staged"
    sources = [root / "systemverilog/rtl" / name for name in RTL]
    sources += [staged / "br_stage_grid.sv", staged / "br_stage.sv"]
    pdk = pdk_root / plan["pdk"]
    sram = pdk / "libs.ref/sg13cmos5l_sram"
    masks = plan["stages"][stage]
    config = {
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
        # LibreLane 3.1.0.dev8 Optional[List[str]], NOT a JSON parameter mapping.
        "SYNTH_PARAMETERS": [
            f"BRIDGE_MASK={masks['bridge_mask']}",
            f"ETPU_MASK={masks['etpu_mask']}",
        ],
        # Map hierarchically, then flatten before LibreLane's final stats.
        # Keeping modules leaves $paramod types counted as unmapped cells.
        # Yosys flatten retains instance-path prefixes for our logical fences.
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
                    for corner, suffix in (
                        ("nom_typ_1p20V_25C", "typ_1p20V_25C"),
                        ("nom_fast_1p32V_m40C", "fast_1p32V_m55C"),
                        ("nom_slow_1p08V_125C", "slow_1p08V_125C"),
                    )
                },
            }
        }
        # Actual SRAM remains a real hard macro, inside each bridge's logical region.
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
        # Both SRAM rows need a VPWR landing inside the VDDARRAY! band.
        # The saved full PDN fails at 50 um; 20 um passes its grid checker.
        config["PDN_HPITCH"] = 20
    return config, regions


def configured_input_files(config: dict[str, Any]) -> list[Path]:
    paths = list(config["VERILOG_FILES"])
    paths += [
        config[k]
        for k in ("PNR_SDC_FILE", "SIGNOFF_SDC_FILE", "KLAYOUT_DRC_RUNSET")
    ]
    paths.extend(config.get("MAGIC_DRC_MAGLEFS", []))
    for macro in config.get("MACROS", {}).values():
        for key in ("gds", "lef", "vh"):
            paths.extend(macro[key])
        for libs in macro["lib"].values():
            paths.extend(libs)
    return list(map(Path, paths))


def check_input_paths(config: dict[str, Any]) -> None:
    paths = configured_input_files(config) + list(
        map(Path, config["VERILOG_INCLUDE_DIRS"])
    )
    missing = [str(p) for p in paths if not p.exists()]
    if missing:
        raise ValueError("missing stage inputs:\n  " + "\n  ".join(missing))


def source_fingerprints(
    config: dict[str, Any],
    pdk_root: Path,
    extra_files: Sequence[Path] = (),
) -> dict[str, str]:
    pdk = (Path(pdk_root) / config["PDK"]).resolve(strict=True)
    # PDK defaults select these inputs outside the generated design config.
    # Hash installed library/technology trees rather than reimplementing Tcl
    # resolution. Do not walk the PDK's simulator trees or external tool installs.
    trees = [
        pdk / "libs.ref" / config["STD_CELL_LIBRARY"],
        pdk / "libs.ref/sg13cmos5l_io",
        *(
            pdk / "libs.tech" / name
            for name in (
                "librelane",
                "openroad",
                "klayout",
                "magic",
                "netgen",
                "parasitics",
            )
        ),
    ]
    if not trees[0].is_dir():
        raise ValueError(
            f"missing installed standard-cell library: {trees[0]}"
        )
    pending = configured_input_files(config) + list(map(Path, extra_files))
    pending.extend(tree for tree in trees if tree.exists())
    seen, files = set(), set()
    while pending:
        path = pending.pop()
        if path.name in {
            ".git",
            "__pycache__",
            ".pytest_cache",
            ".mypy_cache",
            ".ruff_cache",
        }:
            continue
        if path.suffix in {".pyc", ".pyo"}:
            continue
        path = path.resolve(strict=True)
        if path in seen:
            continue
        seen.add(path)
        if path.is_dir():
            pending.extend(path.iterdir())
        elif path.is_file():
            files.add(path)
    return {
        str(path): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(files)
    }


def region_data(
    plan: dict[str, Any],
    stage: str,
    regions: dict[str, dict[str, Any]],
) -> str:
    lines = [
        f"set ::staged_stage {tcl_atom(stage)}",
        f"set ::staged_max_util {plan['max_region_utilization']}",
        "set ::staged_regions {}",
    ]
    for name, region in regions.items():
        rect = " ".join(map(str, region["rect"]))
        prefixes = " ".join(tcl_atom(p) for p in region["prefixes"])
        lines.append(
            f"lappend ::staged_regions [list {tcl_atom(name)} {{{rect}}} {{{prefixes}}}]"
        )
    lines.append(
        f"set ::staged_expected_srams {plan['stages'][stage]['bridge_mask'].bit_count()}"
    )
    return "\n".join(lines) + "\n"


def generate(
    stage: str,
    pdk_root: Path | None = None,
    root: Path = ROOT,
    plan: dict[str, Any] | None = None,
) -> Path:
    root = Path(root).resolve()
    plan = load_plan() if plan is None else plan
    pdk_root = (
        Path(pdk_root)
        if pdk_root is not None
        else Path(os.environ.get("PDK_ROOT", root / "target/pdk"))
    ).resolve(strict=True)
    # Check every stage, including full, even when generating CPU only.
    for name in STAGES:
        stage_regions(plan, name)
    output = root / "target/brick-stages" / stage
    config, regions = make_config(root, pdk_root, stage, plan, output)
    check_input_paths(config)
    hook = root / "scripts/librelane/staged/floorplan.tcl"
    wrapper = (
        "source $::env(SCRIPTS_DIR)/openroad/floorplan.tcl\n"
        f"source {tcl_atom(output / 'regions.tcl')}\n"
        f"source {tcl_atom(hook)}\nwrite_views\n"
    )
    manifest = {
        "stage": stage,
        "pdk_root": str(pdk_root),
        "regions": regions,
        "status": plan["status"],
        "hardened_macro_inventory": macro_inventory(root),
        "hook": "Floorplan.get_script_path() subclass; execute with configure.py --run",
        "source_sha256": source_fingerprints(
            config, pdk_root, (hook, HERE / "plan.json")
        ),
    }
    files = {
        "config.json": json.dumps(config, indent=2, sort_keys=True) + "\n",
        "regions.tcl": region_data(plan, stage, regions),
        "floorplan-wrapper.tcl": wrapper,
        "manifest.json": json.dumps(manifest, indent=2, sort_keys=True) + "\n",
    }
    # Identical reruns are no-ops. NEVER overwrite differing user configs or Tcl.
    for name, content in files.items():
        path = output / name
        if path.exists() and (
            not path.is_file() or path.read_text() != content
        ):
            raise FileExistsError(
                f"refusing to overwrite {path}; move the old stage directory first"
            )
    output.mkdir(parents=True, exist_ok=True)
    for name, content in files.items():
        path = output / name
        if not path.exists():
            with path.open("x") as stream:
                stream.write(content)
    return output / "config.json"


def staged_flow_class() -> type:
    """Lazy import: generation needs only stdlib; launcher may import this API."""
    from librelane.flows import Flow
    from librelane.steps.openroad import Floorplan

    # These Tcl scripts source openroad/common/dpl.tcl in the pinned image.
    # OpenROAD-prefixed STA/checker/Python steps do not share that engine.
    dpl_steps = {
        "OpenROAD.RepairDesignPostGPL",
        "OpenROAD.DetailedPlacement",
        "OpenROAD.CTS",
        "OpenROAD.ResizerTimingPostCTS",
        "OpenROAD.RepairDesignPostGRT",
        "OpenROAD.ResizerTimingPostGRT",
    }

    class MacroLegalizer:
        def get_script_path(self) -> str:
            original: str = super().get_script_path()
            if not self.config.get("MACROS"):
                return original
            # 26Q4's negotiation legalizer strands fenced cells in cut-row
            # gaps around SRAM. Diamond search passes the same strict checks.
            if Path(original).suffix != ".tcl":
                raise ValueError(
                    f"{self.id}: legalizer wrapper requires Tcl: {original}"
                )
            wrapper = Path(self.step_dir) / "staged-legalizer.tcl"
            wrapper.write_text(
                "set ::staged_helpers_only 1\n"
                f"source {tcl_atom(HERE / 'floorplan.tcl')}\n"
                "unset ::staged_helpers_only\n"
                f"source {tcl_atom(Path(self.config['DESIGN_DIR']) / 'regions.tcl')}\n"
                "rename detailed_placement staged_detailed_placement\n"
                "proc detailed_placement {args} {\n"
                "    staged::repair_membership\n"
                "    uplevel 1 [list staged_detailed_placement "
                "-use_diamond_legalizer {*}$args]\n"
                "}\n"
                f"source {tcl_atom(original)}\n"
            )
            return str(wrapper)

    class StagedFloorplan(Floorplan):
        # Retain the Classic ID so --to and ordinal step checks remain valid.
        def get_script_path(self) -> str:
            return str(
                Path(self.config["DESIGN_DIR"]) / "floorplan-wrapper.tcl"
            )

    class StagedClassic(Flow.factory.get("Classic")):
        Steps = [
            type(f"Staged{step.__name__}", (MacroLegalizer, step), {})
            if step.id in dpl_steps
            else step
            for step in (
                StagedFloorplan if step is Floorplan else step
                for step in Flow.factory.get("Classic").Steps
            )
        ]

    return StagedClassic


def main(argv: Sequence[str] | None = None) -> int:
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
        help="explicitly run the custom Classic flow inside LibreLane environment",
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
        for stage in STAGES if args.stage == "all" else (args.stage,):
            path = generate(stage, args.pdk_root)
            print(path)
            if args.check_schema or args.run:
                manifest = json.loads(
                    (path.parent / "manifest.json").read_text()
                )
                flow = staged_flow_class()(
                    str(path), pdk_root=manifest["pdk_root"]
                )
                if args.check_schema:
                    print(
                        "LibreLane schema accepted (no synthesis/placement run)"
                    )
                if args.run:
                    if (path.parent / "runs" / args.run_tag).exists():
                        raise FileExistsError(
                            "run already exists; choose another --run-tag"
                        )
                    flow.start(tag=args.run_tag, to=args.to)
    except (OSError, ValueError, ImportError) as error:
        parser.exit(1, f"error: {error}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

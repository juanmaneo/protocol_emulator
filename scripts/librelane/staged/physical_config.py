#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generate the single-brick U flow; never launch tools from this CLI.

Run from the repository root with ``python3 -m
scripts.librelane.staged.physical_config all``. Inside LibreLane, use
``physical_flow_class()(config_path, pdk_root=...)`` and call ``start``.
Plain Classic is deliberately not named in the generated configuration.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import importlib
import json
import math
import sys
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from decimal import Decimal
from enum import Enum
from pathlib import Path
from typing import Any, Protocol, TypeAlias, cast

from scripts.librelane.staged import configure

Json: TypeAlias = (
    str | int | float | bool | list["Json"] | dict[str, "Json"] | None
)
RECTANGLE_COORDINATES = 4
PDN_HPITCH_UM = 20
ECO_RESERVATION_HOOK = "scripts/librelane/staged/eco_reservation.tcl"
PDN_KEYS = (
    "design__power_grid_violation__count",
    "design__power_grid_violation__count__net:VPWR",
    "design__power_grid_violation__count__net:VGND",
)
PLACEMENT_KEY = "design__violations"
LEGALIZATION_STEPS = frozenset(
    {
        "OpenROAD.RepairDesignPostGPL",
        "OpenROAD.DetailedPlacement",
        "OpenROAD.CTS",
        "OpenROAD.ResizerTimingPostCTS",
        "OpenROAD.RepairDesignPostGRT",
        "OpenROAD.ResizerTimingPostGRT",
        "OpenROAD.DiodeInsertion",
        "OpenROAD.DetailedRouting",
    }
)
ANTENNA_STEPS = frozenset(
    {"OpenROAD.DiodeInsertion", "OpenROAD.DetailedRouting"}
)
GLOBAL_STEPS = frozenset(
    {"OpenROAD.GlobalPlacementSkipIO", "OpenROAD.GlobalPlacement"}
)


class PhysicalConfigError(configure.StageConfigError):
    """Reject unsafe, incomplete or incompatible physical inputs."""


class PhysicalGateError(PhysicalConfigError):
    """Stop a physical run at a missing or failing metric."""


class Variant(Enum):
    """Enumerate actual low/high-neighbour elaborations."""

    STANDALONE = "standalone"
    LOW_END = "low-end"
    HIGH_END = "high-end"
    MIDDLE = "middle"

    @property
    def parameters(self) -> tuple[str, ...]:
        """Cascade flags with unchanged fabric and arithmetic sizes."""
        low = int(self in {Variant.HIGH_END, Variant.MIDDLE})
        high = int(self in {Variant.LOW_END, Variant.MIDDLE})
        return (
            f"HAS_LO={low}",
            f"HAS_HI={high}",
            "N_EXT=8",
            "N_LUT=4",
            "N_OUT=8",
            "ACC_W=32",
        )


@dataclass(frozen=True, slots=True)
class Target:
    """Hold a checked JSON plan and its concrete production inputs."""

    plan: dict[str, Json]
    sources: tuple[Path, ...]
    hook: Path


def _object(value: object) -> dict[str, Json]:
    if not isinstance(value, dict) or not all(
        isinstance(key, str) for key in value
    ):
        message = "expected a JSON object"
        raise PhysicalConfigError(message)
    # Cast only at the JSON decoding boundary.
    return cast("dict[str, Json]", value)


def _contained_file(root: Path, relative: str) -> Path:
    path = root / relative
    if Path(relative).is_absolute() or ".." in Path(relative).parts:
        message = f"unsafe input path: {relative}"
        raise PhysicalConfigError(message)
    resolved = path.resolve(strict=True)
    if not resolved.is_relative_to(root) or not resolved.is_file():
        message = f"input escapes root or is not a file: {path}"
        raise PhysicalConfigError(message)
    configure.tcl_atom(resolved)
    return resolved


def _strings(value: Json) -> tuple[str, ...]:
    if not isinstance(value, list) or not all(
        isinstance(item, str) for item in value
    ):
        message = "expected a list of strings"
        raise PhysicalConfigError(message)
    return tuple(cast("list[str]", value))


def _rectangle(value: Json) -> tuple[float, ...]:
    if not isinstance(value, list) or len(value) != RECTANGLE_COORDINATES:
        message = "expected four rectangle coordinates"
        raise PhysicalConfigError(message)
    if not all(
        isinstance(item, (int, float))
        and not isinstance(item, bool)
        and math.isfinite(item)
        for item in value
    ):
        message = "rectangle must have finite numeric coordinates"
        raise PhysicalConfigError(message)
    return tuple(float(cast("float", item)) for item in value)


def load_target(root: Path, variant: Variant) -> Target:
    """Load current inputs; reject legacy and escaping paths."""
    resolved_root = root.resolve(strict=True)
    plan_file = _contained_file(
        resolved_root, "scripts/librelane/staged/plan.json"
    )
    raw = _object(json.loads(plan_file.read_text(encoding="utf-8")))
    plan = copy.deepcopy(_object(raw.get("physical_target")))
    if (
        plan.get("top") != "br_brick"
        or plan.get("sram_master") != configure.SRAM
        or plan.get("sram_instance") != "data_sram/u_macro"
        or plan.get("synth_parameters") != list(Variant.MIDDLE.parameters)
    ):
        message = "physical_target must describe the full current br_brick"
        raise PhysicalConfigError(message)
    if plan.get("pdn_hpitch_um") != PDN_HPITCH_UM:
        message = "physical_target requires characterized 20 um PDN pitch"
        raise PhysicalConfigError(message)
    reservation = plan.get("eco_row_reservation", 0)
    if (
        not isinstance(reservation, int)
        or isinstance(reservation, bool)
        or reservation not in {0, 1}
    ):
        message = "eco_row_reservation must be integer 0 or 1"
        raise PhysicalConfigError(message)
    names = _strings(plan.get("sources"))
    if (
        len(names) != len(set(names))
        or "br_brick.sv" not in names
        or any("cache" in name or "stage" in name for name in names)
    ):
        message = "duplicate, missing top, or legacy physical source"
        raise PhysicalConfigError(message)
    sources = tuple(
        _contained_file(resolved_root / "systemverilog/rtl", name)
        for name in names
    )
    hook_name = plan.get("hook")
    if (
        not isinstance(hook_name, str)
        or hook_name != "scripts/librelane/staged/physical.tcl"
    ):
        message = "physical_target must use the audited physical.tcl hook"
        raise PhysicalConfigError(message)
    hook = _contained_file(resolved_root, hook_name)
    die = _rectangle(plan.get("die"))
    regions = _object(plan.get("regions"))
    rectangles = {
        name: _rectangle(_object(spec).get("rect"))
        for name, spec in regions.items()
    }
    for name, rect in rectangles.items():
        if not configure.contains(die, rect) or any(
            configure.overlaps(rect, other)
            for key, other in rectangles.items()
            if key != name
        ):
            message = f"invalid or overlapping physical region: {name}"
            raise PhysicalConfigError(message)
    plan["synth_parameters"] = list(variant.parameters)
    return Target(plan=plan, sources=sources, hook=hook)


def tcl_value(value: Json) -> str:
    """Serialize data without evaluating Tcl commands."""
    if isinstance(value, dict):
        return (
            "[dict create "
            + " ".join(
                f"{configure.tcl_atom(key)} {tcl_value(item)}"
                for key, item in value.items()
            )
            + "]"
        )
    if isinstance(value, list):
        return "[list " + " ".join(map(tcl_value, value)) + "]"
    if isinstance(value, str):
        return configure.tcl_atom(value)
    if isinstance(value, bool) or value is None:
        message = "null and booleans are not physical Tcl data"
        raise PhysicalConfigError(message)
    if not math.isfinite(value):
        message = "non-finite physical Tcl data"
        raise PhysicalConfigError(message)
    return str(value)


def validate_metrics(
    metrics: Mapping[str, object], *, placement: bool = False
) -> None:
    """Require real zero counters; never invent early-stop metrics."""
    required = (*PDN_KEYS, PLACEMENT_KEY) if placement else PDN_KEYS
    keys = set(required) | {
        key
        for key in metrics
        if key.startswith(PDN_KEYS[0])
        or (
            placement
            and key.endswith("count")
            and ("overlap" in key.lower() or "padding" in key.lower())
        )
    }
    for key in sorted(keys):
        value = metrics.get(key)
        if (
            isinstance(value, bool)
            or not isinstance(value, (int, float, Decimal))
            or not math.isfinite(value)
            or value != 0
        ):
            message = f"STOP: missing, invalid or nonzero metric {key}={value}"
            raise PhysicalGateError(message)


def wrapper_text(output: Path, step_id: str, original: str) -> str:
    """Build an executable wrapper for an OpenROAD boundary."""
    atom = configure.tcl_atom
    prefix = (
        f"source {atom(output / 'plan.tcl')}\n"
        f"source {atom(output / 'hooks/physical.tcl')}\n"
        f"source {atom(output / 'hooks/eco_reservation.tcl')}\n"
        "physical::validate $::physical_plan\n"
    )
    if step_id == "OpenROAD.Floorplan":
        return (
            prefix + f"source {atom(original)}\n"
            "physical::apply $::physical_plan\nwrite_views\n"
        )
    if step_id not in GLOBAL_STEPS | LEGALIZATION_STEPS:
        message = f"unsupported physical wrapper step: {step_id}"
        raise PhysicalConfigError(message)
    if Path(original).suffix != ".tcl":
        message = f"physical wrapper requires Tcl: {original}"
        raise PhysicalConfigError(message)
    before_cts = (
        "physical::require_zero_placement $::physical_metrics\n"
        if step_id in ANTENNA_STEPS | {"OpenROAD.CTS"}
        else ""
    )
    pre_geometry = (
        "    physical::audit_outlines $::physical_plan\n"
        if step_id in ANTENNA_STEPS | {"OpenROAD.CTS"}
        else ""
    )
    if step_id in ANTENNA_STEPS:
        pre_geometry += (
            "    set ::physical_antenna_origins [physical::locations]\n"
            "    physical::record_input $::physical_plan "
            f"{atom(output / 'insertion-inputs.tcl-list')} "
            "$::physical_antenna_origins\n"
        )
    legalizer = ""
    antenna = ""
    if step_id == "OpenROAD.DetailedRouting":
        antenna = (
            "rename repair_antennas physical_original_antenna_repair\n"
            "proc repair_antennas {args} {\n"
            "    set before [physical::locations]\n"
            "    set result [uplevel 1 [list "
            "physical_original_antenna_repair {*}$args]]\n"
            "    set ::physical_antenna_origins "
            "[physical::audit_antenna_insertion $::physical_antenna_origins "
            "$::env(PL_MAX_DISPLACEMENT_X) "
            "$::env(PL_MAX_DISPLACEMENT_Y)]\n"
            "    physical::record_input $::physical_plan "
            f"{atom(output / 'antenna-insertions.tcl-list')} "
            "$::physical_antenna_origins\n"
            # Native DRT skips rerouting when no diode was inserted.
            # Keep its wires, and prove that no cell was moved either.
            "    if {$result == 0} {\n"
            "        physical::audit_unchanged $before\n"
            "    } else {\n"
            "        physical::ripup_signals\n"
            "        physical::repair $::physical_plan\n"
            "        source $::env(SCRIPTS_DIR)/openroad/common/dpl.tcl\n"
            "        source $::env(SCRIPTS_DIR)/openroad/common/grt.tcl\n"
            "    }\n"
            # Supply aliases are derived Tcl state, not config vars.
            # Initialize as native PDN does before reconnecting diodes.
            "    source $::env(SCRIPTS_DIR)/openroad/common/"
            "set_power_nets.tcl\n"
            "    set_global_connections\n"
            "    check_placement -verbose\n"
            "    physical::audit_outlines $::physical_plan\n"
            "    check_power_grid -net VPWR\n"
            "    check_power_grid -net VGND\n"
            "    return $result\n}\n"
        )
    finish = "physical::repair $::physical_plan\n"
    if step_id == "OpenROAD.DetailedRouting":
        finish = (
            "physical::audit_displacement $::physical_antenna_origins "
            "$::env(PL_MAX_DISPLACEMENT_X) "
            "$::env(PL_MAX_DISPLACEMENT_Y)\n"
            "physical::record_input $::physical_plan "
            f"{atom(output / 'route-inputs.tcl-list')} "
            "$::physical_antenna_origins\n" + finish
        )
    if step_id == "OpenROAD.DiodeInsertion":
        finish = (
            "physical::audit_antenna_insertion $::physical_antenna_origins "
            "$::env(PL_MAX_DISPLACEMENT_X) "
            "$::env(PL_MAX_DISPLACEMENT_Y)\n"
            + finish
            + "source $::env(SCRIPTS_DIR)/openroad/common/dpl.tcl\n"
            "source $::env(SCRIPTS_DIR)/openroad/common/grt.tcl\n"
        )
    if step_id in LEGALIZATION_STEPS:
        reference = ""
        if step_id in ANTENNA_STEPS:
            reference = (
                "    dict for {name origin} $::physical_antenna_origins {\n"
                "        dict set origins $name $origin\n"
                "    }\n"
            )
        # Negotiation recovery can leave power pins blocked or cells off
        # a cut row. Both audits retain the FIRST origins. The finishing
        # pass never rebases a displacement budget.
        polish = ""
        if step_id in {
            "OpenROAD.RepairDesignPostGPL",
            "OpenROAD.ResizerTimingPostCTS",
            "OpenROAD.RepairDesignPostGRT",
            *ANTENNA_STEPS,
        }:
            polish = (
                "    if {[dict get $::physical_plan top] eq "
                '"tt_um_protocol_emulator"} {\n'
                "        set result [uplevel 1 [list "
                "physical_original_placement -incremental "
                "-use_diamond_legalizer {*}$args]]\n"
                "        physical::audit_displacement $origins "
                "$::env(PL_MAX_DISPLACEMENT_X) "
                "$::env(PL_MAX_DISPLACEMENT_Y)\n"
                "    }\n"
            )
        # CTS inserts off-row loads. Pinned negotiation can exceed their
        # raw-origin budget; native diamond passed the same CTS input.
        negotiation = ""
        if step_id != "OpenROAD.CTS":
            # Repacking an already routed design can strand existing
            # diodes. Incremental negotiation retains its legal cells;
            # the same original-origin and PG guards still apply.
            tt_options = (
                "{-incremental}"
                if step_id == "OpenROAD.DetailedRouting"
                else "{}"
            )
            negotiation = (
                "    if {[dict get $::physical_plan top] eq "
                f'"tt_um_protocol_emulator"}} {{ set options {tt_options} }}\n'
            )
        legalizer = (
            "rename detailed_placement physical_original_placement\n"
            "proc detailed_placement {args} {\n"
            "    physical::repair $::physical_plan\n"
            "    set origins [physical::locations]\n"
            + reference
            + "    physical::record_input $::physical_plan "
            f"{atom(output / 'legalization-inputs.tcl-list')} $origins\n"
            "    set options {-use_diamond_legalizer}\n"
            + negotiation
            + "    set result [uplevel 1 [list physical_original_placement "
            "{*}$options {*}$args]]\n"
            "    physical::audit_displacement $origins "
            "$::env(PL_MAX_DISPLACEMENT_X) "
            "$::env(PL_MAX_DISPLACEMENT_Y)\n"
            + polish
            + "    return $result\n}\n"
        )
        finish += (
            "check_placement -verbose\n"
            "physical::audit_outlines $::physical_plan\n"
            # Old PDN counters cannot qualify newly placed PG pins.
            "check_power_grid -net VPWR\n"
            "check_power_grid -net VGND\n"
        )
    return (
        prefix + f"source {atom(output / 'current-metrics.tcl')}\n"
        "physical::require_zero_pdn $::physical_metrics\n"
        + before_cts
        + "proc physical::after_read {command code result operation} {\n"
        "    if {$code != 0} { return }\n"
        + pre_geometry
        + "    physical::repair $::physical_plan\n"
        "    physical_eco::sync $::physical_plan "
        f"{atom(step_id)} "
        f"{atom(output / 'eco-reservation-history.tcl-list')}\n"
        "}\n"
        # Stock scripts re-source io.tcl and redefine read_current_odb.
        # Install the read trace AFTER each successful io.tcl source.
        "proc physical::after_source {command code result operation} {\n"
        "    if {$code == 0 && [file normalize [lindex $command end]] eq "
        "[file normalize $::env(SCRIPTS_DIR)/openroad/common/io.tcl]} {\n"
        "        trace remove execution ::read_current_odb leave "
        "::physical::after_read\n"
        "        trace add execution ::read_current_odb leave "
        "::physical::after_read\n    }\n}\n"
        "trace add execution ::source leave ::physical::after_source\n"
        + legalizer
        + antenna
        + f"source {atom(original)}\n"
        + "trace remove execution ::source leave ::physical::after_source\n"
        + finish
        + "write_views\n"
    )


def _write_files(output: Path, files: Mapping[str, str]) -> None:
    if output.is_symlink():
        message = f"refusing symlink output: {output}"
        raise PhysicalConfigError(message)
    for name, content in files.items():
        path = output / name
        if (
            not path.resolve().is_relative_to(output.resolve())
            or path.is_symlink()
        ):
            message = f"unsafe generated output: {path}"
            raise PhysicalConfigError(message)
        if path.exists() and (
            not path.is_file() or path.read_text(encoding="utf-8") != content
        ):
            raise configure.StageOutputExistsError.differing_file(path)
    for name, content in files.items():
        path = output / name
        path.parent.mkdir(parents=True, exist_ok=True)
        if not path.exists():
            with path.open("x", encoding="utf-8") as stream:
                stream.write(content)


def _apply_wrapper(
    config: dict[str, Any],
    target: Target,
    *,
    root: Path,
    pdk_root: Path,
    tt_config: Path,
) -> tuple[Path, ...]:
    """Merge external TT configuration at its JSON boundary."""
    canonical = _contained_file(root, "tiny_tapeout/src/config.json")
    canonical_text = canonical.read_text(encoding="utf-8")
    # Resolve the longer prefix first: pdk_dir:: contains dir::.
    resolved_text = canonical_text.replace(
        "pdk_dir::", f"{pdk_root / str(config['PDK'])}/"
    ).replace("dir::", f"{canonical.parent}/")
    # Drop legacy characterization AREA 0; only the wrapper's own config
    # may override production mapping.
    config.pop("SYNTH_STRATEGY", None)
    config.update(_object(json.loads(resolved_text)))
    harness = _object(json.loads(tt_config.read_text(encoding="utf-8")))
    if (
        harness.get("DESIGN_NAME") != "tt_um_protocol_emulator"
        or harness.get("DIE_AREA") != "0 0 1724.16 710.64"
    ):
        message = "wrong TT harness design or fixed die"
        raise PhysicalConfigError(message)
    expected_sources = (
        *target.sources,
        _contained_file(
            root, "systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv"
        ),
    )
    if (
        tuple(
            Path(name).resolve(strict=True)
            for name in _strings(harness.get("VERILOG_FILES"))
        )
        != expected_sources
    ):
        message = "TT sources must contain the complete current wrapper"
        raise PhysicalConfigError(message)
    # physical.tcl and floorplan.tcl own one SRAM plus fenced soft
    # logic; hardened blocks need a hierarchical port of those hooks.
    hard_blocks = sorted(
        set(_object(config.get("MACROS"))) - {target.plan["sram_master"]}
    )
    if hard_blocks:
        message = (
            "TT config.json has hardened blocks "
            f"({', '.join(hard_blocks)}); the staged physical flow only "
            "supports the single-SRAM soft-fence floorplan"
        )
        raise PhysicalConfigError(message)
    config.update(harness)
    config["DIE_AREA"] = target.plan["die"]
    config["meta"] = {"version": 2, "flow": "PhysicalClassic"}
    config["SYNTH_PARAMETERS"] = []
    # Staged hooks own all fences, not the legacy PDN_CFG CPU fence.
    # Power is still generated by the unchanged PDK grid implementation.
    config.pop("PDN_CFG", None)
    # The wrapper fence drop runs in a Classic PadRing step that
    # PhysicalClassic does not have.
    config.pop("PAD_CFG", None)
    for guard in ("RUN_KLAYOUT_DRC", "RUN_KLAYOUT_XOR"):
        config[guard] = True
    target.plan["top"] = "tt_um_protocol_emulator"
    target.plan["sram_instance"] = "brick/data_sram/u_macro"
    return (
        canonical,
        _contained_file(root, "tiny_tapeout/info.yaml"),
        tt_config.resolve(strict=True),
        Path(str(config["FP_DEF_TEMPLATE"])),
    )


def generate(
    variant: Variant,
    *,
    root: Path = configure.ROOT,
    pdk_root: Path | None = None,
    output_root: Path | None = None,
    tt_config: Path | None = None,
) -> Path:
    """Generate immutable config, copied hooks and an input manifest.

    Existing identical output is reusable; differing output is never
    overwritten. PDK views and fingerprints use the public legacy API,
    but no legacy source, top, mask or floorplan is retained. A separate
    output_root below root/target preserves earlier runs after edits.
    tt_config integrates the pinned harness and host-enabled wrapper
    with the same U geometry and guards; it requires standalone.
    """
    resolved_root = root.resolve(strict=True)
    resolved_pdk = (pdk_root or resolved_root / "target/pdk").resolve(
        strict=True
    )
    target = load_target(resolved_root, variant)
    full_plan = configure.load_plan(
        resolved_root / "scripts/librelane/staged/plan.json"
    )
    config, _ = configure.make_config(
        root=resolved_root,
        pdk_root=resolved_pdk,
        stage="bridge",
        plan=full_plan,
    )
    config.update(
        {
            "meta": {"version": 2, "flow": "PhysicalClassic"},
            "DESIGN_NAME": target.plan["top"],
            "VERILOG_FILES": [str(path) for path in target.sources],
            "VERILOG_INCLUDE_DIRS": [str(resolved_root / "systemverilog/rtl")],
            "SYNTH_PARAMETERS": list(variant.parameters),
            "SYNTH_HIERARCHY_MODE": "deferred_flatten",
            "DIE_AREA": target.plan["die"],
            "CLOCK_PERIOD": target.plan["clock_period_ns"],
            "PDN_MACRO_CONNECTIONS": target.plan["pdn_macro_connections"],
            # Short upper VDDARRAY! pins are missed by 50 um straps.
            "PDN_HPITCH": target.plan["pdn_hpitch_um"],
            "ERROR_ON_PDN_VIOLATIONS": True,
            "FP_MACRO_HORIZONTAL_HALO": target.plan["sram_halo_um"],
            "FP_MACRO_VERTICAL_HALO": target.plan["sram_halo_um"],
        }
    )
    wrapper_inputs: tuple[Path, ...] = ()
    if tt_config is not None:
        if variant is not Variant.STANDALONE:
            message = "the TT wrapper requires the standalone variant"
            raise PhysicalConfigError(message)
        wrapper_inputs = _apply_wrapper(
            config,
            target,
            root=resolved_root,
            pdk_root=resolved_pdk,
            tt_config=tt_config,
        )
    # Native slew/cap subclasses default to matching no corners, even
    # when TIMING_VIOLATION_CORNERS covers every corner. Keep electrical
    # failures fatal after merging external harness defaults as well.
    for key in (
        "MAX_SLEW_VIOLATION_CORNERS",
        "MAX_CAP_VIOLATION_CORNERS",
    ):
        config[key] = ["*"]
    if target.plan.get("eco_row_reservation", 0) == 1 and tt_config is None:
        message = "ECO row reservation requires the current TT wrapper"
        raise PhysicalConfigError(message)
    configure.check_input_paths(config)
    macro = config["MACROS"][configure.SRAM]
    # Deferred flatten emits dotted names; this field is not a regex.
    macro["instances"] = {
        str(target.plan["sram_instance"]).replace("/", "."): {
            "location": target.plan["sram_origin"],
            "orientation": "N",
        }
    }
    if (
        list(config["MACROS"]) != [target.plan["sram_master"]]
        or list(configure.lef_size(Path(macro["lef"][0])))
        != target.plan["sram_size"]
    ):
        message = "single SRAM views disagree with physical_target"
        raise PhysicalConfigError(message)
    expected_power = [
        "data_sram[./]u_macro VPWR VGND VDD! VSS!",
        "data_sram[./]u_macro VPWR VGND VDDARRAY! VSS!",
    ]
    if tt_config is not None:
        expected_power = [
            "^brick[.]data_sram[.]u_macro$ VPWR VGND VDD! VSS!",
            "^brick[.]data_sram[.]u_macro$ VPWR VGND VDDARRAY! VSS!",
        ]
    if config["PDN_MACRO_CONNECTIONS"] != expected_power:
        message = "both SRAM supply hookups are required"
        raise PhysicalConfigError(message)
    output = (
        resolved_root
        / (output_root or Path("target/physical-brick"))
        / variant.value
    )
    if not output.resolve().is_relative_to(resolved_root / "target"):
        message = "physical output escapes target directory"
        raise PhysicalConfigError(message)
    helper = _contained_file(
        resolved_root, "scripts/librelane/staged/floorplan.tcl"
    )

    files = {
        "config.json": json.dumps(config, indent=2, sort_keys=True) + "\n",
        "plan.tcl": f"set ::physical_plan {tcl_value(target.plan)}\n",
        "hooks/physical.tcl": target.hook.read_text(encoding="utf-8"),
        "hooks/eco_reservation.tcl": _contained_file(
            resolved_root, ECO_RESERVATION_HOOK
        ).read_text(encoding="utf-8"),
        "hooks/floorplan.tcl": helper.read_text(encoding="utf-8"),
        "floorplan-wrapper.tcl": wrapper_text(
            output,
            "OpenROAD.Floorplan",
            "$::env(SCRIPTS_DIR)/openroad/floorplan.tcl",
        ).replace(
            "{$::env(SCRIPTS_DIR)/openroad/floorplan.tcl}",
            "$::env(SCRIPTS_DIR)/openroad/floorplan.tcl",
        ),
    }
    extra = (
        target.hook,
        helper,
        resolved_root / ECO_RESERVATION_HOOK,
        resolved_root / "scripts/librelane/staged/plan.json",
        Path(__file__).resolve(),
        Path(configure.__file__).resolve(),
        *wrapper_inputs,
    )
    manifest = {
        "variant": variant.value,
        "pdk_root": str(resolved_pdk),
        "scope": "single-brick characterization, NOT TT pin/signoff proof",
        "flow_api": (
            "scripts.librelane.staged.physical_config.physical_flow_class"
        ),
        "source_sha256": configure.source_fingerprints(
            config, resolved_pdk, extra
        ),
        "generated_sha256": {
            name: hashlib.sha256(text.encode()).hexdigest()
            for name, text in files.items()
        },
    }
    files["manifest.json"] = (
        json.dumps(manifest, indent=2, sort_keys=True) + "\n"
    )
    _write_files(output, files)
    return output / "config.json"


def verify_inputs(config_path: Path) -> None:
    """Reject changed sources, views, configuration or copied hooks."""
    resolved = config_path.resolve(strict=True)
    if resolved.name != "config.json":
        message = f"not the generated physical config: {resolved}"
        raise PhysicalConfigError(message)
    output = resolved.parent
    manifest = _object(
        json.loads((output / "manifest.json").read_text(encoding="utf-8"))
    )
    if "config.json" not in _object(manifest.get("generated_sha256")):
        message = "manifest does not hash the physical config"
        raise PhysicalConfigError(message)
    for group in ("source_sha256", "generated_sha256"):
        for name, digest in _object(manifest.get(group)).items():
            path = Path(name) if group == "source_sha256" else output / name
            if (
                group == "generated_sha256"
                and not path.resolve().is_relative_to(output)
            ):
                message = f"unsafe manifest output: {name}"
                raise PhysicalConfigError(message)
            if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
                message = f"stale physical input: {path}"
                raise PhysicalConfigError(message)


class _PhysicalStep(Protocol):
    config: Mapping[str, object]
    id: str
    step_dir: str


class _MetricState(Protocol):
    metrics: Mapping[str, object]


def _wrapped_step(base: type[Any]) -> type[Any]:
    """Adapt the LibreLane plugin boundary without global patches."""

    def get_script_path(self: _PhysicalStep) -> str:
        original = str(base.get_script_path(self))
        if self.id == "OpenROAD.GeneratePDN":
            return original
        if self.id == "OpenROAD.Floorplan":
            return str(
                Path(str(self.config["DESIGN_DIR"])) / "floorplan-wrapper.tcl"
            )
        wrapper = Path(self.step_dir) / "physical-wrapper.tcl"
        wrapper.write_text(
            wrapper_text(Path(self.step_dir), self.id, original),
            encoding="utf-8",
        )
        return str(wrapper)

    def run(
        self: _PhysicalStep, state_in: _MetricState, **kwargs: object
    ) -> tuple[object, dict[str, object]]:
        if self.id in GLOBAL_STEPS | LEGALIZATION_STEPS:
            metrics = dict(state_in.metrics)
            validate_metrics(
                metrics,
                placement=self.id in ANTENNA_STEPS | {"OpenROAD.CTS"},
            )
            design = Path(str(self.config["DESIGN_DIR"]))
            # Step-local files prevent cross-run races between tags.
            step_dir = Path(self.step_dir)
            for name in (
                "plan.tcl",
                "hooks/physical.tcl",
                "hooks/eco_reservation.tcl",
                "hooks/floorplan.tcl",
            ):
                destination = step_dir / name
                destination.parent.mkdir(parents=True, exist_ok=True)
                destination.write_bytes((design / name).read_bytes())
            selected: dict[str, Json] = {
                key: float(cast("float", value))
                for key, value in metrics.items()
                if key.startswith(PDN_KEYS[0]) or key == PLACEMENT_KEY
            }
            (step_dir / "current-metrics.tcl").write_text(
                f"set ::physical_metrics {tcl_value(selected)}\n",
                encoding="utf-8",
            )
        views, updates = cast(
            "tuple[object, dict[str, object]]",
            base.run(self, state_in, **kwargs),
        )
        if self.id == "OpenROAD.GeneratePDN":
            validate_metrics(updates)
        elif self.id in LEGALIZATION_STEPS:
            # Placement must be from THIS invocation, not stale state.
            combined = dict(state_in.metrics)
            combined.pop(PLACEMENT_KEY, None)
            combined.update(updates)
            validate_metrics(combined, placement=True)
        return views, updates

    return type(
        f"Physical{base.__name__}",
        (base,),
        {"get_script_path": get_script_path, "run": run},
    )


def physical_flow_class() -> type[Any]:
    """Return the runnable Classic plugin with U/PDN/CTS gates.

    Import LibreLane only here, so generation and unit tests need no EDA
    installation. Dynamic types are confined to this untyped plugin API.
    """
    flows = importlib.import_module("librelane.flows")
    classic: type[Any] = flows.Flow.factory.get("Classic")
    wrapped = (
        GLOBAL_STEPS
        | LEGALIZATION_STEPS
        | {"OpenROAD.Floorplan", "OpenROAD.GeneratePDN"}
    )
    found = {step.id for step in classic.Steps}
    required = (wrapped - {"OpenROAD.DiodeInsertion"}) | {
        "OpenROAD.RepairAntennas"
    }
    if not required.issubset(found):
        message = f"incompatible Classic step list: missing {required - found}"
        raise PhysicalConfigError(message)
    placement = next(
        step
        for step in classic.Steps
        if step.id == "OpenROAD.DetailedPlacement"
    )
    steps: list[type[Any]] = []
    for step in classic.Steps:
        # The floorplan hook already fixes the SRAM.
        adapted = step
        if step.id == "Odb.ManualMacroPlacement":
            continue
        if step.id == "OpenROAD.RepairAntennas":
            if tuple(child.id for child in step.Steps) != (
                "OpenROAD.DiodeInsertion",
                "OpenROAD.CheckAntennas",
            ):
                message = "incompatible antenna repair substeps"
                raise PhysicalConfigError(message)
            adapted = type(
                "PhysicalRepairAntennas",
                (step,),
                {
                    "Steps": [
                        _wrapped_step(child) if child.id in wrapped else child
                        for child in step.Steps
                    ]
                },
            )
        elif step.id in wrapped:
            adapted = _wrapped_step(step)
            if step.id == "OpenROAD.DetailedRouting":
                # Native DRT does not legalize cells. Our antenna repair
                # does, so export the actual pinned DPL definitions too.
                existing = {variable.name for variable in step.config_vars}
                adapted.config_vars = [
                    *step.config_vars,
                    *(
                        variable
                        for variable in placement.config_vars
                        if variable.name not in existing
                    ),
                ]
        steps.append(adapted)

    def initialize(self: object, config: str, **kwargs: object) -> None:
        verify_inputs(Path(config))
        constructor = cast("Callable[..., None]", classic.__init__)
        constructor(self, config, **kwargs)

    return type(
        "PhysicalClassic",
        (classic,),
        {"Steps": steps, "__init__": initialize},
    )


def main(argv: Sequence[str] | None = None) -> int:
    """Write selected variants; running tools is always separate."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "variant", choices=[v.value for v in Variant] + ["all"]
    )
    parser.add_argument("--pdk-root", type=Path)
    parser.add_argument(
        "--tt-config",
        type=Path,
        help="pinned tt-support-tools librelane_user_config JSON",
    )
    parser.add_argument(
        "--output-root",
        type=Path,
        help="variant directory parent below target (preserves older runs)",
    )
    args = parser.parse_args(argv)
    variants = (
        tuple(Variant) if args.variant == "all" else (Variant(args.variant),)
    )
    for variant in variants:
        try:
            path = generate(
                variant,
                pdk_root=args.pdk_root,
                output_root=args.output_root,
                tt_config=args.tt_config,
            )
        except (OSError, ValueError) as error:
            parser.exit(1, f"error: {error}\n")
        else:
            sys.stdout.write(f"{path}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

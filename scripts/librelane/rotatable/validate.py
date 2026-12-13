"""Check pin classes and rotations without EDA tools or output files."""

from __future__ import annotations

import argparse
import re
import sys
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path

PinRule = tuple[str, re.Pattern[str], int]
Endpoint = tuple[int, str]
ClientTable = Mapping[str, Sequence[Endpoint]]
BridgeTable = Mapping[str, tuple[str, ...]]
CornerRow = tuple[str, int, str, str]
CLIENT_IDS = (1, 2)
CORNER_WIDTH = 2

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
RTL_DIR = ROOT / "systemverilog" / "rtl"
VECTORS = {"N": (0, 1), "E": (1, 0), "S": (0, -1), "W": (-1, 0)}
BRIDGE_ORDER = ("N", "E", "W", "S")  # RTL bridge indices 0..3
# All angles here are CLOCKWISE. DEF N/E/S/W mean R0/R270/R180/R90.
DEF_ORIENT = ("N", "E", "S", "W")
BRIDGE_TURNS = {"W": 0, "N": 1, "E": 2, "S": 3}
# Columns: outward, inward, client 1, client 2.
BRIDGE_TABLE = {
    "W": ("W", "E", "N", "S"),
    "N": ("N", "S", "E", "W"),
    "E": ("E", "W", "S", "N"),
    "S": ("S", "N", "W", "E"),
}
# RTL eTPU index order: corner, CW quarter-turns, a bridge, b bridge.
CORNER_TABLE = (
    ("NE", 0, "N", "E"),
    ("NW", 3, "W", "N"),
    ("SE", 1, "E", "S"),
    ("SW", 2, "S", "W"),
)
# Per bridge: ((client 1 eTPU, port), (client 2 eTPU, port)).
ROTATABLE_CLIENTS = {
    "N": ((0, "a"), (1, "b")),
    "E": ((2, "a"), (0, "b")),
    "W": ((1, "a"), (3, "b")),
    "S": ((3, "a"), (2, "b")),
}


def bus(name: str, width: int, offset: int = 0) -> set[str]:
    """Return synthesized bit names for a contiguous bus slice."""
    return {f"{name}[{bit}]" for bit in range(offset, offset + width)}


def rtl_signal_pins(text: str) -> list[str]:
    """Read ANSI logic ports and flatten packed dimensions like Yosys.

    Support only integer/default-parameter bounds, not general Verilog.
    Reject unsupported declarations rather than silently dropping bits.
    """
    text = re.sub(r"//[^\n]*|/\*.*?\*/", "", text, flags=re.S)
    header = text.split(");", 1)[0]
    params: dict[str, str] = dict(
        re.findall(r"parameter\s+int\s+(\w+)\s*=\s*(\d+)", header)
    )

    def bound(expr: str) -> int:
        match = re.fullmatch(r"\s*(\w+)(?:\s*-\s*(\d+))?\s*", expr)
        if not match:
            message = f"unsupported RTL bound: {expr}"
            raise ValueError(message)
        value, subtract = match.groups()
        if value is None:
            raise ValueError
        parameter_value = params.get(value, value)
        return int(parameter_value) - int(subtract or 0)

    pins: list[str] = []
    for line in header.splitlines():
        if not re.match(r"\s*(input|output|inout)\b", line):
            continue
        match = re.fullmatch(
            r"\s*(?:input|output|inout)\s+logic\s*"
            r"((?:\[[^\]]+\]\s*)*)(\w+)\s*,?\s*",
            line,
        )
        if not match:
            message = f"unsupported RTL port: {line.strip()}"
            raise ValueError(message)
        dimensions, name = match.groups()
        width = 1
        ranges = re.findall(r"\[([^:\[\]]+):([^:\[\]]+)\]", dimensions)
        if len(ranges) != dimensions.count("["):
            message = f"unsupported RTL dimensions: {dimensions}"
            raise ValueError(message)
        for hi, lo in ranges:
            if bound(lo) != 0 or bound(hi) < 0:
                message = f"expected descending zero-based RTL range: {line}"
                raise ValueError(message)
            width *= bound(hi) + 1
        pins.extend(sorted(bus(name, width)) if dimensions else [name])
    if not pins or len(pins) != len(set(pins)):
        message = "empty or duplicate RTL port inventory"
        raise ValueError(message)
    return pins


def lef_signal_pins(text: str, macro: str) -> list[str]:
    """Read LEF pins and exclude supplies by USE, not name."""
    body = re.search(
        rf"^\s*MACRO\s+{re.escape(macro)}\s*$"
        rf"(.*?)^\s*END\s+{re.escape(macro)}\s*$",
        text,
        re.M | re.S,
    )
    if not body:
        message = f"LEF macro {macro} not found"
        raise ValueError(message)
    pins = []
    for pin in re.finditer(r"^\s*PIN\s+(\S+)\s*$", body[1], re.M):
        name = pin[1]
        end = re.search(
            rf"^\s*END\s+{re.escape(name)}\s*$", body[1][pin.end() :], re.M
        )
        if not end:
            message = f"unterminated LEF pin {name}"
            raise ValueError(message)
        block = body[1][pin.end() : pin.end() + end.start()]
        if not re.search(r"\bUSE\s+(POWER|GROUND)\s*;", block):
            pins.append(name)
    if not pins or len(pins) != len(set(pins)):
        message = "empty or duplicate non-power LEF pin inventory"
        raise ValueError(message)
    return pins


@dataclass(frozen=True)
class PinClass:
    """Describe a disjoint group of pins on one unrotated macro face."""

    name: str
    side: str
    pins: frozenset[str]


@dataclass(frozen=True)
class PinConfig:
    """Store side, anchored regex, and source line for each pin rule."""

    rules: tuple[PinRule, ...]

    @classmethod
    def parse(cls, text: str) -> PinConfig:
        """Parse the supported LibreLane subset without directives."""
        rules: list[PinRule] = []
        sides: set[str] = set()
        side = None
        for number, raw_line in enumerate(text.splitlines(), 1):
            line = raw_line.strip()
            if not line:
                continue
            if line in {"#N", "#E", "#S", "#W"}:
                side = line[1]
                if side in sides:
                    message = f"repeated side at line {number}: {line}"
                    raise ValueError(message)
                sides.add(side)
                continue
            if (
                side is None
                or line.startswith(("#", "@", "$"))
                or re.search(r"\s", line)
            ):
                message = (
                    f"unsupported pin config syntax at line {number}: {line}"
                )
                raise ValueError(message)
            try:
                # Match the anchoring in LibreLane's io_place.py.
                regex = re.compile(f"^{line}$")
            except re.error as exc:
                message = f"invalid pin regex at line {number}: {exc}"
                raise ValueError(message) from exc
            rules.append((side, regex, number))
        return cls(tuple(rules))

    def assign(self, pins: Iterable[str]) -> dict[str, str]:
        """Assign each bit once; reject stale or overlapping rules."""
        pins = list(pins)
        if not pins or len(pins) != len(set(pins)):
            message = "empty or duplicate port inventory"
            raise ValueError(message)
        assignments: dict[str, str] = {}
        errors: list[str] = []
        for side, regex, line in self.rules:
            matches = [pin for pin in pins if regex.match(pin)]
            if not matches:
                errors.append(
                    f"unmatched rule at line {line}: {regex.pattern}"
                )
            for pin in matches:
                if pin in assignments:
                    errors.append(f"duplicate pin {pin} at line {line}")
                assignments[pin] = side
        missing = set(pins) - assignments.keys()
        if missing:
            errors.append("missing pins: " + ", ".join(sorted(missing)))
        if errors:
            raise ValueError("; ".join(errors))
        return assignments


def bridge_classes() -> tuple[PinClass, ...]:
    """Return outward, shared, and end-local W-base bridge classes."""

    def client(index: int) -> set[str]:
        return (
            bus("req_valid", 1, index)
            | bus("req_write", 1, index)
            | bus("req_ready", 1, index)
            | bus("req_addr", 6, 6 * index)
            | bus("req_wdata", 16, 16 * index)
            | bus("rsp_valid", 1, index)
        )

    return (
        PinClass(
            "outward",
            "W",
            frozenset(
                {"clk", "rst_n", "cfg_shift", "cfg_in", "cfg_update"}
                | bus("ext_in", 8)
                | bus("ext_out", 8)
            ),
        ),
        PinClass(
            "inward/shared",
            "E",
            frozenset(
                client(0)
                | bus("rsp_valid", 1, 3)
                | bus("rsp_data", 16)
                | {"snoop_valid"}
                | bus("snoop_addr", 6)
                | bus("snoop_client", 2)
            ),
        ),
        PinClass("client 1", "N", frozenset(client(1))),
        PinClass("client 2", "S", frozenset(client(2))),
    )


def etpu_classes() -> tuple[PinClass, ...]:
    """Return adjacent operand and exterior NE-base eTPU classes."""

    def port(prefix: str) -> set[str]:
        return (
            {
                f"{prefix}_{name}"
                for name in (
                    "req_valid",
                    "req_write",
                    "req_ready",
                    "rsp_valid",
                )
            }
            | bus(f"{prefix}_req_addr", 6)
            | bus(f"{prefix}_req_wdata", 16)
            | bus(f"{prefix}_rsp_data", 16)
        )

    controls = {"clk", "rst_n", "start", "sel"}
    for name in ("base_addr", "stream_addr", "stream_count", "result_addr"):
        controls |= bus(name, 6)
    return (
        PinClass("port a", "W", frozenset(port("a"))),
        PinClass("port b", "S", frozenset(port("b"))),
        PinClass("control", "N", frozenset(controls)),
        PinClass("status", "E", frozenset({"busy", "done"})),
    )


def validate_classes(
    assignments: Mapping[str, str], classes: Iterable[PinClass]
) -> None:
    """Check class disjointness, pin coverage, and assigned sides."""
    expected: dict[str, str] = {}
    for group in classes:
        if group.side not in VECTORS:
            message = f"invalid side for class {group.name}"
            raise ValueError(message)
        for pin in group.pins:
            if pin in expected:
                message = f"duplicate class membership: {pin}"
                raise ValueError(message)
            expected[pin] = group.side
    if assignments != expected:
        wrong = sorted(
            pin
            for pin in assignments.keys() | expected.keys()
            if assignments.get(pin) != expected.get(pin)
        )
        raise ValueError("pin class/side mismatch: " + ", ".join(wrong))


def rotate(side: str, turns: int) -> str:
    """Rotate a face normal by clockwise quarter-turns."""
    x, y = VECTORS[side]
    for _ in range(turns % len(DEF_ORIENT)):
        x, y = y, -x
    return next(side for side, vector in VECTORS.items() if vector == (x, y))


def corner_faces(corner: str) -> dict[str, str]:
    """Return corner faces towards the two edge-centred bridges."""
    if len(corner) != CORNER_WIDTH:
        raise ValueError
    ns, ew = corner[0], corner[1]
    return {ns: "W" if ew == "E" else "E", ew: "S" if ns == "N" else "N"}


def validate_rotations(
    bridges: BridgeTable = BRIDGE_TABLE,
    corners: Sequence[CornerRow] = CORNER_TABLE,
    clients: ClientTable = ROTATABLE_CLIENTS,
) -> dict[str, tuple[Endpoint, ...]]:
    """Check rotated faces, port chirality, and client connectivity."""
    if set(bridges) != set(BRIDGE_TURNS):
        message = "missing/extra bridge rotation rows"
        raise ValueError(message)
    for bridge, turns in BRIDGE_TURNS.items():
        if bridges[bridge] != tuple(
            rotate(side, turns) for side in ("W", "E", "N", "S")
        ):
            message = f"bridge {bridge} rotation mismatch"
            raise ValueError(message)
    if len(corners) != len(BRIDGE_ORDER) or {row[0] for row in corners} != {
        "NE",
        "NW",
        "SE",
        "SW",
    }:
        message = "missing/duplicate corner rows"
        raise ValueError(message)
    for corner, turns, a, b in corners:
        faces = corner_faces(corner)
        if (
            turns not in range(len(DEF_ORIENT))
            or {a, b} != set(faces)
            or rotate("W", turns) != faces[a]
            or rotate("S", turns) != faces[b]
        ):
            message = f"eTPU {corner} port/rotation mismatch"
            raise ValueError(message)
    expected: dict[str, tuple[Endpoint, ...]] = {}
    for bridge in BRIDGE_ORDER:
        endpoints = []
        for face in bridges[bridge][2:]:
            # Outward and end normals identify the physical corner.
            corner = next(s for s in (bridge, face) if s in "NS")
            corner += next(s for s in (bridge, face) if s in "EW")
            index = next(
                i for i, row in enumerate(corners) if row[0] == corner
            )
            endpoints.append(
                (index, "a" if corners[index][2] == bridge else "b")
            )
        expected[bridge] = tuple(endpoints)
    if clients != expected:
        message = (
            f"client/corner mapping mismatch: expected {expected}, "
            f"got {clients}"
        )
        raise ValueError(message)
    return expected


def production_clients(text: str) -> dict[str, tuple[Endpoint, ...]]:
    """Decode RTL concatenations with bridge 0 at the right."""
    text = re.sub(r"//[^\n]*|/\*.*?\*/", "", text, flags=re.S)
    tables: dict[str, list[int]] = {}
    for name, width, radix in (
        ("C1_ETPU", 2, "d"),
        ("C2_ETPU", 2, "d"),
        ("C1_PORT", 1, "b"),
        ("C2_PORT", 1, "b"),
    ):
        match = re.search(rf"\b{name}\s*=\s*\{{([^}}]+)\}}\s*;", text)
        if not match:
            message = f"unsupported/missing production table {name}"
            raise ValueError(message)
        fields = match[1].split(",")
        if len(fields) != len(BRIDGE_ORDER) or any(
            not re.fullmatch(rf"\s*{width}'{radix}[0-9]+\s*", field)
            for field in fields
        ):
            message = f"unsupported production table literals in {name}"
            raise ValueError(message)
        values = [
            int(field.split(radix)[1], 10 if radix == "d" else 2)
            for field in reversed(fields)
        ]
        if any(value >= 2**width for value in values):
            message = f"out-of-range production table value in {name}"
            raise ValueError(message)
        tables[name] = values
    return {
        bridge: tuple(
            (tables[f"C{c}_ETPU"][i], "ab"[tables[f"C{c}_PORT"][i]])
            for c in CLIENT_IDS
        )
        for i, bridge in enumerate(BRIDGE_ORDER)
    }


def mapping_mismatches(actual: ClientTable) -> list[str]:
    """Describe endpoint differences from the rotation model."""
    if set(actual) != set(BRIDGE_ORDER) or any(
        len(row) != len(CLIENT_IDS) for row in actual.values()
    ):
        message = "missing/extra production client endpoints"
        raise ValueError(message)
    return [
        f"{bridge} client {client}: production eTPU{got[0]}.{got[1]}, "
        f"rotation requires eTPU{want[0]}.{want[1]}"
        for bridge in BRIDGE_ORDER
        for client, (got, want) in enumerate(
            zip(actual[bridge], ROTATABLE_CLIENTS[bridge], strict=True), 1
        )
        if got != want
    ]


def _emit(line: str) -> None:
    """Write one CLI report line to stdout."""
    sys.stdout.write(f"{line}\n")


def _validate_macro(
    macro: str,
    cfg: str,
    classes: tuple[PinClass, ...],
    lef: Path | None,
) -> str:
    """Check one macro's inventories/classes and return its summary."""
    pins = rtl_signal_pins(
        (RTL_DIR / f"{macro}.sv").read_text(encoding="utf-8")
    )
    config = PinConfig.parse((HERE / cfg).read_text())
    validate_classes(config.assign(pins), classes)
    if lef is not None:
        physical_pins = lef_signal_pins(lef.read_text(), macro)
        if set(physical_pins) != set(pins):
            missing = sorted(set(pins) - set(physical_pins))
            extra = sorted(set(physical_pins) - set(pins))
            message = (
                f"{macro} LEF/RTL inventory mismatch: "
                f"missing={missing}, extra={extra}"
            )
            raise ValueError(message)
        validate_classes(config.assign(physical_pins), classes)
    counts = ", ".join(f"{c.name}={len(c.pins)}@{c.side}" for c in classes)
    source = "; LEF agrees" if lef else "; RTL inventory only"
    return f"{macro}: {len(pins)} signal bits exactly once; {counts}{source}"


def _run_checks(
    bridge_lef: Path | None,
    etpu_lef: Path | None,
    *,
    check_production: bool,
) -> int:
    """Report validation and apply the optional production gate."""
    for macro, cfg, classes, lef in (
        ("br_bridge", "bridge_pins.cfg", bridge_classes(), bridge_lef),
        ("etpu_dual", "etpu_pins.cfg", etpu_classes(), etpu_lef),
    ):
        _emit(_validate_macro(macro, cfg, classes, lef))
    validate_rotations()
    _emit("Rotations: 4 bridge rows, 4 eTPU corners, 8 client endpoints PASS")
    production_source = RTL_DIR / "br_etpu_grid.sv"
    production = production_clients(
        production_source.read_text(encoding="utf-8")
    )
    mismatches = mapping_mismatches(production)
    _emit(
        f"Production mapping: {len(mismatches)}/8 endpoints differ; "
        "no production files changed"
    )
    for mismatch in mismatches:
        _emit("  " + mismatch)
    if check_production and mismatches:
        _emit(
            "FAIL: production mapping does not implement this "
            "rotation convention"
        )
        return 1
    return 0


def main(argv: Sequence[str] | None = None) -> int:
    """Report CLI validation/file errors and return an exit code."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--bridge-lef", type=Path, help="also compare br_bridge LEF to RTL"
    )
    parser.add_argument(
        "--etpu-lef", type=Path, help="also compare etpu_dual LEF to RTL"
    )
    parser.add_argument(
        "--check-production",
        action="store_true",
        help="fail if existing grid mapping differs from the rotation model",
    )
    args = parser.parse_args(argv)
    try:
        status = _run_checks(
            args.bridge_lef,
            args.etpu_lef,
            check_production=args.check_production,
        )
    except (OSError, ValueError) as exc:
        _emit(f"FAIL: {exc}")
        return 1
    else:
        return status


if __name__ == "__main__":
    raise SystemExit(main())

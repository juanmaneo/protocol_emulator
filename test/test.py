# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

# Classifies every examples/*.hex and test/programs/*.hex.
# Self-contained programs run on the wrapper with four input patterns.
# The Rust CLI is the reference. The wrapper is one 32-bit brick, so
# the CLI runs with `--brick`.
#
# A program without LD or ST is checked cycle by cycle. The CLI prints
# `cycle pc pins_out` per cycle and stops at a trap with exit status 1.
#
# A program with LD or ST is checked by events, not cycles, because
# memory latency is not specified (docs/isa.md section 8). The wrapper
# shows only pins_out and the trap. So the check compares the pin
# changes that OUT makes, in order, and the trap. MEMORY_PROGRAMS
# lists the full events derived from each program and the brick's
# shared-SRAM map. The test fails if any Rust load, store, output or
# trap differs, or if a memory program is added or dropped without an
# entry or an explicit prerequisite category. scripts/sv_check.sh checks
# load/store events on the bare CPU.
#
# QDF_PROGRAMS need initialized SRAM or a live feeder, neither supplied
# by this wrapper loader. Their dedicated Rust suites verify the actual
# packets, including the preloaded real-Brick RTL test (iverilog/vvp).
# USB_CAPTURE_PROGRAMS need timed input plus serial-host SRAM readback;
# their dedicated suite runs the production TT top and PDK SRAM.
# USB_STREAM_TX_PROGRAMS require the uncached Rust Brick and live SRAM
# refills at fixed memory timing; their suite claims no RTL coverage.
# USB_CPU_TX_PROGRAMS need an external serializer and SRAM producer;
# their dedicated suite includes the production TT/PDK pin-only test.
# The CLI and dedicated tests build with locked Cargo dependencies.
# The dedicated suites simulate the RTL, not the DUT, so a gate-level
# run (GATES=yes) skips them; the RTL job runs them.

import os
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- argv only
from dataclasses import dataclass
from enum import Enum
from pathlib import Path
from typing import cast

import cocotb
from cocotb.clock import Clock
from cocotb.handle import HierarchyObject, LogicArrayObject, LogicObject
from cocotb.triggers import ClockCycles, FallingEdge, ReadOnly, RisingEdge

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "examples"
PROGRAMS = Path(__file__).resolve().parent / "programs"
RUST_CLI = Path(
    os.environ.get(
        "PROTOCOL_EMULATOR",
        ROOT / "target/x86_64-unknown-linux-musl/debug/protocol_emulator",
    )
)
CYCLES = 200
PINS = ["00", "02", "A5", "FF"]
IMEM_WORDS = 64
NOP_WORD = 0xE000
# Rust event window for a memory program. It must cover the whole run.
EVENT_CYCLES = 2000
# Wrapper cycles allowed for the pin changes of a memory program. The
# brick serializes two SRAM halfwords per mapped access and may stall
# for arbitration. This is a timeout, not a latency assumption.
EVENT_BUDGET = 20000
# Cycles to watch after the expected pin changes, for extra output.
QUIET_CYCLES = 300
GATE_LEVEL = os.environ.get("GATES") == "yes"

# CPU words 0..31 map to pairs of SRAM halfwords; 32..127 read zero
# and ignore writes (br_cpu_sram_client.sv). These events follow from
# the instructions and that map, independently of the Rust trace.
MEMORY_PROGRAMS: dict[str, tuple[str, ...]] = {
    "mem_rw.hex": (
        "st 03 0000005A",
        "st 45 000000C3",
        "ld 03 0000005A",
        "out 5A",
        "ld 45 00000000",
        "out 00",
    ),
    "mem_bridges.hex": (
        "st 00 00014A5A",
        "st 1F 0000003C",
        "st 20 000000EE",
        "st 40 000000EE",
        "st 7F 000000EE",
        "ld 00 00014A5A",
        "out 5A",
        "ld 1F 0000003C",
        "out 3C",
        "ld 20 00000000",
        "out 00",
        "out 5A",
        "ld 40 00000000",
        "out 00",
        "out 3C",
        "ld 7F 00000000",
        "out 05",
        "out 01",
    ),
    "mem_repeat.hex": (
        "st 05 00000001",
        "ld 05 00000001",
        "out 01",
        "st 05 00000002",
        "ld 05 00000002",
        "out 02",
        "st 05 00000003",
        "ld 05 00000003",
        "out 03",
        "trap 0C 8E00",
    ),
}


class Prerequisite(Enum):
    SRAM_PRELOAD = "SRAM preload prepared from the .mem sidecar"
    LIVE_FEEDER = "live SRAM mailbox refills and request handshake"
    USB_CAPTURE = "timed USB input and serial-host capture readback"
    USB_STREAM_TX = "uncached Rust Brick, live refill and fixed memory timing"
    USB_CPU_TX = "external serializer and live SRAM producer"


QDF_PROGRAMS = {
    "qdf_1001.hex": Prerequisite.SRAM_PRELOAD,
    "qdf_1002.hex": Prerequisite.SRAM_PRELOAD,
    "qdf_1003.hex": Prerequisite.SRAM_PRELOAD,
    "qdf_stream.hex": Prerequisite.LIVE_FEEDER,
}
USB_CAPTURE_PROGRAMS = {
    "usb_fs_capture.hex": Prerequisite.USB_CAPTURE,
}
USB_STREAM_TX_PROGRAMS = {
    "usb_fs_stream_tx.hex": Prerequisite.USB_STREAM_TX,
}
USB_CPU_TX_PROGRAMS = {
    "usb_cpu_tx.hex": Prerequisite.USB_CPU_TX,
}


@dataclass(frozen=True)
class Ports:
    # cocotb types every child of a HierarchyObject as a generic
    # handle, so the ports are cast once here.
    clk: LogicObject
    rst_n: LogicObject
    ena: LogicObject
    ui_in: LogicArrayObject
    uo_out: LogicArrayObject
    uio_in: LogicArrayObject
    uio_out: LogicArrayObject

    @classmethod
    def of(cls, dut: HierarchyObject) -> "Ports":
        return cls(
            clk=cast(LogicObject, dut.clk),
            rst_n=cast(LogicObject, dut.rst_n),
            ena=cast(LogicObject, dut.ena),
            ui_in=cast(LogicArrayObject, dut.ui_in),
            uo_out=cast(LogicArrayObject, dut.uo_out),
            uio_in=cast(LogicArrayObject, dut.uio_in),
            uio_out=cast(LogicArrayObject, dut.uio_out),
        )


def build_rust_cli() -> None:
    cargo = shutil.which("cargo")
    if cargo is None:
        raise FileNotFoundError("cargo")
    # The fixed argument list runs Cargo without a shell.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [cargo, "build", "--locked", "--quiet"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode == 0, f"cargo build failed: {run.stderr}"


def load_listing(path: Path) -> list[int]:
    words = []
    for line in path.read_text(encoding="utf-8").splitlines():
        code = line.split("#", 1)[0].strip()
        if code:
            words.append(int(code.removeprefix("0x"), 16))
    assert len(words) <= IMEM_WORDS, f"{path.name}: {len(words)} words"
    return words + [NOP_WORD] * (IMEM_WORDS - len(words))


def has_memory_op(words: list[int]) -> bool:
    # CTL_MEM in pe_pkg: LD and ST have bit 15 set and bits 14:12 = 111.
    return any(((w >> 15) & 1) and ((w >> 12) & 7) == 7 for w in words)


def program_files() -> list[Path]:
    return sorted([*EXAMPLES.glob("*.hex"), *PROGRAMS.glob("*.hex")])


def memory_programs() -> dict[str, Path]:
    """Require exactly one verified category per memory program."""
    memory: dict[str, Path] = {}
    for hex_path in program_files():
        if has_memory_op(load_listing(hex_path)):
            assert hex_path.name not in memory, (
                f"duplicate memory program {hex_path.name}: "
                f"{memory[hex_path.name]} and {hex_path}"
            )
            memory[hex_path.name] = hex_path
    categories = [
        set(MEMORY_PROGRAMS),
        set(QDF_PROGRAMS),
        set(USB_CAPTURE_PROGRAMS),
        set(USB_STREAM_TX_PROGRAMS),
        set(USB_CPU_TX_PROGRAMS),
    ]
    for index, category in enumerate(categories):
        for other in categories[index + 1 :]:
            assert category.isdisjoint(other), (
                "memory event fixtures and prerequisite categories "
                "must be disjoint"
            )
    prerequisites = (
        QDF_PROGRAMS
        | USB_CAPTURE_PROGRAMS
        | USB_STREAM_TX_PROGRAMS
        | USB_CPU_TX_PROGRAMS
    )
    expected = MEMORY_PROGRAMS.keys() | prerequisites.keys()
    assert memory.keys() == expected, (
        "memory fixture inventory differs: "
        f"unclassified {sorted(memory.keys() - expected)}; "
        f"missing {sorted(expected - memory.keys())}"
    )
    for name, prerequisite in prerequisites.items():
        example_path = memory[name]
        assert example_path == EXAMPLES / name, (
            f"{name}: prerequisite coverage requires the canonical example"
        )
        if prerequisite is Prerequisite.SRAM_PRELOAD:
            assert example_path.with_suffix(".mem").is_file(), (
                f"{name}: missing SRAM preload sidecar"
            )
    return memory


def check_qdf_programs() -> str:
    """Test packets and timing with real preloads and a live feeder."""
    cargo = shutil.which("cargo")
    if cargo is None:
        raise FileNotFoundError("cargo")
    # The ignored test is the real-Brick RTL run, not optional here.
    # The fixed argument list runs Cargo without a shell.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [
            cargo,
            "test",
            "--locked",
            "--quiet",
            "-p",
            "protocol_emulator",
            "--test",
            "qdf_preloaded",
            "--test",
            "qdf_firmware",
            "--",
            "--include-ignored",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode == 0, (
        f"QDF prerequisite tests failed:\n{run.stdout}\n{run.stderr}"
    )
    return run.stdout


def check_usb_capture_programs() -> str:
    """Require pin-only TT capture and host packet validation."""
    cargo = shutil.which("cargo")
    if cargo is None:
        raise FileNotFoundError("cargo")
    # The ignored RTL test is mandatory here, not just the model tests.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [
            cargo,
            "test",
            "--locked",
            "--quiet",
            "-p",
            "protocol_emulator",
            "--test",
            "usb_firmware_capture",
            "--test",
            "usb_firmware_tt_capture",
            "--",
            "--include-ignored",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode == 0, (
        f"USB capture prerequisite tests failed:\n{run.stdout}\n{run.stderr}"
    )
    return run.stdout


def check_usb_stream_tx_programs() -> str:
    """Check live-refill wire behavior on the uncached Rust Brick."""
    cargo = shutil.which("cargo")
    if cargo is None:
        raise FileNotFoundError("cargo")
    # The fixed argument list runs Cargo without a shell.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [
            cargo,
            "test",
            "--locked",
            "--quiet",
            "-p",
            "protocol_emulator",
            "--test",
            "usb_firmware_stream_tx",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode == 0, (
        f"USB stream TX prerequisite tests failed:\n{run.stdout}\n{run.stderr}"
    )
    return run.stdout


def check_usb_cpu_tx_programs() -> str:
    """Require the serializer and production TT/PDK pin test."""
    cargo = shutil.which("cargo")
    if cargo is None:
        raise FileNotFoundError("cargo")
    # The ignored test runs check_usb_cpu_tx.sh with real vectors.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [
            cargo,
            "test",
            "--locked",
            "--quiet",
            "-p",
            "protocol_emulator",
            "--test",
            "usb_firmware_peripheral_tx",
            "--",
            "--include-ignored",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode == 0, (
        f"USB CPU TX prerequisite tests failed:\n{run.stdout}\n{run.stderr}"
    )
    return run.stdout


def rust_trace(hex_path: Path, pins: str) -> tuple[list[str], bool]:
    # The fixed argument list runs the CLI without a shell.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [RUST_CLI, "--brick", hex_path, str(CYCLES), pins],
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode in {0, 1}, f"Rust CLI failed: {run.stderr}"
    return run.stdout.splitlines(), run.returncode == 1


def rust_events(hex_path: Path, pins: str, cycles: int) -> tuple[str, ...]:
    # The fixed argument list runs the CLI without a shell.
    run = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [RUST_CLI, "--brick", "--events", hex_path, str(cycles), pins],
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode in {0, 1}, f"Rust CLI failed: {run.stderr}"
    lines = tuple(run.stdout.splitlines())
    trapped = any(line.startswith("trap ") for line in lines)
    assert (run.returncode == 1) == trapped, (
        f"{hex_path.name}: exit status {run.returncode} disagrees with the "
        "trap event"
    )
    return lines


def pin_changes(outs: list[int]) -> list[int]:
    # pins_out is 0 after reset, and an OUT of the value already driven
    # changes nothing, so the wrapper can show only the changes of this
    # sequence.
    changes: list[int] = []
    current = 0
    for value in outs:
        if value != current:
            changes.append(value)
            current = value
    return changes


def hex_bytes(values: list[int]) -> str:
    return " ".join(f"{value:02X}" for value in values)


def resolved(handle: LogicArrayObject) -> int:
    value = handle.value
    assert value.is_resolvable, f"output is {value}, not a resolved value"
    return int(value)


def observe(ports: Ports) -> tuple[int, int, int]:
    uio = resolved(ports.uio_out)
    return (uio >> 1) & 1, uio >> 2, resolved(ports.uo_out)


async def reset_and_load(ports: Ports, words: list[int], pins: str) -> None:
    # Leave the ReadOnly phase of the previous check before driving.
    await FallingEdge(ports.clk)
    ports.ena.value = 1
    ports.rst_n.value = 0
    ports.uio_in.value = 0
    ports.ui_in.value = 0
    await ClockCycles(ports.clk, 2)

    # Header 00 starts an instruction-memory command, then the high byte
    # and low byte of each word. Inputs change on the falling edge, so
    # each rising edge samples a stable value.
    await FallingEdge(ports.clk)
    ports.rst_n.value = 1
    ports.uio_in.value = 1
    ports.ui_in.value = 0x00
    await FallingEdge(ports.clk)
    for word in words:
        ports.ui_in.value = word >> 8
        await FallingEdge(ports.clk)
        ports.ui_in.value = word & 0xFF
        await FallingEdge(ports.clk)

    # The core starts at the next rising edge, which is cycle 1.
    ports.uio_in.value = 0
    ports.ui_in.value = int(pins, 16)


async def check_run(
    ports: Ports, hex_path: Path, words: list[int], pins: str
) -> None:
    expected, rust_trapped = rust_trace(hex_path, pins)
    assert rust_trapped or len(expected) == CYCLES, (
        f"{hex_path.name} pins={pins}: short Rust trace"
    )
    await reset_and_load(ports, words, pins)

    matched = 0
    for cycle, line in enumerate(expected, start=1):
        await RisingEdge(ports.clk)
        await ReadOnly()
        trap, pc, pins_out = observe(ports)
        assert not trap, (
            f"{hex_path.name} pins={pins}: DUT trapped at cycle {cycle}, "
            "Rust did not"
        )
        got = f"{cycle} {pc:02X} {pins_out:02X}"
        assert got == line, (
            f"{hex_path.name} pins={pins}: cycle {cycle} DUT {got!r}, "
            f"Rust {line!r}"
        )
        matched += 1

    if rust_trapped:
        await RisingEdge(ports.clk)
        await ReadOnly()
        trap, _, _ = observe(ports)
        assert trap, (
            f"{hex_path.name} pins={pins}: Rust trapped after cycle "
            f"{len(expected)}, DUT did not"
        )
    cocotb.log.info(
        f"{hex_path.name} pins={pins}: {matched} cycles match, "
        f"trap={rust_trapped}"
    )


async def watch_pins(
    ports: Ports,
    hex_path: Path,
    pins: str,
    expected: list[int],
    *,
    expect_trap: bool,
) -> tuple[list[int], bool]:
    # Returns the DUT's pin changes and whether it trapped. It stops at
    # the trap, or QUIET_CYCLES after the expected changes.
    await reset_and_load(ports, load_listing(hex_path), pins)
    seen: list[int] = []
    previous = 0
    quiet = 0
    for cycle in range(1, EVENT_BUDGET + 1):
        await RisingEdge(ports.clk)
        await ReadOnly()
        trap, pc, pins_out = observe(ports)
        if pins_out != previous:
            previous = pins_out
            seen.append(pins_out)
            cocotb.log.info(
                f"{hex_path.name} pins={pins}: DUT cycle={cycle} "
                f"pc={pc:02X} pins_out={pins_out:02X}"
            )
            assert seen == expected[: len(seen)], (
                f"{hex_path.name} pins={pins}: pin change {len(seen)} is "
                f"{pins_out:02X}, Rust expects {hex_bytes(expected)}"
            )
        if trap:
            cocotb.log.info(
                f"{hex_path.name} pins={pins}: DUT cycle={cycle} "
                f"pc={pc:02X} trap=1"
            )
            return seen, True
        if not expect_trap and seen == expected:
            quiet += 1
            if quiet == QUIET_CYCLES:
                break
    return seen, False


async def check_events(ports: Ports, hex_path: Path, pins: str) -> None:
    name = hex_path.name
    events = rust_events(hex_path, pins, EVENT_CYCLES)
    want = MEMORY_PROGRAMS[name]
    assert events == want, (
        f"{name} pins={pins}: Rust events {events!r} differ from the "
        f"instruction-derived shared-SRAM events {want!r}"
    )
    later = rust_events(hex_path, pins, 2 * EVENT_CYCLES)
    assert later == events, (
        f"{name} pins={pins}: Rust events change after {EVENT_CYCLES} "
        "cycles, so the event window is too short"
    )
    cocotb.log.info(
        f"{name} pins={pins}: Rust event trace:\n" + "\n".join(events)
    )
    outs = [
        int(line.split()[1], 16) for line in events if line.startswith("out ")
    ]
    rust_trapped = any(line.startswith("trap ") for line in events)
    memory_events = sum(line.startswith(("ld ", "st ")) for line in events)
    expected = pin_changes(outs)
    seen, trapped = await watch_pins(
        ports, hex_path, pins, expected, expect_trap=rust_trapped
    )
    assert trapped == rust_trapped, (
        f"{name} pins={pins}: DUT trap={trapped}, Rust trap={rust_trapped}"
    )
    assert seen == expected, (
        f"{name} pins={pins}: pin changes {hex_bytes(seen)}, "
        f"Rust expects {hex_bytes(expected)}"
    )
    cocotb.log.info(
        f"{name} pins={pins}: {len(expected)} pin changes match, "
        f"{memory_events} ld/st, trap={rust_trapped}"
    )


@cocotb.test()
async def examples_match_rust_model(dut: HierarchyObject) -> None:
    build_rust_cli()
    assert RUST_CLI.exists(), f"cargo build did not produce {RUST_CLI}"
    ports = Ports.of(dut)
    # Clock.start() runs its own driver task in cocotb 2.x.
    Clock(ports.clk, 10, unit="ns").start()

    for hex_path in program_files():
        words = load_listing(hex_path)
        if has_memory_op(words):
            continue
        for pins in PINS:
            await check_run(ports, hex_path, words, pins)


@cocotb.test()
async def memory_programs_match_rust_events(dut: HierarchyObject) -> None:
    memory = memory_programs()
    build_rust_cli()
    assert RUST_CLI.exists(), f"cargo build did not produce {RUST_CLI}"
    ports = Ports.of(dut)
    Clock(ports.clk, 10, unit="ns").start()

    for name in sorted(MEMORY_PROGRAMS):
        for pins in PINS:
            await check_events(ports, memory[name], pins)


@cocotb.test(skip=GATE_LEVEL)
# ruff: ignore[unused-async] -- cocotb requires an async test entry point.
async def prerequisite_programs_match_dedicated_tests(
    dut: HierarchyObject,
) -> None:
    memory = memory_programs()
    for name, prerequisite in QDF_PROGRAMS.items():
        cocotb.log.info(
            f"{memory[name]}: dedicated QDF tests ({prerequisite.value})"
        )
    cocotb.log.info(check_qdf_programs())
    for name, prerequisite in USB_CAPTURE_PROGRAMS.items():
        cocotb.log.info(
            f"{memory[name]}: dedicated USB capture tests "
            f"({prerequisite.value})"
        )
    cocotb.log.info(check_usb_capture_programs())
    for name, prerequisite in USB_STREAM_TX_PROGRAMS.items():
        cocotb.log.info(
            f"{memory[name]}: dedicated USB stream TX model tests "
            f"({prerequisite.value}; not cached RTL coverage)"
        )
    cocotb.log.info(check_usb_stream_tx_programs())
    for name, prerequisite in USB_CPU_TX_PROGRAMS.items():
        cocotb.log.info(
            f"{memory[name]}: dedicated USB CPU TX tests "
            f"({prerequisite.value}; production TT/PDK pins)"
        )
    cocotb.log.info(check_usb_cpu_tx_programs())

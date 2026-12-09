# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

# Runs every examples/*.hex on the Tiny Tapeout wrapper and checks each
# cycle against the Rust CLI, the reference model. The CLI prints
# `cycle pc pins_out` per cycle and stops at a trap with exit status 1.
# The wrapper ties memory off, so a program with LD or ST (bit 15 set
# and bits 14:12 = 111) traps at the first one that the Rust CLI
# executes. For those programs the cycles up to that trap are checked,
# and the trap is required if and only if the Rust CLI's events show an
# ld or st line. The events themselves are checked by
# scripts/sv_check.sh.
# The test builds it with `cargo build --locked`, so the CI job needs
# only a Rust toolchain.

import os
import subprocess  # noqa: S404  -- fixed argv lists, never a shell
from dataclasses import dataclass
from pathlib import Path
from typing import cast

import cocotb
from cocotb.clock import Clock
from cocotb.handle import HierarchyObject, LogicArrayObject, LogicObject
from cocotb.triggers import ClockCycles, FallingEdge, ReadOnly, RisingEdge

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "examples"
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
    # cargo comes from PATH, as in every other script in this repo.
    run = subprocess.run(
        ["cargo", "build", "--locked", "--quiet"],  # noqa: S607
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


def executes_memory_op(hex_path: Path, pins: str) -> bool:
    run = subprocess.run(  # noqa: S603  -- argv list, no shell
        [RUST_CLI, "--events", hex_path, str(CYCLES), pins],
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode in {0, 1}, f"Rust CLI failed: {run.stderr}"
    return any(
        line.startswith(("ld ", "st ")) for line in run.stdout.splitlines()
    )


def rust_trace(hex_path: Path, pins: str) -> tuple[list[str], bool]:
    run = subprocess.run(  # noqa: S603  -- argv list, no shell
        [RUST_CLI, hex_path, str(CYCLES), pins],
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode in {0, 1}, f"Rust CLI failed: {run.stderr}"
    return run.stdout.splitlines(), run.returncode == 1


def observe(ports: Ports) -> tuple[int, int, int]:
    uio = int(ports.uio_out.value)
    return (uio >> 1) & 1, uio >> 2, int(ports.uo_out.value)


async def reset_and_load(ports: Ports, words: list[int], pins: str) -> None:
    # Leave the ReadOnly phase of the previous check before driving.
    await FallingEdge(ports.clk)
    ports.ena.value = 1
    ports.rst_n.value = 0
    ports.uio_in.value = 0
    ports.ui_in.value = 0
    await ClockCycles(ports.clk, 2)

    # Load high byte, then low byte, for each word. Inputs change on the
    # falling edge, so each rising edge samples a stable value.
    await FallingEdge(ports.clk)
    ports.rst_n.value = 1
    ports.uio_in.value = 1
    for word in words:
        ports.ui_in.value = word >> 8
        await FallingEdge(ports.clk)
        ports.ui_in.value = word & 0xFF
        await FallingEdge(ports.clk)

    # The core starts at the next rising edge, which is cycle 1.
    ports.uio_in.value = 0
    ports.ui_in.value = int(pins, 16)


async def check_run(
    ports: Ports, name: str, words: list[int], pins: str
) -> None:
    expected, rust_trapped = rust_trace(EXAMPLES / name, pins)
    assert rust_trapped or len(expected) == CYCLES, (
        f"{name} pins={pins}: short Rust trace"
    )
    memory = has_memory_op(words)
    reached = memory and executes_memory_op(EXAMPLES / name, pins)
    await reset_and_load(ports, words, pins)

    matched = 0
    trapped = False
    for cycle, line in enumerate(expected, start=1):
        await RisingEdge(ports.clk)
        await ReadOnly()
        trap, pc, pins_out = observe(ports)
        if trap and memory:
            assert reached, (
                f"{name} pins={pins}: DUT trapped at cycle {cycle}, "
                "Rust executes no LD or ST"
            )
            trapped = True
            break
        assert not trap, (
            f"{name} pins={pins}: DUT trapped at cycle {cycle}, Rust did not"
        )
        got = f"{cycle} {pc:02X} {pins_out:02X}"
        assert got == line, (
            f"{name} pins={pins}: cycle {cycle} DUT {got!r}, Rust {line!r}"
        )
        matched += 1

    if rust_trapped and not trapped:
        await RisingEdge(ports.clk)
        await ReadOnly()
        trap, _, _ = observe(ports)
        assert trap, (
            f"{name} pins={pins}: Rust trapped after cycle {len(expected)}, "
            "DUT did not"
        )
        trapped = True

    assert trapped or not reached, (
        f"{name} pins={pins}: DUT did not trap at the LD or ST Rust executes"
    )
    cocotb.log.info(
        f"{name} pins={pins}: {matched} cycles match, trap={trapped}"
    )


@cocotb.test()
async def examples_match_rust_model(dut: HierarchyObject) -> None:
    build_rust_cli()
    assert RUST_CLI.exists(), f"cargo build did not produce {RUST_CLI}"
    ports = Ports.of(dut)
    # Clock.start() runs its own driver task in cocotb 2.x.
    Clock(ports.clk, 10, unit="ns").start()

    for hex_path in sorted(EXAMPLES.glob("*.hex")):
        words = load_listing(hex_path)
        for pins in PINS:
            await check_run(ports, hex_path.name, words, pins)

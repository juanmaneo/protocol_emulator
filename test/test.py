# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

# Runs every examples/*.hex on the Tiny Tapeout wrapper and checks each cycle against the
# Rust CLI, which is the reference model. The CLI prints `cycle pc pins_out` per cycle and
# stops at a trap with exit status 1. Build it first with `cargo build --locked`.

import os
import subprocess
from pathlib import Path

import cocotb
from cocotb.clock import Clock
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


def load_listing(path):
    words = []
    for line in path.read_text().splitlines():
        code = line.split("#", 1)[0].strip()
        if code:
            words.append(int(code.removeprefix("0x"), 16))
    assert len(words) <= IMEM_WORDS, f"{path.name}: {len(words)} words"
    return words + [NOP_WORD] * (IMEM_WORDS - len(words))


def rust_trace(hex_path, pins):
    run = subprocess.run(
        [RUST_CLI, hex_path, str(CYCLES), pins],
        capture_output=True,
        text=True,
        check=False,
    )
    assert run.returncode in (0, 1), f"Rust CLI failed: {run.stderr}"
    return run.stdout.splitlines(), run.returncode == 1


def observe(dut):
    uio = int(dut.uio_out.value)
    return (uio >> 1) & 1, uio >> 2, int(dut.uo_out.value)


async def reset_and_load(dut, words, pins):
    # Leave the ReadOnly phase of the previous check before driving any input.
    await FallingEdge(dut.clk)
    dut.ena.value = 1
    dut.rst_n.value = 0
    dut.uio_in.value = 0
    dut.ui_in.value = 0
    await ClockCycles(dut.clk, 2)

    # Load high byte, then low byte, for each word. Inputs change on the falling edge, so
    # each rising edge samples a stable value.
    await FallingEdge(dut.clk)
    dut.rst_n.value = 1
    dut.uio_in.value = 1
    for word in words:
        dut.ui_in.value = word >> 8
        await FallingEdge(dut.clk)
        dut.ui_in.value = word & 0xFF
        await FallingEdge(dut.clk)

    # The core starts at the next rising edge, which is cycle 1.
    dut.uio_in.value = 0
    dut.ui_in.value = int(pins, 16)


async def check_run(dut, name, words, pins):
    expected, rust_trapped = rust_trace(EXAMPLES / name, pins)
    assert rust_trapped or len(expected) == CYCLES, f"{name} pins={pins}: short Rust trace"
    await reset_and_load(dut, words, pins)

    for cycle, line in enumerate(expected, start=1):
        await RisingEdge(dut.clk)
        await ReadOnly()
        trap, pc, pins_out = observe(dut)
        assert not trap, f"{name} pins={pins}: DUT trapped at cycle {cycle}, Rust did not"
        got = f"{cycle} {pc:02X} {pins_out:02X}"
        assert got == line, f"{name} pins={pins}: cycle {cycle} DUT {got!r}, Rust {line!r}"

    if rust_trapped:
        await RisingEdge(dut.clk)
        await ReadOnly()
        trap, _, _ = observe(dut)
        assert trap, f"{name} pins={pins}: Rust trapped after cycle {len(expected)}, DUT did not"

    dut._log.info(f"{name} pins={pins}: {len(expected)} cycles match, trap={rust_trapped}")



@cocotb.test()
async def examples_match_rust_model(dut):
    assert RUST_CLI.exists(), f"missing {RUST_CLI}; run `cargo build --locked` first"
    cocotb.start_soon(Clock(dut.clk, 10, unit="ns").start())

    for hex_path in sorted(EXAMPLES.glob("*.hex")):
        words = load_listing(hex_path)
        for pins in PINS:
            await check_run(dut, hex_path.name, words, pins)

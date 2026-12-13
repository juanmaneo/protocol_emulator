# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

# Unit and co-simulation tests for RM_IHPSG13_1P_64x16_c2, the 64 x 16
# IHP SRAM macro that systemverilog/rtl/br_sram_macro.sv wraps. The same tests run on
# the stand-in in RM_IHPSG13_1P_64x16_c2_sim.sv, which CI uses, and on
# the PDK model when the PDK is installed (the sram targets in the
# Makefile). Every output cycle is checked against ReferenceSram, which
# follows the PDK functional model, SRAM_1P_behavioral in
# RM_IHPSG13_1P_core_behavioral.v.

import random
from dataclasses import dataclass
from typing import cast

import cocotb
from cocotb.clock import Clock
from cocotb.handle import HierarchyObject, LogicArrayObject, LogicObject
from cocotb.triggers import FallingEdge, ReadOnly, RisingEdge

WORDS = 64
WIDTH = 16
RANDOM_CYCLES = 2000


@dataclass(frozen=True)
class Op:
    # One clock cycle: the enables, the address and the write data.
    men: bool = False
    wen: bool = False
    ren: bool = False
    addr: int = 0
    din: int = 0


class ReferenceSram:
    # The PDK functional model. A word that was never written is X,
    # which is None here.
    def __init__(self) -> None:
        self.words: dict[int, int] = {}
        self.dout: int | None = None

    def clock(self, op: Op) -> None:
        if op.men and op.wen:
            # Write-through: with REN as well, DOUT takes the word
            # written. Without REN, DOUT holds.
            self.words[op.addr] = op.din
            if op.ren:
                self.dout = op.din
        elif op.men and op.ren:
            self.dout = self.words.get(op.addr)
        # MEN low, or neither WEN nor REN: nothing happens, DOUT holds.


# The macro keeps its contents between tests, so the model does too.
MODEL = ReferenceSram()


@dataclass(frozen=True)
class Ports:
    clk: LogicObject
    men: LogicObject
    wen: LogicObject
    ren: LogicObject
    addr: LogicArrayObject
    din: LogicArrayObject
    dout: LogicArrayObject

    @classmethod
    def of(cls, dut: HierarchyObject) -> "Ports":
        return cls(
            clk=cast(LogicObject, dut.clk),
            men=cast(LogicObject, dut.men),
            wen=cast(LogicObject, dut.wen),
            ren=cast(LogicObject, dut.ren),
            addr=cast(LogicArrayObject, dut.addr),
            din=cast(LogicArrayObject, dut.din),
            dout=cast(LogicArrayObject, dut.dout),
        )


class Bench:
    def __init__(self, dut: HierarchyObject) -> None:
        self.ports = Ports.of(dut)
        self.model = MODEL
        Clock(self.ports.clk, 10, unit="ns").start()

    async def cycle(self, what: str, op: Op) -> None:
        # Inputs change on the falling edge, so the rising edge samples
        # stable values.
        await FallingEdge(self.ports.clk)
        self.ports.men.value = int(op.men)
        self.ports.wen.value = int(op.wen)
        self.ports.ren.value = int(op.ren)
        self.ports.addr.value = op.addr
        self.ports.din.value = op.din
        await RisingEdge(self.ports.clk)
        self.model.clock(op)
        await ReadOnly()
        expected = self.model.dout
        actual = str(self.ports.dout.value).lower()
        want = "x" * WIDTH if expected is None else f"{expected:0{WIDTH}b}"
        assert actual == want, f"{what}: {op}: A_DOUT is {actual}, want {want}"


@cocotb.test()
async def unwritten_word_reads_as_x(dut: HierarchyObject) -> None:
    bench = Bench(dut)
    unwritten = [addr for addr in range(WORDS) if addr not in MODEL.words]
    assert len(unwritten) >= 4, "earlier tests wrote too many words"
    for addr in unwritten[:4]:
        await bench.cycle(
            "read of an unwritten word", Op(men=True, ren=True, addr=addr)
        )


@cocotb.test()
async def write_through_outputs_din_in_the_write_cycle(
    dut: HierarchyObject,
) -> None:
    bench = Bench(dut)
    await bench.cycle(
        "write-through", Op(men=True, wen=True, ren=True, addr=10, din=0xBEEF)
    )
    await bench.cycle(
        "read after write-through", Op(men=True, ren=True, addr=10)
    )


@cocotb.test()
async def write_without_ren_keeps_dout(dut: HierarchyObject) -> None:
    bench = Bench(dut)
    await bench.cycle(
        "write-through", Op(men=True, wen=True, ren=True, addr=11, din=0x1234)
    )
    await bench.cycle(
        "write without REN", Op(men=True, wen=True, addr=12, din=0x5678)
    )
    await bench.cycle(
        "read the word written without REN", Op(men=True, ren=True, addr=12)
    )
    await bench.cycle("read the earlier word", Op(men=True, ren=True, addr=11))


@cocotb.test()
async def read_returns_each_stored_word(dut: HierarchyObject) -> None:
    bench = Bench(dut)
    for addr in range(8):
        await bench.cycle(
            "write", Op(men=True, wen=True, addr=addr, din=0x0100 + addr)
        )
    for addr in reversed(range(8)):
        await bench.cycle("read", Op(men=True, ren=True, addr=addr))


@cocotb.test()
async def disabled_ren_holds_dout(dut: HierarchyObject) -> None:
    bench = Bench(dut)
    await bench.cycle(
        "write-through", Op(men=True, wen=True, ren=True, addr=20, din=0x00FF)
    )
    for addr in (20, 21, 22, 20):
        await bench.cycle("MEN high, WEN and REN low", Op(men=True, addr=addr))


@cocotb.test()
async def men_low_ignores_write_and_read_enables(dut: HierarchyObject) -> None:
    bench = Bench(dut)
    await bench.cycle(
        "write-through", Op(men=True, wen=True, ren=True, addr=30, din=0xAAAA)
    )
    await bench.cycle(
        "MEN low with WEN and REN", Op(wen=True, ren=True, addr=30, din=0x5555)
    )
    await bench.cycle("MEN low with REN", Op(ren=True, addr=30))
    await bench.cycle(
        "read after MEN-low cycles", Op(men=True, ren=True, addr=30)
    )


@cocotb.test()
async def random_cycles_match_reference(dut: HierarchyObject) -> None:
    bench = Bench(dut)
    seed = cocotb.RANDOM_SEED
    cocotb.log.info(f"random stimulus seed {seed}, {RANDOM_CYCLES} cycles")
    # Stimulus only needs a seed that replays, not strong randomness.
    rng = random.Random(seed)  # noqa: S311
    for step in range(RANDOM_CYCLES):
        op = Op(
            men=rng.random() < 0.9,
            wen=rng.random() < 0.5,
            ren=rng.random() < 0.5,
            addr=rng.randrange(WORDS),
            din=rng.randrange(1 << WIDTH),
        )
        await bench.cycle(f"random cycle {step} (seed {seed})", op)

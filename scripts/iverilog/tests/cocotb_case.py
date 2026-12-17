# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Exercise four-state inputs through real cocotb VPI loading."""

from typing import cast

import cocotb
from cocotb.handle import HierarchyObject, LogicArrayObject
from cocotb.triggers import Timer
from cocotb.types import LogicArray


@cocotb.test()
async def input_variable(dut: HierarchyObject) -> None:
    """Require the wrapped variable port to preserve every bit."""
    stimulus = cast(LogicArrayObject, dut.a)
    observed = cast(LogicArrayObject, dut.q)
    for pattern in ("00000000", "11111111", "10XZ01ZX", "XXXXXXXX"):
        stimulus.value = LogicArray(pattern)
        await Timer(1, unit="ns")
        if str(observed.value).upper() != pattern:
            message = f"input variable lost {pattern}: got {observed.value}"
            raise AssertionError(message)

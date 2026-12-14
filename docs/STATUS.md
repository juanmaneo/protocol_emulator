# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; a software model,
component result or legal placement is not full-chip validation.

## Coding rule gaps

- Python source checks and strict mypy are clean, but `ruff check .` still reports four
  `rule-codes-in-selectors` findings in `pyproject.toml`. Replacing the two `S101` and two `PLR2004`
  selectors with their canonical names needs permission under the [Python rules](../coding_rules/python_rules.md);
  it does not require changing lint policy.

## Models and HDL

- Spade still lacks full CPU and brick lowering; only the ALU and two memory leaves are supported.
  See the [transpiler limits](../ocaml/transpiler/VALIDATION.md#spade-completed-leaf-support-not-full-cpu-support).
- Arty A7 still needs Vivado implementation, 100 MHz timing closure, a bitstream and validation
  on an attached board. Simulation and Yosys synthesis are not hardware validation.

## Protocols

- General runtime-variable CPU USB transmission and reception remain open. The bounded Full-Speed
  handshake capture requires single-cycle stores and is not compatible with the target's stalling
  shared SRAM. Clock recovery, SOF/microframe cadence, reset/chirp timing and electrical compliance
  are not established by normalized-sample or packet-level tests.
- USB 3.x still lacks a complete LTSSM, timers, framing/command processing, port-role policy and
  physical link. Gen 1 ordered sets and Configuration/Idle handshake accounting are not a working
  SuperSpeed link.
  Gen 2/USB4 coding primitives still lack complete link operation, USB4 router/path management
  and USB3/PCIe/DisplayPort tunneling. See [implemented behavior](protocols.md).
- ULPI requires hardware and pin-interface changes: the four-LUT fabric has no byte FIFO/controller,
  the serial SRAM path cannot sustain 480 Mbit/s, and the wrapper lacks DIR/NXT/STP, turnaround
  and clock-domain handling. ULPI plus the parallel cascade exceeds the current harness budget.
  A faster CPU clock alone is insufficient; see the [capacity analysis](../scripts/librelane/staged/AREA.md).

## Physical

- Close post-CTS repair capacity without weakening timing or area gates. Connectivity-based helper
  ownership still leaves the retained raw repair output at 94.7990% shared-region occupancy against
  an 85% limit; a fresh repair replay is pending. The fixed die remains 1724.16 × 710.64 µm at a
  10.4 ns clock target.
- Qualify the standalone CPU, SRAM wrapper, eFPGA and single-client eTPU on current constraints.
  The older CPU run missed slow-corner setup by 2.012 ns; it does not qualify the current RTL.
- Finish the harness pin/multiplexing audit and independent perimeter corridor/access validation.
  Resolve remaining PDN warnings and `DRT-0349`; stop on power-grid violations.
- Complete repaired legalization, flat routing, setup/hold closure, antenna, signoff DRC and LVS,
  then Tiny Tapeout precheck on the final streamout. No integrated routed signoff or precheck pass
  exists. Keep source/tool/PDK pins, resolved configuration and reports with every result.
  [Physical evidence](../scripts/librelane/staged/RESULTS.md) distinguishes accepted stages from
  rejected repair attempts; [development](development.md#tiny-tapeout-flow) describes the tooling.

## Multi-brick

- Define the electrical edge interface and harness pin allocation for the existing functional
  CPU cascade. The software partitioner is not an implemented physical interconnect.

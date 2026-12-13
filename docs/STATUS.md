# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target, and a model or
component result is not full-chip validation.

## Physical

- The integrated brick has no fit, routed signoff or Tiny Tapeout precheck result.
- The 32-bit CPU misses slow-corner setup by 2.012 ns at 10.4 ns ([physical progress](physical_progress.md)).
- Still to validate separately: the SRAM wrapper, the eFPGA, the single-client eTPU and the I/O corridor.
- Still to do: the Tiny Tapeout pin audit, the flat floorplan with the SRAM macro, and the PDN,
  placement, CTS, routing, timing, DRC, LVS and antenna checks.

## Models and HDL

- Hardcaml is not validated against the full-brick topology.
- Arty A7: the board demo does not validate the target brick on hardware.
- Spade: full CPU and brick translation are not implemented. Only the ALU and two memory leaves exist.

## Protocols

- USB 2.0 High Speed, USB 3.x and USB4 are not implemented ([protocols](protocols.md)).
- USB full speed lacks DATA0/DATA1 with CRC16, SOF and a receive path.
- Higher-speed scope and line-rate support are not decided.

## Multi-brick

- The edge link (signals and protocol) is not specified.
- The partitioner is a software placement model, not an implemented interconnect.

## Coding rule gaps

Rules are in [coding_rules](../coding_rules/). These do not follow them yet:

- Rust: 38 unit tests in `crates/protocol_emulator/tests/unit/` use `use super::*` and test private items,
  which the rules forbid. They are attached to 19 `src` files with `#[path]`.
- C++: the committed `systemc/include/pe/efpga.h` uses `.at()`, which throws `std::out_of_range`. The
  uncommitted working copy has none. Other headers use `.at()` with indices from constant bounds
  (`brick.h`, `bridge.h`, `datapath.h`, `etpu.h`, `machine.h`); whether any can be out of range is not
  proven.
- SystemVerilog: `systemverilog/testbench/rtl/tb_protocol_emulator.sv` has no `PASS` line and uses `$finish(0)` on error.
- Python: `ruff check` reports findings; `mypy` runs only in the dev image.

# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target, and a model or
component result is not full-chip validation.

## Physical

The [target floorplan](architecture.md#physical-floorplan-requirement) is not signed off. The fixed
die is 1724.16 × 710.64 µm and the clock target is 10.4 ns. Qualify each component first, then
verify the flat composition and the final Tiny Tapeout streamout.

| Part | Evidence | Open gate |
| --- | --- | --- |
| 32-bit CPU | `CPU32_PREFIX_1` completed routing and passed Magic/KLayout DRC and LVS. Slow-corner setup WNS was −2.012 ns, TNS −17.939 ns, with 36 setup violations. The worst path ran from registered `fn[2]` through the ALU zero-detect logic to `zero_hi_out`. The run also had a max-fanout violation and flow warnings. | Close timing and resolve warnings at 10.4 ns; measure the routed footprint and post-CTS growth. |
| Data SRAM | The pinned SRAM LEF defines a 236.8 × 64.36 µm hard macro. The [SRAM verification](verification.md#sram) describes the wrapper test and model. | Qualify the one-macro wrapper with power hookups, GDS/LEF/timing views, halo and signal access. |
| eFPGA | Standalone fabric work exists; no fresh result is claimed on the target constraints. | Qualify `br_efpga` independently and record its outline. |
| eTPU | No standalone physical result is recorded for the single-client target. | Route the single-client block and check timing, power, antenna, DRC and LVS. |
| I/O corridor | No standalone corridor validation is recorded. | Audit the Tiny Tapeout pin map and verify access, routing and PDN clearances along the perimeter. |

`DRT-0349` remains unresolved. It is temporarily accepted for investigation; suppressing the message
is not a fix for the enclosure rule. Stop on power-grid violations.

Full-chip steps still open:

1. Integrate the component interfaces and audit the pin multiplexing. Check the single SRAM macro
   declaration, placement, views and supply pin connections in the resolved configuration.
2. Verify actual footprints, halos, pin access and the perimeter corridor. Check PDN connectivity
   before going beyond placement. Record utilization before and after CTS and legalize the result.
3. Route the complete chip flat, retaining the SRAM macro. Require clean setup/hold, antenna, routing
   and signoff DRC, and LVS reports.
4. Run Tiny Tapeout precheck on the resulting streamout. Record the source revision, tool and PDK pins,
   resolved config, run directory and reports alongside any pass claim.

No routed full-chip result or precheck pass is recorded. See [development](development.md#tiny-tapeout-flow)
for how to run the flow.

## Models and HDL

- Hardcaml is not validated against the full-brick topology.
- Arty A7: the board demo does not validate the target brick on hardware.
- Spade: full CPU and brick translation are not implemented. Only the ALU and two memory leaves exist.

## Protocols

- Full-Speed packet-level host/device support includes bulk multi-packet transfers, and the Rust decoder accepts clock-aligned pin samples. Generated CPU programs still only send fixed packets when their unrolled image fits 64 words; runtime-variable CPU firmware, clock recovery and CPU-side packet reception remain open. SOF cadence and electrical timing/compliance are not modeled.
- USB 2.0 High-Speed has packet-level bulk OUT and IN endpoint/device handlers. Host software segments OUT data, handles DATA toggles, NAK retransmission and PING/NYET flow control; bulk IN reads ACK and deduplicate DATA, retry NAK, and stop on short packets or the requested byte count. `HighSpeedHost` performs packet-level enumeration and exposes standard endpoint-zero configuration, interface, device/interface/endpoint status, endpoint-halt and remote-wakeup requests; `HighSpeedControlDevice` serves them, and acknowledged endpoint-halt changes are synchronized with active bulk endpoints. `HighSpeedDevice` combines endpoint-zero control with descriptor-selected bulk endpoints; successful SET_CONFIGURATION and SET_INTERFACE requests activate the selected bulk endpoints. Configuration and alternate-setting changes recreate the bulk runtime, clearing its queues and DATA toggles. Non-bulk endpoints remain outside this runtime. Retry limits are caller-configurable; default host instances are unbounded. Timing, chirp negotiation and PHY behavior are not modeled. USB 3.x/USB4 software contains coding primitives, not complete links: ordered-set handling, link training/state, physical signaling, USB4 routing and USB3/PCIe/DisplayPort tunneling remain open. These paths do not run at line rate on the 96 MHz CPU ([protocols](protocols.md)).
- ULPI/eFPGA feasibility and the brick's clock/floorplan targets need re-evaluation against the current architecture.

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

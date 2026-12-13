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

- Full-speed enumeration reads all indexed configuration descriptors, validates and parses interfaces, alternate settings and endpoints, then selects the first configuration. The device gates non-control traffic and endpoint status/feature requests by the active configuration and alternate setting; device/interface GET_STATUS and advertised remote-wakeup feature state are modeled. Isochronous endpoint packets use DATA0 without handshakes or retries; their interval scheduling is not modeled. Interrupt IN/OUT scheduling uses descriptor intervals against caller-supplied SOF frames, but SOF cadence remains caller-controlled. Endpoint packet state must still be configured separately by the application. Configuration and alternate-setting changes reset affected endpoint halts and DATA toggles. The host can explicitly read language-ID and UTF-16LE string descriptors, but enumeration does not fetch them automatically. Exact class/vendor IN and OUT control requests can be configured on the device and transferred in multiple packets. OUT payloads are recorded after the status ACK; no USB class-specific behavior is built in. Bounded non-isochronous OUT/IN and control-stage retries are available only after no response; timed polling and wall-clock timeouts are not implemented. Packet-level bus reset restores device/host protocol state, but electrical reset signaling and duration are not modeled.
- The full-speed CPU examples still send fixed one-byte DATA0/DATA1 packets only. Variable-length firmware streaming and packet reception in CPU firmware are not implemented.
- USB 3.2 Gen 1 symbol/scrambler codecs and Gen 2 data/control-block codecs exist. Gen 2 training/SYNC/SDS scrambling and raw 192-bit SKP framing are modeled, but SKP payload validation, ordered-set sequencing, insertion policy, link training and link state are open. Gen 4 encodes/decodes one 480-symbol block with RS(504,480), binary/ternary conversion and up to 12-symbol correction; transmitter distribution, ternary PHY, link state, USB4 routing and protocol tunneling are open. USB 2.0 High-Speed timing and PHY behavior are also unimplemented. None run at line rate on the 96 MHz CPU ([protocols](protocols.md)).
- ULPI/eFPGA feasibility and the brick's clock/floorplan targets need to be re-evaluated against the current architecture.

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

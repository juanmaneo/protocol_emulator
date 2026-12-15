# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; software,
RTL simulation, synthesis and linked-library results are not physical signoff.

## Coding rule gaps

- Close the strict 100% Rust line/region/function coverage gate without private-item tests,
  production test hooks or suppressions. Public-contract tests cover additional reachable paths;
  defensive invariant/error branches remain unexecuted. See [verification](verification.md).

## Models and HDL

- Spade still lacks full nibble, CPU and brick lowering. Remaining first blockers include
  combinational processes, indexed part selects, wide packed values, packed-word writes and
    parameterized hierarchy.
  See the [transpiler limits](../ocaml/transpiler/VALIDATION.md#current-first-lowering-blockers).
- Arty A7 needs Vivado implementation, setup/hold and unconstrained-path/CDC review, 100 MHz timing
  closure, a bitstream and attached-board validation. Vivado and a board are unavailable here.

## Protocols

- USB CPU TX beyond the 155-slot staging buffer, continuous/general RX beyond the 90-slot capture,
  target-side packet validation and automatic responses remain open. Clock recovery, SOF/microframe
  cadence, reset/chirp timing and electrical compliance remain unverified.
- USB 3.x needs the remaining LTSSM/PHY states, recoverable training errors, packet processing,
  credit/sequence accounting, port-role and power policy. Bounded Gen1 Polling is not a full link.
- USB4 needs payload transport, credits, topology/configuration and safe hardware path lifecycle,
  protocol-specific USB3/PCIe/DisplayPort tunneling, complete link operation and suitable PHY hardware.
  The host-side routing/header model is not an integrated USB4 controller.
- [ULPI](usb_ulpi.md) needs PHY configuration, CDC, transaction/controller and board integration.
  Same-clock packet buffering does not establish HS operation; the four-LUT fabric and serial SRAM
  path cannot sustain 480 Mbit/s, and ULPI plus parallel cascade exceeds the current harness budget.
- [QDF](qdf.md) needs autonomous heartbeat/refresh scheduling and enough storage for transactional
  packets/books, plus board validation of the synchronous SRAM host. The 128-byte SRAM cannot hold
  a 512-byte packet or an uncompressed ten-level book; live refill leaves those responsibilities
  with the external producer.

## Physical

- Integrate full staged U-region ownership, helper/capacity and physical-power guards with the
  current host-enabled TT wrapper, then qualify floorplan, PDN, placement and CTS. Older U-placement/
  CTS evidence does not qualify this RTL revision; current acceptance stops at production synthesis.
- Close post-CTS setup and SRAM slew without weakening timing, area or original-input displacement
  guards. The older diagnostic passes geometry/displacement/power but fails setup by 0.9113 ns and
  has three SRAM slew violations; it is not a production-tool or current-RTL acceptance result.
- Qualify the standalone CPU, SRAM wrapper, eFPGA and single-client eTPU on current constraints.
  Keep the fixed 1724.16 × 710.64 µm die and 10.4 ns target.
- Finish legal harness pin/corridor validation and resolve PDN warnings and `DRT-0349`.
- Complete flat routing, setup/hold, antenna, signoff DRC/LVS and Tiny Tapeout precheck. No integrated
  routed signoff or precheck pass exists. Retain source/tool/PDK/config/report evidence with results;
  see [physical evidence](../scripts/librelane/staged/RESULTS.md).

## Multi-brick

- Implement the electrical edge, actual package/harness pin allocation and board timing/return-path
  validation for the [parallel digital connector](multi_brick_edge.md).
- Coordinate memory stalls, traps and reset across bricks before general lockstep execution;
  arithmetic/shift cascade tests do not establish that protocol. A narrower serialized edge needs
  a new evaluation/stall contract, not transparent replacement of the simultaneous link signals.

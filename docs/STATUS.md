# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; software,
RTL simulation, synthesis and linked-library results are not physical signoff.

## Models and HDL

- Spade still lacks full CPU and brick lowering: runtime arithmetic/comparisons, dynamic bit reads,
  partial procedural writes/loops, output-sensitive hierarchy scheduling and SRAM macro composition.
  Full nibble and instruction-memory checks do not establish CPU/brick equivalence or general
  four-state control semantics. See the [transpiler limits](../ocaml/transpiler/VALIDATION.md#current-first-lowering-blockers).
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

- Finish integrated signoff and qualify the production configuration. BL passes all 10 applicable
  Tiny Tapeout prechecks, but uses target-only PDN/export changes; that is not a production signoff.
- Close setup, SRAM slew and clock fanout without relaxing the 10.4 ns target or displacement bounds.
  Latest CI extracted diagnostics still miss slow setup by 0.696809 ns (four paths), exceed SRAM
  slew on `A_DIN[7]` and have clock-leaf fanout 9 against a limit of 8. CI is not an accepted route.
- Repair five remaining Metal3 antenna violations with real lower-metal protection or routing changes.
  CI has routing DRC0 but no accepted outer detailed-routing result. Diagnostic Magic/KLayout DRC0
  does not replace fresh accepted, filled signoff and precheck on the final configuration.
- Qualify the standalone CPU, SRAM wrapper, eFPGA, single-client eTPU and final harness corridor;
  resolve remaining PDN/`DRT-0349` concerns. Keep the fixed 1724.16 × 710.64 µm die.
- Retain source/tool/PDK/config/report evidence and rerun timing, antenna, DRC/LVS and precheck after
  every final physical change; see [physical evidence](../scripts/librelane/staged/RESULTS.md).

## Multi-brick

- Implement the electrical edge, actual package/harness pin allocation and board timing/return-path
  validation for the [parallel digital connector](multi_brick_edge.md).
- Coordinate memory stalls, traps and reset across bricks before general lockstep execution;
  arithmetic/shift cascade tests do not establish that protocol. A narrower serialized edge needs
  a new evaluation/stall contract, not transparent replacement of the simultaneous link signals.

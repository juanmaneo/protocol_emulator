# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; software,
RTL simulation, synthesis and linked-library results are not physical signoff.

## Coding rules

- Supplementary standalone-top lint still flags the existing diagnostic `br_etpu1` module in
  `systemverilog/rtl/br_etpu_corner.sv`: filename/module mismatch and missing final newline.
  The standard RTL gate passes; this probe is not part of the production brick hierarchy.

## Models and HDL

- Spade still lacks full-brick lowering: external SRAM binding, enum/sequential-case clients,
  dynamic arbiter writes and remaining eFPGA/eTPU composition. CPU checks at 2, 3 and 8 nibbles
  do not establish full-brick or inter-brick equivalence. Signed dynamic indices and general
  four-state control semantics remain unsupported; see the [transpiler limits](../ocaml/transpiler/VALIDATION.md#current-first-lowering-blockers).
- Arty A7 needs Vivado implementation, setup/hold and unconstrained-path/CDC review, 100 MHz timing
  closure, a bitstream and attached-board validation. Vivado and a board are unavailable here.

## Protocols

- USB CPU streaming TX still needs production-RTL timing and safe underrun handling. The
  [live-refill example](../examples/usb_fs_stream_tx.md) requires exactly five EX clocks per
  memory access on the uncached Rust Brick; contention or late refill corrupts its timing/data.
  General RX beyond the 90-slot capture, target-side validation and automatic replies remain open.
  Clock recovery, SOF/microframe cadence, reset/chirp timing and electrical compliance are unverified.
- USB 3.x needs the remaining LTSSM/PHY states, packet processing, wire credit/sequence accounting,
  port-role and power policy. Recoverable Gen1 Polling is not a complete link.
- USB4 needs wire framing/integrity/credit handling, topology/configuration, hardware path lifecycle,
  protocol-specific USB3/PCIe/DisplayPort tunnels, complete links and suitable PHY hardware.
  Host payload queues and receiver-slot receipts are not an integrated USB4 controller.
- [ULPI](usb_ulpi.md) still needs physical CDC constraints/MTBF review, PHY/board and transaction
  controller integration. Configured FS/LS CDC transport does not establish HS operation; the
  four-LUT fabric and serial SRAM path cannot sustain 480 Mbit/s, and ULPI plus parallel cascade
  exceeds the current harness budget.
- [QDF](qdf.md) still needs a board pin driver, measured refill/deadline performance and storage for
  autonomous on-chip publishing/receiving. The host publisher schedules heartbeats/refreshes and
  stores full books, but the ASIC's 128-byte SRAM cannot hold a 512-byte packet or an uncompressed
  ten-level book. Host scheduling and storage do not remove that limit.

## Physical

- Finish integrated signoff and qualify the production configuration. BL passes all 10 applicable
  Tiny Tapeout prechecks with target-only PDN/export changes; that is not production signoff.
- Close timing and electrical limits at 10.4 ns without relaxing displacement bounds. Latest CK
  extracted diagnostics miss slow setup by 0.801379 ns (five paths), exceed SRAM DIN7 slew and
  DOUT11 capacitance, and retain clock-leaf fanout 9 against 8. The separate sizing experiment
  still needs routing/extraction; its estimates do not establish closure.
- Repair CK's six antenna violations (five Metal3, one Metal2). Lower-metal protection fixes the
  five earlier CI offenders, but the reroute creates different failures. Native routing DRC0 is
  not an accepted outer route or fresh filled signoff/precheck.
- Qualify the standalone CPU, SRAM wrapper, eFPGA, single-client eTPU and final harness corridor;
  resolve remaining PDN/`DRT-0349` concerns. Keep the fixed 1724.16 × 710.64 µm die.
- Retain source/tool/PDK/config/report evidence and rerun timing, antenna, DRC/LVS and precheck on
  the final physical revision; see [physical evidence](../scripts/librelane/staged/RESULTS.md).

## Multi-brick

- Implement the electrical edge, actual package/harness pin allocation and board timing/return-path
  validation for the [parallel digital connector](multi_brick_edge.md).
- Coordinate memory stalls and pre-commit traps across bricks for general lockstep. The real-brick
  chain's fail-stop supervisor detects divergence after the edge; it cannot undo committed writes
  or output effects. A narrower serialized edge needs a new evaluation/stall contract, not a
  transparent replacement of the simultaneous link signals.

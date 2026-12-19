# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; software,
RTL simulation, synthesis and component results are not physical signoff.

## Validation

- Run the hosted CI end to end with the source-built Icarus backport; the dev image build and
  its installed-tool and cocotb checks pass locally
  ([verification](verification.md#simulator-provenance)).

## Models and HDL

- Arty A7 needs Vivado implementation, setup/hold and unconstrained-path/CDC review, 100 MHz
  timing closure, a bitstream and attached-board validation. Vivado and a board are unavailable.
- General signed dynamic-index/widening remains outside the bounded Spade backend. Combinational
  procedural `if`/`case` unknown-control lowering is not four-state equivalent (384/576 mismatches
  in the dedicated `always_comb` fixture); that gate does not characterize sequential control flow.
  Production-brick plus bounded one/two/three-brick linear-chain checks do not establish
  arbitrary-topology equivalence ([transpiler limits](../ocaml/transpiler/VALIDATION.md)).

## Protocols

- CPU-only USB streaming RX beyond the 90-slot capture, target-side validation and automatic
  replies remain open. The old live-refill TX image is still model-only; the tested
  [CPU-fed serializer](../examples/usb_cpu_tx.md) is explicit additional peripheral hardware.
- USB3 still needs complete Rx.Detect/Polling acquisition, Recovery/Hot Reset/Loopback training,
  upstream policy, enumeration/LMP negotiation, non-bulk endpoints, streams, endpoint timers
  and broader halt/reset policy. Downstream Gen1 bulk/power processing is not a complete link.
- USB4 still needs physical-topology discovery/port unlocking, enabled-TMU synchronization,
  multihop allocation, PCIe/DisplayPort/Gen T orchestration, notification recovery and resolution
  of uncertain writes. Observed-router initialization and adjacent Gen X tunnels are not a
  complete USB4 controller. The [sideband examples](usb4_sideband.md) cover 10-bit symbols only;
  LT/ELT/AT/RT transactions, delimiters and CRCs remain open.
- [ULPI](usb_ulpi.md) still needs canonical CPU/board integration, a selected PHY, physical CDC/
  MTBF and timing constraints, allocated VID/PID and power/electrical qualification. The standalone
  enumerating FS device does not establish High-Speed operation or suspend-current compliance.
  ULPI plus parallel cascade exceeds the current harness budget.
- All USB speeds still need actual PHY/clock/line-rate and electrical validation. High-speed USB
  requires hardware beyond the existing logical pins and four-LUT fabric.
- [QDF](qdf.md) needs Vivado and carrier/voltage/timing qualification, physical programming and
  measured host/refill deadlines. Autonomous on-chip books or 512-byte packets still need more/
  external memory or reduced scope; the board-capable publisher keeps them in host RAM.

## Physical

The production Tiny Tapeout flow places the brick as hardened rectangular blocks in the U
floorplan ([architecture](architecture.md#physical-placement)), closes at 10.4 ns on all
corners with no slew, capacitance or fanout violation, passes precheck and passes the gate-level
cocotb run ([verification](verification.md#tiny-tapeout)). Still open:

- Slow-corner setup margin is +0.041 ns, on the eFPGA `int_in` to `ext_out` path to `uo_out[0]`.
  Any change to the eFPGA, the `uo` multiplexer or the clock tree needs a new timing check.
- Standalone component and corridor qualification, and the `DRT-0349` disposition (seven
  `LEF58_ENCLOSURE` rules without a cut class are skipped by detailed routing; Magic and KLayout
  DRC are clean).


## Multi-brick

- Qualify the electrical edge, actual package/harness pin allocation and board timing/return
  paths for the [parallel connector](multi_brick_edge.md).
- A narrower serialized edge needs a new evaluation/stall contract, not transparent replacement
  of the simultaneous link signals. Coordinated abort cannot roll back committed SRAM halfwords.

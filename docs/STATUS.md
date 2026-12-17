# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; software,
RTL simulation, synthesis and component results are not physical signoff.

## Validation

- Finish fresh aggregate Rust coverage and the final full RTL/Veryl rerun. Workspace format,
  check, Clippy and 1,204 tests passed before the final reviewed USB3/USB4 corrections. Those
  corrections pass focused regressions; fresh full acceptance remains blocked at the 30 GiB
  disk floor. Scoped coverage and earlier global passes do not replace a fresh full run.
- Run the hosted CI end to end with the source-built Icarus backport; the dev image build and
  its installed-tool and cocotb checks pass locally
  ([verification](verification.md#simulator-provenance)).

## Models and HDL

- Arty A7 needs Vivado implementation, setup/hold and unconstrained-path/CDC review, 100 MHz
  timing closure, a bitstream and attached-board validation. Vivado and a board are unavailable.
- General signed dynamic-index/widening and X/Z-control semantics remain outside the bounded
  Spade backend; production-brick and two-brick checks do not establish arbitrary-topology
  equivalence ([transpiler limits](../ocaml/transpiler/VALIDATION.md)).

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
  complete USB4 controller.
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

- Harden the committed RTL again. The best earlier candidate (CQ: one slow setup endpoint at
  **−0.326676 ns**, the CPU zero flag; native DRC, antenna, slew, capacitance, fanout and hold
  clean) was lost with `target/`, together with its target-only ECO scripts
  ([physical record](../scripts/librelane/staged/RESULTS.md)). The carry-independent zero
  path now in the RTL targets that endpoint; its timing gain is not yet measured.
- Close setup at 10.4 ns without relaxing the fixed 1724.16 × 710.64 µm die, U placement or
  original displacement/capacity bounds, then run fill, foundry DRC/LVS, final antenna/timing
  and a fresh Tiny Tapeout precheck on that same candidate. Historical BL precheck is separate.
- Qualify standalone component/corridor results and final PDN/`DRT-0349` disposition. Preserve
  source/tool/PDK/config/report evidence ([physical record](../scripts/librelane/staged/RESULTS.md)).


## Multi-brick

- Qualify the electrical edge, actual package/harness pin allocation and board timing/return
  paths for the [parallel connector](multi_brick_edge.md).
- A narrower serialized edge needs a new evaluation/stall contract, not transparent replacement
  of the simultaneous link signals. Coordinated abort cannot roll back committed SRAM halfwords.

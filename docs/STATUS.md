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

Candidate D (source snapshot `919814f4`) places the brick as hardened rectangular blocks in the U
floorplan ([architecture](architecture.md#physical-placement)). It passes the pinned Tiny Tapeout
precheck (10/10 applicable checks), has positive setup and hold slack in all three corners, and
passes routing DRC, Magic DRC, standard KLayout DRC, LVS, antenna, power-grid, slew, capacitance and
fanout checks. This is not a complete physical signoff: the IHP maximal KLayout deck reports 11
`NW.d` errors in deep mode, while a controlled `NW.d`-only flat run on the same GDS reports zero;
the mode/hierarchy-dependent discrepancy is unresolved. Detailed routing also skips seven
unsupported enclosure rules. Flat zero is not a signoff pass or waiver. An isolated candidate-D
gate-level cocotb run passed two tests and skipped one prerequisite test.

- Candidate D timing margins are setup +0.1203 / +3.0082 / +4.7073 ns and hold +0.4708 / +0.2064 /
  +0.0474 ns (slow / typical / fast). The small positive slow setup margin remains sensitive to
  changes on the critical path.
- A controlled KLayout comparison used the same candidate-D GDS, top cell and `NW.d`-only deck:
  deep mode reported 11 errors (`target/maximal-drc-deep-20261219i/`), and flat mode reported zero
  (`target/maximal-drc-flat-20261219i/`). Only `NW.d` was run; no full all-rule flat maximal run has
  been performed. The odd-polygon diagnostic was inconclusive because deep mode rejected
  `odd_polygons` and requested `deep_reject_odd_polygons`; it did not execute that check. The official
  deep-mode report remains open for KLayout/IHP/foundry disposition.
- The 11 maximal-deck errors occur at six mismatched facing `N`/`FS` row boundaries after macro
  halo cuts, but exact GDS inspection also implicates adjacent fill, decap and functional cells.
  Row mismatch is therefore not a proven root cause. A diagnostic ODB-only trim aligned those six
  row coverages without moving placed instances, but was not carried through tapcell, placement,
  routing, GDS and DRC. Bounded ±1/±2-row macro shifts found no zero-mismatch variant; SRAM ±1 row
  reduced the report to four pairs and 1,509.600 µm, without a maximal-DRC run. PDK-only flat-DRC
  matrices reproduced all 11 original markers plus eight truncated-context errors, but full-chip flat
  mode reports zero, so these local reproductions are context-dependent and do not establish a
  physical root cause. Bounded X shifts and single-spacer substitutions did not provide a general fix,
  and all 314 non-baseline width-preserving sequences of up to three spacers retained the original
  marker error. These isolated diagnostics are not production fixes.
- The pinned Tiny Tapeout `tt_tool.py` invokes stock LibreLane from JSON configuration; the reviewed
  path provides no supported post-`CutRows` hook for this trim. Do not suppress the errors or edit
  foundry rule decks. No production geometry change is presently justified; any future supported
  correction requires a fresh complete run, and the deep-mode discrepancy still needs tool/foundry
  disposition.
- Standalone component and corridor qualification remain open. The seven `DRT-0349` warnings are
  emitted while reading the technology LEF, before design data, and correspond exactly to its seven
  legacy `ENCLOSURE` statements: one `Cont`, two `Via1`, one `Via2`, one `Via3` and two `TopVia1`.
  OpenROAD skips these no-`CUTCLASS` rules, so the warnings are not net-specific and placement cannot
  resolve them. Native routing DRC0 remains incomplete coverage until a supported router/rule flow
  and fresh signoff close that gap; the warnings are not waived.


## Multi-brick

- Qualify the electrical edge, actual package/harness pin allocation and board timing/return
  paths for the [parallel connector](multi_brick_edge.md).
- A narrower serialized edge needs a new evaluation/stall contract, not transparent replacement
  of the simultaneous link signals. Coordinated abort cannot roll back committed SRAM halfwords.

# Full-brick physical progress — 2026-12-12

**Not signoff:** the full brick still has no routed DRC/LVS or Tiny Tapeout precheck pass.
No SRAM capacity, eTPU count, clock target, die size or checker was reduced to obtain these results.
The current physical target is a centered CPU with one composite west side block and one mirrored
east side block, each containing one Bridge/eFPGA and two eTPUs. That side-block RTL and its
256-word SRAM bank mapping remain unbuilt.

## Production submission integration

Fresh `scripts/tt_precheck.sh build` attempts exposed two integration gaps before placement:

1. `target/tt-build-cur`: Verilator `MODMISSING` for `RM_IHPSG13_1P_64x16_c2`.
   The submission config had no SRAM `MACROS` declaration, although the RTL instantiated it.
2. `target/tt-build-cur2`: after adding the macro views, lint and synthesis passed, but
   `OpenROAD.GeneratePDN` failed with `PDN-0235`: all four SRAMs were unplaced.

`tiny_tapeout/src/config.json` now declares portable PDK GDS/LEF/liberty views, a local
port-only lint/synthesis blackbox, all four explicit SRAM placements, both SRAM power-pin
connections, and a multilayer grid with 20 µm horizontal pitch. Core rings remain disabled;
multilayer connectivity and ring generation are separate controls. The four 64×16 SRAMs
still provide **256 words per brick**. Their placements are provisional SRAM locations,
not hardened bridge outlines or evidence of the required rotations.

The local build wrapper's default venv was broken. These attempts used:

```sh
TT_VENV_DIR=target/tt-venv-retry-2 TT_BUILD_DIR=target/tt-build-cur scripts/tt_precheck.sh build
TT_VENV_DIR=target/tt-venv-retry-2 TT_BUILD_DIR=target/tt-build-cur2 scripts/tt_precheck.sh build
```

Both are failed historical attempts, not commands that now reproduce their earlier errors.
Build directories are preserved; use a fresh `TT_BUILD_DIR` for another complete build.

## Production-top state replays

To avoid repeating unchanged synthesis, the final config was merged with TT's generated
8×4 die and pin-template config and replayed from the completed
`target/tt-build-cur2/runs/wokwi/16-odb-setpowerconnections/state_out.json`.
All 22 production `.sv` sources were compared byte-for-byte against that build's copies:
unchanged. This is the production `tt_um_protocol_emulator`, **not** diagnostic `br_stage`.
The existing uncommitted `pdn_regions.tcl` CPU rectangle is also used; it is not a U.

Resolved config: `target/tmp/tt-production-check/config.json`.
LibreLane image: `ghcr.io/librelane/librelane:3.1.0.dev8`; PDK:
`e73adb4045731ddec21634146d536380057f6a26`, `ihp-sg13cmos5l`.
Each invocation was limited to four CPUs, 16 GiB and 1,200 seconds, with no concurrent heavy
EDA job. No invocation below timed out.

Paths below are under `target/tmp/tt-production-check/runs/`:

| Run | Range / result | Reported evidence |
| --- | --- | --- |
| `PDN_1` | `Odb.ManualMacroPlacement` → `Checker.PowerGridViolations`: **passed** | 4 SRAM macros; grid violations = 0, including VPWR = 0 and VGND = 0 |
| `PLACE_1` | `OpenROAD.STAMidPNR` → `OpenROAD.DetailedPlacement`: **passed** | `design__violations=0`; inherited grid count = 0; instance area 896,137 µm² |
| `CTS_1` | Stock CTS: **failed** | DPL-0033; 25 overlaps and 25 padding violations |
| `CTS_DIAMOND_1` | Diamond CTS: **passed**; following timing repair: **failed** | CTS placement violations = 0; post-CTS repair inserts 7,472 hold buffers, then DPL-0036 on 1,091 instances |

The diamond replay changes only the detailed-placement algorithm at DPL-capable Tcl steps:
`detailed_placement` is forwarded with `-use_diamond_legalizer`. It does not disable
`check_placement`, suppress violations, alter RTL, or invent new timing exceptions. The
experimental runner is retained at `target/tmp/tt-production-check/diamond.py`; it is **not**
selected by the production TT flow or committed as its solution.

After diamond CTS, the **recomputed nominal-corner** estimated setup worst slack was
+0.108185 ns and hold worst slack was −0.424454 ns. This is pre-routing timing, **not timing
closure**. Some fast/slow values in the same state are inherited from earlier steps and must
not be presented as fresh post-CTS corner results. Failed post-CTS repair reports 86.4319%
pre-DPL utilization after its buffer insertion; no successful repaired placement exists.

Artifact SHA-256 (artifacts are gitignored and local):

| Artifact | SHA-256 |
| --- | --- |
| Resolved config | `2269e2a104db1e68f7d7450e527b078639e499d64c9e735b1fb6b1ad91490ae2` |
| `PDN_1/14-checker-powergridviolations/state_out.json` | `9fb7af96efa5825c22a5cfeeaa8845348fb0d368d6e79aa4108ccb8462095eaa` |
| `PLACE_1/04-openroad-detailedplacement/state_out.json` | `24ff9c0e6e647f99f1f01d1f5718448db57beeeff77c63691f0adc8b426d6b1b` |
| `CTS_DIAMOND_1/02-openroad-stamidpnr-1/state_out.json` | `29a222a97838c40e9f00f34a58df100644e321d8244f49f36aa5a3948249c28f` |

`flow.log`, per-step logs/configs/states and top-level run logs are retained beside these
artifacts. These partial replays do not create a submission or allow running precheck.

## Reusable block pin planning

A fresh production-configuration bridge hardening run `BRIDGE_PROD_1` (2026-12-12) completed the
full flow at 10.4 ns on the committed 500 x 510 µm outline with one real 64 x 16 SRAM macro and
the production `br_bridge_pins.cfg` pin order: slow-corner setup +0.388 ns and hold +0.677 ns
with zero setup and hold violations, 0 routing DRC, 0 Magic DRC, 0 KLayout DRC, 0 LVS
differences and 0 antenna violations, 74,733.3 µm² stdcell area. Together with `ETPU_DUAL_S1_1`
this gives the first measured timing-clean, signoff-clean bridge and eTPU macro records in this
checkout. Neither is the rotation-pin variant: the changed-pin rotation mapping still needs the
coordinated RTL/model/test validation described below.

[`scripts/librelane/rotatable/`](../scripts/librelane/rotatable/README.md) adds opt-in bridge
and `etpu_dual` pin configs, exact-once coverage checks and rotation tables. It covers 125
bridge and 114 eTPU non-power pins. The checks report, rather than change, six labelled
endpoint differences between current production wiring and the selected rotation convention.
Changing those connections affects operand-port selection/client identity and needs coordinated
RTL/model/test updates; the new configs are not silently enabled in production.

A fresh standalone bridge run used the existing 290×401.4 µm outline and 64×16 SRAM with only
its IO pin-order config changed to `rotatable/bridge_pins.cfg`. Scratch is under
`target/tmp/rotatable-bridge/`; the resolved config SHA-256 is
`438a61e0197060f7a30d2f7788224f3a14d5ae074f20516b1339de494cc389ef`.
Both jobs were limited to four CPUs, 12 GiB and 1,200 seconds; neither timed out.

- `BRIDGE_ROT_1`: lint, synthesis, PDN, placement and CTS completed, but post-CTS timing repair
  failed DPL-0033 (six overlaps and six padding violations).
- `BRIDGE_ROT_DIAMOND_1`: replay from the first run's post-CTS timing state, with diamond
  legalization. Repair inserted 637 hold buffers; legalization failed DPL-0036 on 78 instances.

**The changed-pin bridge has not passed routing, DRC or LVS.** This result does not establish
whether four rotated bridge/eTPU macros fit. It is not a reason to reduce SRAM capacity or
withdraw the rotation requirement.

## eTPU MAC timing iterations

Six complete `etpu_dual` hardening runs used the same 10.4 ns SDC, pin-order configuration,
PDK and 65% core utilization target. The `PL80` run changed only global-placement target density
from 85% to 80%. All completed antenna, LVS and DRC checks; the first five still fail slow-corner
setup, so none of those is a timing-clean macro.

The seventh run, `ETPU_DUAL_S1_1`, used the two-stage MAC now committed in `rtl/etpu.sv`: the
STREAM clock registers the four products and the next clock adds them into the accumulators, so
no clock carries both the multipliers and the accumulator adder. A READ that lands on the
completing clock returns the completing value through one registered mux on `out_data`, so the
cycle behavior is unchanged and the port needs no extra wait state. It closed slow-corner setup
at +1.672 ns with zero setup and hold violations, routed with 0 routing DRC, 0 Magic DRC, 0
KLayout DRC, 0 LVS differences and 0 antenna violations. It is the first timing-clean,
DRC/LVS-clean `etpu_dual` macro at the 10.4 ns target, and the Rust, OCaml and SystemC models
mirror it cycle for cycle.

| Run | MAC implementation/configuration | Slow-corner setup WNS | Stdcell area |
| --- | --- | ---: | ---: |
| `ETPU_DUAL_UTIL65_SDC1` | Original serial `acc + prod0 + prod1` | −1.192352 ns | 90,560.3 µm² |
| `ETPU_DUAL_DOT17_1` | 17-bit product sum, then accumulator add | −1.665329 ns | 87,720.8 µm² |
| `ETPU_DUAL_CSA_1` | Carry-save compression, then one accumulator add | −0.989927 ns | 89,012.6 µm² |
| `ETPU_DUAL_ACT1LANE_1` | Duplicated activation-high registers per row | −1.632508 ns | 91,035.7 µm² |
| `ETPU_DUAL_PL80_1` | Carry-save RTL, placement target density 80% | −1.104926 ns | 88,994.5 µm² |
| `ETPU_DUAL_BOOTH_1` | Explicit radix-4 Booth recoding plus carry-save tree (reverted) | −1.668898 ns | 101,383 µm² |
| `ETPU_DUAL_S1_1` | Two-stage MAC: products registered one clock after STREAM, added next clock | **+1.672 ns** | 92,888.2 µm² |

The Booth recoding experiment was reverted from `rtl/etpu.sv` after its run: it was both slower
(WNS −1.668898 ns, worst path registered `act1`/`act0` rows into an accumulator) and ~12 µm² larger
than the carry-save form. Verilator lint, Yosys synthesis/check, Rust model tests and Icarus traces
at 24- and 32-bit accumulator widths pass for the committed carry-save RTL. The carry-save run's
worst path starts at registered activation `act1` and ends in an accumulator. Full-chip timing is not
established by these standalone macro runs.

## Standalone CPU and bridge hardening follow-up (2026-12-12)

The two latest standalone CPU experiments both completed routing and passed Magic/KLayout DRC and
LVS, but neither is timing-clean or warning-clean at the 10.4 ns target. The baseline
`CPU32_PREFIX_1` has slow-corner setup WNS **−2.012 ns**, TNS **−17.939 ns**, and 36 setup
violations. Its worst path begins at the registered ALU function bit `fn[2]`, traverses the
ALU/zero-detect path and ends at `zero_hi_out`; the output delay is 2.08 ns. The run also has one
max-fanout violation and unresolved `GRT-0281` (clock fanout), `DPL-0700` (placement negotiation),
and antenna pin-metadata warnings. `CPU32_ONEHOT_1` tried a one-hot register-file read mux; it
regressed to WNS **−2.702 ns**, TNS **−30.937 ns**, 55 setup violations and 1,006 over-threshold
long wires. It also passed DRC/LVS but retained `GRT-0281`, `RSZ-0062`, `GRT-0296` and antenna
pin-metadata warnings. The one-hot RTL experiment was reverted. These runs provide no CPU signoff.

For `BRIDGE_PROD_1`, the 150 µm max-wire-length repair cap in `scripts/librelane/br_bridge.json`
produces the sole non-accepted warning, `RSZ-0065` (emitted during post-GPL and post-GRT repair).
The bridge otherwise has slow-corner setup +0.388 ns and hold +0.677 ns, zero setup/hold
violations, zero routing/Magic/KLayout DRC, zero LVS differences, zero antenna violations, and no
reported PDN violations. Removing the cap has not been shown to produce a clean standalone run:
a separate capacity-only staged bridge placement set both caps to zero, but stopped at detailed
placement, had nominal setup WNS −14.112 ns and PDN/GRT warnings, and did not run standalone bridge
routing or signoff. It cannot validate or invalidate the production bridge's `RSZ-0065` warning.
A warning-free bridge configuration has not yet been demonstrated; the only currently accepted
warning remains `DRT-0349`.

## Regressions and next physical work

CI now runs the lightweight contracts:

```sh
python3 -B -m unittest discover -s test -p test_physical_config.py -v
python3 -B -m unittest discover -s scripts/librelane/rotatable -p 'test_*.py' -v
```

Locally: 34 SRAM-config tests and 29 rotation tests pass, including mutation checks.
Without a local PDK or old macro LEFs, only the explicitly optional inventory checks skip.
These are static/configuration guards, not replacements for PDN, placement or signoff.

Physical closure remains blocked on CPU timing/warning cleanup and the production bridge's
`RSZ-0065`; the full production top also has not completed CTS legalization, routing or signoff.
The standalone eTPU setup blocker is closed only for its near-square `ETPU_DUAL_S1_1` outline; the
banded outline did not meet slow-corner timing. The current target supersedes the older compass
experiment: a centered CPU, one west composite side block and its mirrored east counterpart, each
with one Bridge/eFPGA and two eTPUs, preserving 256 × 16-bit SRAM words. The composite block RTL,
its four-bank address/arbitration map, mirror pin contract and floorplan are not implemented. First
harden eTPU and eFPGA independently, then the Bridge, then compose each side block and route the
integrated top flat. CPU timing closure, the new side-block work, full-top routing, DRC/LVS and
precheck still require actual passing runs.

## Banded eTPU macro experiments (2026-12-11/12)

The CPU-first staged brick (cpu, bridge, etpu, full stages) was revalidated end to end on
2026-12-11 under the current strict runner: every stage `status=succeeded`, `rc=0`,
`placement_successful=true`, full-stage 793,263 µm² instances at 65.7 % utilization with zero
reported placement and power-grid violations. Receipts are in `target/tmp/staged-run/runs/`.

The next step, sizing hardened macros into the banded tile that the staged plan already proved,
failed on slow-corner timing. The full-stage eTPU fences are 840 × 118 µm; a macro-shaped die of
860.16 × 120 µm (30 rows, core 856.32 × 114.30) holds at most 77,048 µm² of cells at the 85 %
placement target. Three completed runs of that outline (`target/librelane/runs/ETPU_BAND_{3,4,5}`):

| Run | Configuration | Slow setup WNS | Slow hold WNS | Content at DPL |
| --- | --- | ---: | ---: | ---: |
| `ETPU_BAND_3` | `AREA 0`, layer adjustment 0.23, congestion allowed | −2.141 ns | +0.703 | 64,578 µm² |
| `ETPU_BAND_4` | `AREA 1` | −2.491 ns | +0.693 | 64,698 µm² |
| `ETPU_BAND_5` | `AREA 1` plus full-TNS setup repair (100 %) and 0.05 ns margins | **−1.704 ns** | +0.630 | 64,698 µm² |

All three routed completely with zero DRC, LVS and antenna errors; every failure is slow-corner
setup (1.08 V / 125 °C), concentrated in the stage-2 carry-save/accumulator cone (the violator
list is a 12-deep xnor-to-a21o chain). Full-TNS repair measurably helps (−2.491 → −1.704) but the
resizer exhausts its area headroom before closing: 33-34 violating paths stay from DPL through
post-route. At the same clock, the near-square DELAY-4 macro (`ETPU_DUAL_S1_1`, 92,888 µm² of
cells) is timing-clean. These banded-outline runs tested the older four-compass proposal; their
area/aspect-ratio results do not determine fit or timing for the current west/east composite
side-block topology.

Structural carry-select rewrites of the stage-2 adder (`sel_add` function and generate forms) were
attempted and reverted: Yosys rejects `return` statements, non-constant local ranges and
cross-generate-block bit dependencies, Icarus rejects constant selects of generate signals in
procedural blocks, and the Veryl transpiler silently drops functions — so any structural adder
today breaks one of the tool contracts. The committed behavioral carry-save adder stays; all
checks pass for it (`sv_check.sh` 217/217 traces, Verilator/Yosys clean, Rust 20/20).

An `AREA 2` run with the same repair settings completed the sweep and is worse (`ETPU_BAND_6`,
slow setup −2.334 ns, 34 paths): the AREA-strategy family cannot close the slow corner in this
aspect ratio at any area setting measured (AREA 0 −2.141, AREA 1 −1.704 with full-TNS repair,
AREA 2 −2.334). The committed `etpu_dual.json` keeps the best measured state (AREA 1 with
full-TNS repair and 0.05 ns margins, i.e. the `ETPU_BAND_5` configuration).

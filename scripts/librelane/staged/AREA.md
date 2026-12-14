# Area and SRAM findings

The 2026-12-10 numbers below are **historical component/four-bridge diagnostic measurements**,
not measurements of the current one-SRAM, one-eFPGA, one-eTPU brick. The fixed die remains
1724.16 × 710.64 µm. This physical audit does not reduce SRAM capacity, accumulator width or
four-LUT fabric size. Old dual-port eTPU/cache/bridge areas are not current component budgets.

## Bridge: distinguish cells from the outline

`target/librelane/runs/br_bridge_B7/final/metrics.json` and its final DEF/LEF record:

| Quantity | Measured area (µm²) |
| --- | ---: |
| Die: 290 × 401.4 | 116,406 |
| Standard cells after routing | 78,192 |
| SRAM macro | 15,240.4 |
| Combined standard cells and SRAM | 93,432 |

Die area minus cell/macro area is not a separate routing-area requirement: metal can run above
cells. Margins, filler/decap and whitespace also occupy the outline. The current outline is a
starting point for aspect-ratio, SRAM-location, pin-access and PDN experiments, not a proven minimum.

## eTPU: improve sizing before removing functionality

`target/librelane/runs/S_etpu_dual_1/final/metrics.json` and LEF report an outline of
448.01 × 466.73 µm (about 209,100 µm²), with 90,756 µm² non-fill standard cells and
47.85% core utilization. That run uses `FP_CORE_UTIL=40`; setting
`PL_TARGET_DENSITY_PCT=85` does not shrink its outline. Its slow setup WNS is −1.005 ns,
so it is not timing-clean despite reported zero DRC/LVS counts.

A next standalone experiment can increase `FP_CORE_UTIL` gradually, or choose absolute
rectangles, without changing the RTL. Such candidates require fresh placement, routing,
timing and signoff; neither the old nor staged area establishes their minimum footprint.
Two `etpu_port` engines were part of that historical dual-client design. The current architecture
explicitly uses `etpu_single` (one `port` and one `matrix`); this is a different block, not a
floorplan-only removal from the old measurement.

## Smaller SRAM: not available as a drop-in in this PDK

The installed `ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram` contains 30 macro LEFs.
`RM_IHPSG13_1P_64x16_c2` is the smallest shipped footprint: **236.8 × 64.36 µm**.
There is no shipped 32×16 view. The narrower 256×8 macro is physically larger
(236.8 × 74.10 µm). This describes the installed library, not every possible SRAM compiler.

Using only 32 addresses of the existing 64×16 macro saves **zero hard-macro area**.
A different compiled macro or a standard-cell memory would need separate measurement,
functional verification and timing analysis. Neither is an automatic area win.

The old four-bridge architecture had four × 64 = 256 SRAM words. The current architecture has
**one 64 × 16 macro = 128 bytes**, unchanged six-bit word addressing, and a shared arbiter.
Neither using fewer addresses nor the old four-macro total establishes an area saving in the
current single macro. CPU instruction memory is separate.

## Current one-SRAM rebalance — 2026-12-14

`plan.json:physical_target`, `physical.tcl`, and the separate `physical_config.py`
now generate and run the U constraints under the actual LibreLane Classic step API.
The unchanged legacy Python generator still uses its old rectangular CPU. The candidate
reserves four paired-nibble fences in U order, one shared fetch/control strip, west eFPGA,
one SRAM with support logic, and east single-client eTPU. The current geometry borrows
90 µm from the width of each west tiny-pair fence to enlarge shared control, retaining
all channel widths and peripheral footprints. Runs g/h/l below characterize **earlier
geometry**; their legal placement/CTS is not proof for the rebalance. Baseline h charged
every unowned CTS helper to shared; current ownership follows verified sinks. Accepted
states and raw capacity probes are distinguished below. No minimum independently
routed component footprint has been established.
[RESULTS.md](RESULTS.md) records the exact tool outcomes.

| Candidate reservation | Bounds or size (µm) | Nominal rectangle area (µm²) |
| --- | --- | ---: |
| T0, nibbles 0/1 | (780,390)–(960,670), 180 × 280 | 50,400 |
| T1, nibbles 2/3 | (1000,390)–(1270,670), 270 × 280 | 75,600 |
| T2, nibbles 4/5 | (1000,40)–(1270,320), 270 × 280 | 75,600 |
| T3, nibbles 6/7 | (780,40)–(960,320), 180 × 280 | 50,400 |
| Shared fetch/control/prefix logic | (410,30)–(740,680), 330 × 650 | 214,500 |
| eFPGA + serial client | (30,390)–(400,670), 370 × 280 | 103,600 |
| SRAM + arbiter/CPU adapter | (30,40)–(400,340), 370 × 300 | 111,000 |
| Single-client eTPU | (1310,40)–(1694,670), 384 × 630 | 241,920 |

These are **fence capacities, not cell areas, hardened macros, or measured footprints**.
Their sum is 923,020 µm²; it must not be presented as an area-utilization or fit result.
The full die is 1,225,257.0624 µm². A 24 µm continuous perimeter reserves 114,566.4 µm²
of that area, including the corners; the physical routing adequacy of that width is not yet
measured. The U's middle vertical gap is 40 µm, its horizontal gap 70 µm, and the shared
strip is separated from the nibble fences by 40 µm. These are placement-free wiring gaps;
metal is not blocked. There is no compulsory compass placement for independent peripherals.

The real SRAM remains 236.8 × 64.36 = **15,240.448 µm²**, fixed at (60.48,80.64), `R0`.
Its 10 µm all-side halo reserves 256.8 × 84.36 = **21,663.648 µm²**, including the macro.
`physical::capacity` counts actual whole row sites and subtracts that halo before enforcing
85% maximum standard-cell utilization; it does not infer capacity from these rectangular
sums. `physical::audit` checks full placed bboxes and membership again, including after CTS.
All four cascade variants have generated single-brick configs and passed real LibreLane
3.1.0.dev8 schema loading. A detached middle-brick run uses the explicitly identified
local development image's copied Nix tools; [RESULTS.md](RESULTS.md) records the image,
PDK, log, early failed/stopped attempts and current run evidence. A launch or schema
pass alone is not an area measurement. Attempt `e` reached PDN and stopped on
**17 VPWR connectivity violations**, including the SRAM `VDDARRAY!` pin, before
placement or CTS. The resumed controlled replay reproduces all 17 at 50 µm
horizontal pitch and reports **zero VPWR/VGND violations at 20 µm**, changing only
that pitch. The 16 short upper Metal4 array-supply pins require a crossing inside
y=126.105–145.000 µm; 20 µm pitch provides a VPWR stripe/vias at y=133.780 µm.
Both logical VDD!/VDDARRAY! hookups, SRAM position, halo and fences are unchanged.
Fresh integrated attempt `f` also passes PDN and completes global placement,
then stops before legalization when the shared strip exceeds its capacity limit.
This improves metal connectivity, **not cell area or SRAM capacity**; more frequent
horizontal power straps consume routing resources. Twenty lower-edge VGND via
warnings remain despite zero connectivity counts; no IR/EM or DRC result is implied.
Those PDN replays alone establish no legal placement or CTS footprint. The newer
run-g placement evidence is recorded separately below; no routed fit or signoff
is claimed.

### Rebalanced row budget, retained l3 cells (not placement)

`target/physical-audit/rebalance-m/row-budget.{log,tsv}` uses the unchanged production
capacity counter on l3's raw repaired ODB and the new region rectangles. It does not
move cells, change connectivity or legalize the retained database. The previous shared
budget was 154,820.9376 µm² of rows / 131,597.79696 µm² allowance; the same
146,677.9104 µm² of cells exceeded it by 15,080.11344 µm².

| Region | Retained cells (µm²) | Candidate whole rows (µm²) | Utilization | Headroom below 85% (µm²) |
| --- | ---: | ---: | ---: | ---: |
| T0 | 17,361.9936 | 49,669.2000 | 34.9553% | 24,856.82640 |
| T1 | 16,133.6448 | 74,305.1232 | 21.7127% | 47,025.70992 |
| T2 | 16,293.3120 | 74,305.1232 | 21.9276% | 46,866.04272 |
| T3 | 16,349.5584 | 49,669.2000 | 32.9169% | 25,869.26160 |
| Shared | 146,677.9104 | 212,840.0064 | 68.9146% | 34,236.09504 |
| eFPGA | 46,875.0240 | 101,987.4240 | 45.9616% | 39,814.28640 |
| SRAM support | 14,774.6592 | 85,632.4224 | 17.2536% | 58,012.89984 |
| eTPU | 57,403.9872 | 240,651.1296 | 23.8536% | 147,149.47296 |

Shared gains **58,019.0688 µm² of whole rows / 49,316.20848 µm² of allowance**.
T0/T3 remain separate paired-nibble fences, with the original 40/70/40 µm channel
widths, 24 µm perimeter, 10 µm west gap, SRAM origin/halo and both supply hookups.
The 85% guard, 10.4 ns clock, hold uncertainty and repair margins are unchanged.
This row-only pass justified a fresh floorplan/PDN/placement/CTS/repair experiment;
[RESULTS.md](RESULTS.md) distinguishes its accepted stages from this estimate.

### Measured rebalance m: legal CTS and rejected repair

Fresh run m regenerates floorplan/PDN/placement from h's frozen synthesized
pre-floorplan state; it does not reuse l3's raw placement. Step22 is accepted
legal CTS, with fresh zero placement violations and production ownership,
outline, corridor/halo and capacity checks passing. The accepted-ODB census is
`target/physical-audit/rebalance-m/accepted-v2-area.tsv`. Step24's final production
capacity log supplies the **unlegalized** repair column, to its printed precision:

| Region | Accepted CTS cells (µm²) | Counted rows (µm²) | CTS utilization | Raw repaired cells (µm², log precision) | Raw utilization (printed) |
| --- | ---: | ---: | ---: | ---: | ---: |
| T0 | 15,337.1232 | 49,669.2000 | 30.8785% | 17,345.664 | 34.92% |
| T1 | 14,364.6048 | 74,305.1232 | 19.3319% | 16,053.811 | 21.61% |
| T2 | 14,288.4000 | 74,305.1232 | 19.2294% | 15,888.701 | 21.38% |
| T3 | 14,288.4000 | 49,669.2000 | 28.7671% | 16,316.899 | 32.85% |
| Shared | 126,626.9760 | 212,840.0064 | 59.4940% | 146,774.074 | 68.96% |
| eFPGA | 39,677.2992 | 101,987.4240 | 38.9041% | 47,047.392 | 46.13% |
| SRAM support | 11,684.7360 | 85,632.4224 | 13.6452% | 13,856.573 | 16.18% |
| eTPU | 50,598.1728 | 240,651.1296 | 21.0255% | 56,752.618 | 23.58% |

Accepted CTS has **18,951 standard cells / 286,865.7120 µm²**, plus exactly one
**15,240.4480 µm²** SRAM: **18,952 instances / 302,106.1600 µm²** total.
Shared has **54,287.02944 µm²** headroom below 85% at CTS. After repair its logged
cell area grows by about **20,147.098 µm²**, still about **34,139.931 µm² below**
the unchanged shared allowance. All eight post-repair capacity checks pass;
none of these regions is over the 85% threshold.

Nevertheless, **repair does not reach a legal accepted state**. Stock DPL fails
on `cpu.u_core.g_nib[4].u_nib._776_` after inserting **2,525** hold buffers.
The failing T2 footprint was not narrowed and is only **21.38%** occupied by the
row counter. Its low average density cannot prove local legalizability. The
flow exits **1, not OOM**; step24 has neither `state_out.json` nor an ODB, and
step25 is not reached. Total raw standard-cell area is printed as
**330,035.73 µm²**, not a legalized footprint. The unchanged 500/100 µm
legalizer limits may be relevant, but the failed cell's post-repair position
and local available sites were not saved, so the log alone does not prove the
specific legalization root cause.

The completed read-only **m2** audit independently passes accepted-CTS
ownership/outline/capacity and placement checks, verifies **37,905 supply
ITerms**, and reports all shapes connected on both **VPWR and VGND**. The one
SRAM retains **VDD!/VDDARRAY! → VPWR, VSS! → VGND**. These fresh PSM checks are
separate from m's newly generated step08 **0/0/0** PDN counters; no post-repair
power check is possible without a saved repaired ODB. Twenty lower-edge VGND
PDN-generation warnings remain.

This is measured progress past the shared-capacity blocker, **not post-repair
fit or timing closure**. Fresh three-corner STA on accepted CTS reports setup WS
**+2.81558 / −4.77992 / −0.000924594 ns** and hold WS
**−0.166903 / −0.0488662 / −0.120523 ns** (fast/slow/typical). The slow corner also
has **−2.70928 ns** register-to-register setup WS, independent of external output
budgets. These are placement-estimated, propagated-clock results with unchanged
constraints, not routed timing or results of the rejected repair. The later
optimizer still warns of unresolved setup at `zero_hi_out`.
[RESULTS.md](RESULTS.md#completed-m-capacity-passes-post-repair-legalization-fails)
records accepted/rejected stages, fresh versus inherited power evidence,
source hashes and the targeted next diagnostic. Further geometry growth is
not justified by this failure alone.

### Historical initial mapped cells, before placement or CTS

Source: the real `13-openroad-floorplan/openroad-floorplan.log` in
`target/physical-brick-draft-5/middle/runs/u-middle-20261214-d/` (middle variant).
The hook created real EXCLUSIVE groups and blockages, fixed the SRAM, and emitted
`PHYSICAL_CONSTRAINTS_APPLIED`; the next stock macro-placement step stopped on the
already-fixed SRAM. The flow now omits that redundant step. These measurements
are not a completed placement, PDN, CTS, timing or routing result.

| Group | Mapped standard-cell area (µm²) | Counted row capacity (µm²) | Ratio |
| --- | ---: | ---: | ---: |
| T0 | 15,142.982 | 74,437.574 | 20.34% |
| T1 | 13,949.107 | 74,305.123 | 18.77% |
| T2 | 13,949.107 | 74,305.123 | 18.77% |
| T3 | 13,949.107 | 74,437.574 | 18.74% |
| Shared fetch/control/prefix | 106,566.970 | 131,620.205 | **80.97%** |
| eFPGA + serial client | 37,926.403 | 101,987.424 | 37.19% |
| SRAM support | 10,857.370 | 85,632.422 | 12.68% |
| Single-client eTPU | 49,052.304 | 240,651.130 | 20.38% |

OpenROAD reports 16,437 total instances and 276,633.798 µm² total instance area,
including one 15,240.448 µm² SRAM: **261,393.350 µm² standard cells** before
placement/CTS. The cell sum and region reservations are different quantities.
The shared strip has only about 4.03 percentage points below the 85% capacity
gate; post-optimization/CTS growth is unmeasured. These are middle-variant
figures, not measurements of the other three cascade elaborations.

### Fresh attempt f: shared-capacity failure before legalization

The real attempt-f floorplan hook reports **261,349.805 µm² standard-cell area**
and the unchanged **15,240.448 µm² SRAM**, total **276,590.253 µm²** before placement.
The shared strip is **106,490.765 / 131,620.205 µm² = 80.91%**, still below the 85%
gate but not a post-CTS growth allowance. These fresh mapping numbers differ from
the archived attempt-d table; the controlled PDN replay used the identical older
ODB to isolate the metal-grid change, rather than attributing mapping differences
to PDN pitch. Attempt f is under
`target/physical-brick-pdn20-20261214/middle/runs/u-middle-20261214-f/`.

After both global-placement steps, post-GPL repair grows the shared strip to
**119,975.386 / 131,620.205 µm² = 91.15%**, exceeding the unchanged **85%** gate.
The original 80.91% occupancy left insufficient room for the measured repair
increase of **13,484.621 µm²** in that group. The exact error is
`physical: overfull shared: 0.9115271153262937` in
`31-openroad-repairdesignpostgpl/openroad-repairdesignpostgpl.log`.
The gate runs during helper membership repair, before the original detailed
placer; this is not an observed legal footprint or a post-CTS area. The container
exited 1 without a step-31 output state or a CTS directory. No utilization limit
was raised and no helper was dropped to obtain a pass. The final run/input/report
snapshot is `target/physical-audit/pdn-fix/run-f-final-evidence.json`.

### Shared re-budget from actual row evidence

The first shared-control expansion, used by g, was **(416,30)–(650,680) µm**, inside the same die and
perimeter and outside all existing independent fences/channels. The west gap is
16 µm; the unchanged east gap is 40 µm. Nominal shared area grows by **19,800 µm²**,
but OpenROAD's whole-row counter on f's placement DB measures usable capacity
as **151,097.7888 µm²**, up **19,477.584 µm²** from 131,620.2048.

For the observed f repaired area of 119,975.386 µm², this projects **79.4025%**
occupancy and **8,457.7345 µm²** remaining below the unchanged 85% limit. It is not
a CTS-growth measurement or a routed-fit proof. Width-only expansion left only
4,702.3801 µm²; extending within unused vertical margins gives more headroom
without reducing other budgets. The 24 µm corridor, all U gaps, SRAM halo/origin,
and PDN grid are untouched. Candidate measurements, detached run g and any new
blocker are recorded in [RESULTS.md](RESULTS.md#shared-control-re-budget--2026-12-14).

Run g's actual post-GPL repair/legalization passes the unchanged guard and full
outline audit. Shared area is **120,069.734 / 151,097.789 µm² = 79.46%**, leaving
about **8,363.4 µm²** below 85%. All eight group footprints remain inside their
fences; step 31 and the subsequent explicit detailed-placement step 33 each
report **zero placement violations**. This is a legal composed placement, not
independently hardened component outlines or routed fit. It differs from f in
the CPU RTL source snapshot as well as the physical plan, as recorded in the
manifests; it is not a one-variable comparison.

### Actual CTS helper growth and second shared expansion

Run g stopped before CTS legalization because four generated `clkloadN` inverters
were not classified as helpers. The live ODB confirms clock-only inputs and
unconnected outputs. The narrow classifier correction checks those pins; it does
not allow arbitrary unowned inverters or omit their area. That ODB has **420 new
clock helpers / 11,269.2384 µm²**, bringing shared to **131,338.9728 µm²**. At g's
151,097.7888 µm² row capacity this is **86.92%**, rejected by the unchanged guard.
The intermediate CTS views are **not an accepted or legal CTS result**.

The h/l shared rectangle moved its west edge another 6 µm, to
**(410,30)–(650,680) µm**, keeping **10 µm** to the unchanged west peripheral fences.
Its actual counted rows are **154,820.9376 µm²**, projecting **84.8328%** occupancy
for g's CTS cells and just **258.8242 µm²** below 85%. The narrower-west-gap
candidate at x=408 would give 1,577.4394 µm² headroom but was not selected. All
independent footprints, U channels, corridor and SRAM halo remain unchanged.
This small projected margin does not establish room for later timing repair.
The detached measurement and fresh run h are in [RESULTS.md](RESULTS.md).

### Accepted run-h CTS: measured cells and occupied bounds

Run h finished through CTS with an accepted step-34 state, fresh zero placement
violations and the production outline checks passing. The separate read-only
`target/physical-audit/shared-budget/audit-h.log` repeats the geometry/legality
checks and measures the accepted ODB, not g's intermediate failed views:

| Group | Cells (µm²) | Usable rows (µm²) | Ratio | Actual occupied bounds (µm) |
| --- | ---: | ---: | ---: | --- |
| T0 | 15,142.9824 | 74,437.5744 | 20.34% | (690.72,393.12)–(855.84,548.10) |
| T1 | 14,076.1152 | 74,305.1232 | 18.94% | (1000.80,393.12)–(1143.36,559.44) |
| T2 | 14,076.1152 | 74,305.1232 | 18.94% | (1000.80,128.52)–(1127.04,317.52) |
| T3 | 14,076.1152 | 74,437.5744 | 18.91% | (690.72,124.74)–(818.40,317.52) |
| Shared | 131,204.7072 | 154,820.9376 | **84.7461%** | (410.88,30.24)–(649.44,676.62) |
| eFPGA/client | 37,926.4032 | 101,987.4240 | 37.19% | (108.96,393.12)–(399.36,669.06) |
| SRAM support | 11,220.2496 | 85,632.4224 | 13.10% | (194.88,64.26)–(399.36,336.42) |
| eTPU | 49,074.0768 | 240,651.1296 | 20.39% | (1310.88,41.58)–(1475.52,548.10) |

These bounds contain placed cells only; they do not replace the fences, reserve
routing, or establish independently hardened component footprints. The SRAM is
separate from its support row: still one **15,240.448 µm²** macro at (60.48,80.64),
`R0`. The audit observes `VDD!` and `VDDARRAY!` on VPWR and `VSS!` on VGND.

Total accepted standard-cell area is **286,796.7648 µm²**; including SRAM it is
**302,037.2128 µm²**. Shared grows by **11,229.3216 µm²** from h's legal pre-CTS
placement. All helpers remain counted; shared contains **3,536 helper cells /
33,902.0640 µm²**. The remaining budget below 85% is **393.08976 µm²**, too small
to assume post-CTS timing repair fits. Run i's post-CTS continuation stopped on an unrecognized `hold4437`
`sg13cmos5l_dlygate4sd3_1` **before** capacity or legalization. Its +13.8% total
hold-repair area log is not a shared-area measurement. There is no accepted
post-repair ODB or timing result. These results do not qualify routed fit,
timing closure, post-CTS metal connectivity, IR/EM, DRC, LVS or TT pins.

### Actual post-CTS repair exceeds the rectangular envelope

Replay j captures the unlegalized post-repair DB before i's inventory rejection.
After the narrow delay-helper correction, the **real production capacity gate**
rejects it at **174,724.9056 / 154,820.9376 µm² = 112.8561% shared occupancy**.
`target/physical-audit/shared-budget/measure-delay.log` records the measurement;
`delay-capacity-evidence.json` preserves hashes and container outcomes. The
measurement job exited 0 only because it explicitly caught the expected gate
failure; it did not accept or legalize this placement.

Shared growth from h is **43,520.1984 µm²**. Its **2,571** newly recognized IHP
`dlygate4sd3_1` hold buffers alone occupy **41,983.4016 µm²**. They are charged to
shared by the existing top-level-helper rule, not omitted or scattered into
other blocks to evade the guard. Total diagnostic standard-cell area is
**330,737.904 µm²**, or **345,978.352 µm²** including the unchanged SRAM. These
are raw repaired cell areas, **not accepted post-CTS footprints**.

| Group after repair | Standard-cell area (µm²), not legalized |
| --- | ---: |
| T0 | 15,277.2480 |
| T1 | 14,208.5664 |
| T2 | 14,157.7632 |
| T3 | 14,110.5888 |
| Shared | 174,724.9056 |
| eFPGA/client | 37,931.8464 |
| SRAM support | 11,220.2496 |
| eTPU | 49,106.7360 |

The largest full-height strip, `(400,24)–(650,686.64)`, has only
**164,166.9120 µm²** of counted rows. It would be **106.4313%** full and short
**35,183.0304 µm²** at 85%, even after eliminating the entire west gap. The
h/k strip is short **43,127.10864 µm²** at 85%. Expanding only into its adjacent
unused margins cannot solve that measured blocker. This historical bound holds
the old tiny-pair footprints and all-shared helper accounting fixed; it does not
bound the later connectivity-aware ownership or the current west-tiny rebalance.

Detached run k used the corrected classifier and the accepted pre-repair
state with unchanged geometry and gates. It exited **1**, not OOM, at
**12:18:06.962495487 UTC**, confirming the same **112.8561%** capacity rejection
before detailed placement. There is no accepted continuation state or saved
ODB; [RESULTS.md](RESULTS.md#fresh-configuration-and-detached-confirmation-k)
gives the completed log, exact run path and hashed final evidence. No accepted
repair or new PDN result is claimed. The raw delay pins have not yet reached stock global connection, so
this diagnostic database also establishes no post-repair power safety result.

### Hold-repair cost: timing demand and ownership are distinct

Fresh three-corner STA of h finds **2,263 fast / 84 typical / 22 slow**
negative hold endpoints; all reported paths below the 0.1 ns repair target
are internal. The generic SDC's blanket **0.25 ns hold uncertainty** drives
most broad standard-cell demand: arithmetically adding it back leaves only
9 / 9 / 14 negative paths, all at the SRAM. This is a sensitivity check,
**not an approved constraint change or an area prediction**. The worst typical
SRAM address path still has −0.13452 ns slack without that uncertainty term,
due to the real library requirement and macro-versus-register clock timing.
The actual repair also targets an additional 0.1 ns hold margin.

Read-only connectivity tracing assigns only **1,126 / 18,387.1296 µm²** of
the 2,571 delay cells exclusively to shared sinks; the others serve peripherals,
tiny CPUs or mixed sink regions. All upstream drivers are internal.
Even optimistically removing all **1,445** other delays from shared's charge
leaves **151,128.6336 µm²**, above the h/k 85% allowance by
**19,530.83664 µm²**. Sink-aware ownership may avoid artificial concentration,
but alone cannot make this unchanged shared strip fit, and would not remove
any cell area. The first non-helper sink is not necessarily the STA endpoint.

[The hold investigation](RESULTS.md#hold-repair-root-cause-investigation-read-only)
records the expanded paths, clock/library/SDC provenance, helper-region table,
and positive external min-path checks. That investigation changed no repair
margin, clock uncertainty, helper assignment or footprint.

### Historical connectivity-aware helper accounting (h/l geometry)

The ownership change affected only electrically verified, exclusively
single-region clock branches/dummy loads and supported hold delays. Ordinary
signal buffers retain their hierarchy/default ownership. Every cell still
contributes its full master area; cross-region branches stay shared. No timing
constraint, region boundary, SRAM halo, corridor or power hookup changed.

The real OpenDB probe uses retained databases without legalization or saving
modified views (`target/physical-audit/helper-ownership/probe-{h34,j}.log`):

| Retained database | Clock helpers moved out of shared | Hold helpers moved out of shared | Shared after reassignment (µm²) | Above 85% allowance (µm²) |
| --- | ---: | ---: | ---: | ---: |
| h accepted CTS | 178 / 4,604.9472 µm² | 0 | 126,599.7600 | Below by 4,998.03696 |
| j raw post-repair | 178 / 4,604.9472 µm² | 1,430 / 23,351.3280 µm² | 146,768.6304 | **15,170.83344** |

This narrower change intentionally leaves ordinary data helpers in shared.
The unchanged production capacity check rejects j at **94.7989546%**. The
probe's exit 0 means it observed the expected rejection, not successful repair.
All **18,939 h / 21,610 j instances** are assigned; no area vanished. Reassigning
h in memory does not legalize its old central clock cells in their new fences,
and j remains the same unaccepted, pre-global-connection capture.

A separate frozen replay l from h's accepted **pre-CTS** placement, not its old
clocked database, has accepted legal CTS with the same **126,599.7600 µm²** shared
area and **zero fresh placement violations**. Its full outline audit passes;
total legalization displacement is **58,605.5 µm** versus h's 156,192.7 µm.
This is actual placement evidence, distinct from the in-memory probes above.

The detached replay finished **2026-12-14 12:42:42.631951179 UTC**, exit **1**,
not OOM-killed. After **95** setup buffers / **258** upsizes and **2,647** hold
buffers, ownership validation completed but shared capacity failed **before
post-repair legalization**:

| l shared accounting | µm² |
| --- | ---: |
| Unchanged usable rows | 154,820.9376 |
| Unchanged 85% allowance | 131,597.79696 |
| Accepted CTS cell area | 126,599.7600 |
| Rejected post-repair cell area | 146,677.9104 |
| Growth from accepted CTS | 20,078.1504 |
| Excess above allowance | **15,080.11344** |

The repaired area is derived from the full-precision rejection ratio
`0.9474035790880005` × unchanged row area, rounded to 0.0001 µm²; the log prints
146,677.910 µm². Occupancy is **94.7404%**. This is **90.72 µm² below** j's
reclassified shared area despite **76 more** logged hold buffers. The later l3
diagnostic captured a raw repaired ODB and confirmed this area, without accepting
or legalizing it; its per-master/destination census is summarized in RESULTS.md.
The pre-legalization hold console reports are not accepted timing; setup also
retains `RSZ-0062` and a `zero_hi_out` violation.

Only l's CTS and following typical STA states are accepted; no step03 output
state/ODB or step04/final STA was produced. Ownership improved CTS locality but
did not solve shared repair capacity. [RESULTS.md](RESULTS.md#connectivity-aware-helper-ownership),
`accepted-cts-evidence.json`, `final-l2-evidence.json` and `final-l2-inspect.json`
under `target/physical-audit/helper-ownership/` preserve the exact snapshot,
reports and completed rejection. PDN zeros are inherited from h, not fresh
post-CTS or post-repair supply proof. Neither the accounting probes nor l's
failed repair establish accepted post-repair placement or power safety.

### Historical shared-row envelope with the old tiny footprints

Two detached OpenROAD jobs load h's **accepted** CTS ODB, pass the production
outline audit, and count whole row sites for candidate rectangles. They do not
move cells, change the plan or claim candidate legalization. The common
numerator is h's **131,204.7072 µm²**, not i's unmeasured post-repair shared area.
Evidence: `target/physical-audit/shared-budget/measure-spare.{tcl,log}` and
`measure-envelope.{tcl,log}`; both containers exited 0.

| Candidate shared bounds (µm) | Actual rows (µm²) | 85% cell limit (µm²) | Headroom from h (µm²) |
| --- | ---: | ---: | ---: |
| h/l `(410,30)–(650,680)` | 154,820.9376 | 131,597.79696 | 393.08976 |
| `(410,26)–(650,684)` | 156,631.7088 | 133,136.95248 | 1,932.24528 |
| `(410,24)–(650,686.64)` | 157,537.0944 | 133,906.53024 | 2,701.82304 |
| `(408,24)–(650,686.64)` | 159,115.6224 | 135,248.27904 | 4,043.57184 |
| `(406,24)–(650,686)` | 160,378.4448 | 136,321.67808 | 5,116.97088 |
| `(400,24)–(650,686.64)` | 164,166.9120 | 139,541.87520 | 8,337.16800 |

The last row is a **geometric upper bound**, touching the west peripheral
fences and removing the west gap completely; it is not selected or demonstrated
routing-safe. The rebalance retains the 10 µm west gap instead and changes the
west tiny-pair widths; this old envelope is not a bound on that new geometry.
Extending the vertical bounds from 686 to 686.64 did not add a whole row at these
coordinates. No peripheral footprint, corridor, channel width, halo or 85% guard
is reduced by the rebalance.

## ULPI area implications that are actually supported

The live fabric is four LUT4s with **four datapath flops**, plus a 176-bit active configuration
and 176-bit configuration shift chain. The configuration storage is not a receive FIFO.
`tb_efpga_capacity.sv` exercises the actual module and demonstrates eight combinational
routes but only four independent registered data bits. There is no measured area for a
ULPI controller, byte FIFO, CDC, bus output-enable logic or enlarged eFPGA; none is included
in the table above. The 128-byte SRAM would hold only 2.13 µs of a 60 MB/s incoming stream
without draining, and the existing serial client is much slower than that stream (see
[the measured functional witnesses and bandwidth bounds](RESULTS.md#ulpi-findings--actual-four-lut-implementation)).
Raw TT pin count can accommodate a basic ULPI bus, but the current loader pin map cannot
implement it as-is. The current cascade-capable logical top and a physically legal TT
pin map are different integration levels. The available evidence does not justify an
area or timing feasibility claim for simultaneous ULPI, CPU, eTPU and edge cascading.

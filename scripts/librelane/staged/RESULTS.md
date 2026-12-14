# Physical audit — 2026-12-14

## Latest diagnostic: geometric recovery is not placement acceptance

The separately built **q3 baseline / q4 patched** OpenROAD comparison completed on the frozen m
post-repair input. One added `groupAssignCellRegions()` call after negotiation grid initialization
lets the diagnostic tool converge geometrically: `check_placement` and all eight production
outline/capacity checks pass. Shared occupancy is **68.96%**, below the unchanged **85%** ceiling.
The rebuilt baseline still fails with three overlap pairs and three padding failures (`DPL-0033`).

**Both results are rejected.** The unchanged guard compares against the original raw pre-DPL ODB,
not the legalizer's snapped internal origins. Four helpers exceed the **500 µm** horizontal limit:

| Instance | Owner | Raw x (µm) | Patched x (µm) | Absolute displacement (µm) | Minimum continuous move into owner (µm) |
| --- | --- | ---: | ---: | ---: | ---: |
| `rebuffer4469` | shared | 1368.000 | 733.440 | 634.560 | 634.240 |
| `rebuffer4470` | shared | 1368.000 | 737.760 | 630.240 | 629.920 |
| `hold6752` | eTPU | 809.540 | 1310.880 | 501.340 | 500.460 |
| `hold6802` | eTPU | 811.220 | 1317.120 | 505.900 | 498.780 |

The first three cannot reach their current owner fences within the guard even before row/site,
occupancy and blockage constraints. The next investigation is the timing-repair insertion and
ownership handoff **before creating a new frozen pre-DPL input**. Moving these frozen helpers or
rebasing the displacement reference would hide the failure. No new helper classification is proven.

Evidence is retained in `target/physical-audit/legalizer-build-m-q/`, including `FINDINGS.md`,
separate build/replay logs, raw databases and hashes. Both builds use OpenROAD commit
`c4d317e4fa2398b9880920a1411c20258a2175a9` with identical dependencies; only q4 adds the region
initialization correction. The raw input SHA-256 is
`9b9abd1f94b2aae230146d645698bbef5c5a885b63f52e9b9685909086a812b0`;
the q4 output is `26b66f7acabe2eef35387c871812c8c5721d7dc235fcf0a9fbb4fca23e5c193a`.
The two replays preserve **21,588 instances**, owners, fences, die/rows/blockages, fixed objects,
U geometry, SRAM access, SDC and `-max_displacement {500 100}`. Production tools are unchanged.

The detached builds and replays completed without OOM under explicit CPU/memory limits and no
container timeout. No candidate supply/PSM or STA run followed the rejections. Inherited CTS PDN
metrics are not fresh candidate evidence. This comparison establishes neither timing closure nor
routing, LVS or signoff, and uses frozen m sources rather than later repository RTL.

## Geometry rebalance m — fixed die and unchanged guards

The current `plan.json:physical_target` expands shared from
`(410,30)–(650,680)` to **`(410,30)–(740,680)` µm**. T0/T3 start at x=780
instead of 690, retaining their separate paired-nibble ownership and U order;
T1/T2 and the independent eFPGA/eTPU/SRAM footprints do not change. The adjacent
vertical channel moves east, and the horizontal channel begins at x=780;
channel widths remain **40/70/40 µm**. The die remains **1724.16 × 710.64 µm**,
with the **24 µm** perimeter, **10 µm** west gap, SRAM origin/halo, both SRAM
supply hookups and **20 µm** PDN horizontal pitch unchanged.

This changes geometry only: the committed connectivity classifier, RTL, SDC,
**85%** regional cap, **10.4 ns** clock, **0.25 ns** hold uncertainty and **0.1 ns**
hold-repair margin are unchanged. No false path or instruction-memory exception
was added. Retained l3 evidence, not a rerun of that diagnosis, supplies the
**146,677.9104 µm²** shared repair numerator.

### Frozen experiment and row-budget preflight

All four configs were generated under
`target/physical-brick-rebalance-20261214/{standalone,low-end,high-end,middle}/`.
The row-only check first loaded retained l3 `repaired-before-capacity.odb` and
called the production capacity counter with the new rectangles. It passed all
eight regions: shared **212,840.0064 µm²** usable rows, **68.9146%** occupancy,
**34,236.09504 µm²** below its **180,914.00544 µm²** allowance. T0/T3 measure
**34.9553% / 32.9169%**. `AREA.md` gives the complete table. No cells were moved
or legalized by this check; it is not PDN, placement or timing evidence.

The subsequent fresh geometry flow consumes h's accepted **step12 pre-floorplan**
state, not an old placed/clocked ODB. It requests `OpenROAD.Floorplan` through
`OpenROAD.STAMidPNR-2`, with all production hooks and gates active. It reuses h's
frozen synthesized RTL so that changed live RTL cannot confound the geometry
comparison. The initial state has **no PDN metrics**; subsequent PDN results are
fresh, unlike l/l3's inherited h counters.

Evidence root: **`target/physical-audit/rebalance-m/`**.

- `preflight.json` verifies all four live/generated and frozen source manifests;
  the only source-manifest difference from l is `scripts/librelane/staged/plan.json`.
- `snapshot-manifest.json` hashes **1,544** immutable files, including the source,
  PDK, generated wrappers and every referenced h input view. SHA-256:
  `3f49a89b1610727e5628f7779c3a75bcf6277526eec7aec0fbc25f412baac5e8`.
  The copied PDK is a materialized directory; its contents, not a presumed
  symlink target, were checked against the pinned input manifest.
- h step12 state SHA-256:
  `abeb5056ca0f0827b67f00a61209330fa5d474b86ac43886d93fa869e52148c5`.
  Synthesized netlist SHA-256:
  `d20434a581435aac1168d4082c9946f8b5d8073deabe41d4386da8f6edd25e3b`.
- Middle config SHA-256, unchanged from h:
  `68b9d67a8a6a8a82a681c930a76ee80143102b889cb2d81e9b195c3a9e2b4fde`.
  Copied production hook SHA-256:
  `f5fd2668b0986c8668cf7ad488c4293084f0cefba5c6e93acb506a9f4fb1a050`.
  New serialized plan SHA-256:
  `d5aea204927d8316bc5d9ef19a31b3cb93f7cb4cd95c0f4d24b470d219b949ef`.
- PDK pin: `e73adb4045731ddec21634146d536380057f6a26`; LibreLane
  **3.1.0.dev8**, OpenROAD **26Q4**. All four real flow schemas loaded.
- Immutable **local image ID**:
  `sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`.
  This is not a claimed upstream registry digest. `launch.json` records the exact
  detached argv: network disabled, **4 CPUs / 8 GiB**, UID:GID 1001:1002,
  read-only source snapshot, separate writable run/evidence, no container timeout.
- Container: `physical-rebalance-20261214-m`, ID
  `5d89f9edb8d63ab1f5688eb1978afe95b7ba35e2d82f7c4f2ab0b5465e9ec323`.
  Persistent logs: `row-budget.log`, `row-budget.tsv`, **`run-m.log`**.
  Flow output: `target/physical-brick-rebalance-20261214/middle/runs/u-middle-20261214-m/`.
  h/l/k outputs are preserved separately.

### Completed m: capacity passes; post-repair legalization fails

The container exited **1**, **not OOM**, at **18:52:06.552580261 UTC**
(started 18:48:37.503686620 UTC). `final-inspect.json` and
`final-evidence.json` retain the outcome, **173 artifact hashes**, all accepted
state metrics and the final capacity log values. All **1,544** frozen files
reverified unchanged; all four live source/generated manifests still matched
at the recorded observation. This does not qualify later RTL changes.

| Stage | Actual result |
| --- | --- |
| 08 GeneratePDN | Accepted; fresh aggregate/VPWR/VGND connectivity counts **0/0/0**. Both grid reports are empty. Twenty lower-edge VGND `PDN-0110` warnings remain. |
| 17 PowerGridViolations | Accepted. These are m's fresh PDN results, not inherited h/l counters. |
| 19 Post-GPL repair and 21 detailed placement | Accepted; fresh placement violations **0**, production ownership/outline/capacity checks pass. Shared after post-GPL repair: **120,098.765 µm²**, **56.43%**. |
| 22 CTS | Accepted; **18,952 instances**, fresh placement violations **0**, all eight regional checks pass. Shared **126,626.9760 / 212,840.0064 µm² = 59.4939730%**. |
| 23 Mid-PnR STA | Accepted report generation, **not timing closure**. Fresh typical-corner setup WS **−0.000924594 ns**, hold WS **−0.120523 ns**; 1 setup / 56 hold violating endpoints. |
| 24 Post-CTS repair | All eight capacity checks pass after setup/hold insertion. Shared **146,774.074 µm²**, printed utilization **0.6896**, approximately **34,139.931 µm² below 85%**. Then **`DPL-0017`** rejects legalization. |
| 25 Mid-PnR STA | **Not reached.** No accepted repaired state or repaired ODB exists. |

The exact new error is:

```text
[DPL-0017] cannot place instance cpu.u_core.g_nib\[4\].u_nib._776_.
```

It occurs in the stock diamond detailed placer, after the production
`physical::repair` membership/capacity check, with the unchanged
`-max_displacement {500 100}` settings (printed search **±1041 sites / ±26 rows**).
T2 is **unchanged geometry**, and its repaired cells occupy only **21.38%** of
its counted rows. This is a **legalization failure**, not another 85% rejection;
it does not by itself identify displacement, local congestion or a fence/placer
interaction as the root cause. The failed step has no saved raw ODB from which
to prove one of those possibilities. No footprint, displacement setting or gate
was adjusted to conceal the failure.

Before that rejection, setup repair removed **7** buffers, inserted **118**,
resized **234** instances and swapped **69** pins. It warned `RSZ-0062` and still
reported approximately **−0.681 ns** setup WNS at `zero_hi_out`. Hold repair
inserted **2,525** delay cells and reported **+0.100 ns** worst slack at its last
in-memory iteration. These optimizer values precede failed legalization and
are **not accepted post-repair timing**. The fresh typical STA belongs to step23;
pre-placement and other inherited state metrics must not be presented as fresh
post-CTS analysis. [AREA.md](AREA.md#measured-rebalance-m-legal-cts-and-rejected-repair)
gives the full regional areas.

Accepted CTS state SHA-256:
`4265aa0c4feb806b8c496b8391c5c30623803d3a0c48a56fa9e2cfbcdb65b266`.
Accepted CTS ODB:
`cb1c5ec0174a6e88d87c19dad2f3473516417ceacbaf492db629f4393a451d2c`.
Step24 rejection log:
`51028eaa7f9e3be014157043efe44f5ddc83cf0363a4262ee5175e45c7c03dc3`.

The next justified experiment is a **target-only observer replay of m step24**
from accepted CTS: capture the repaired database immediately before stock DPL,
without changing membership, capacity checks, timing or the failing invocation.
Measure the failed cell's master/bbox, assigned fence, initial position, allowed
rows/sites and nearby resized/inserted cells; then compare legalizer-only runs
on that *same* capture. That can distinguish a displacement/search issue from
local placement/fence behavior. Another region expansion is not supported by
the present low T2 utilization. Any legalized candidate must still pass the full
outline, 85%, power and fresh STA checks; false paths are not a remedy.

### Accepted CTS: fresh power and three-corner timing audit

The separate read-only audit **m2** completed with **exit 0, not OOM**, at
**18:53:19.198336371 UTC**, after starting at 18:52:44.085515359 UTC. Container
`physical-rebalance-audit-20261214-m2`, ID
`acde30c4eb44a956fb0fea672789cab8d96bce45e6ddbbd7bc12566c86d85a08`, used the same
immutable local image with **2 CPUs / 8 GiB**, network disabled, detached and
without a container timeout. The frozen snapshot and m run were mounted
read-only. `audit-launch-v2.json` records its exact command; the input accepted
CTS ODB/state hashes above are unchanged.

`audit-accepted-v2.log` records the production ownership/outline/capacity audit,
`check_placement`, and all **37,905 supply ITerms** connected to their expected
nets. Exactly one SRAM has **VDD! and VDDARRAY! → VPWR, VSS! → VGND**. Fresh
standalone PSM checks report **all shapes connected on both VPWR and VGND**.
These are new accepted-CTS connectivity checks, distinct from m's fresh step08
PDN counters and the copies of those counters inherited by later m states.
They do **not** prove connectivity after the rejected repair, for which no ODB
exists, or erase the twenty PDN-generation warnings.

The first observer attempt, preserved in `audit-accepted.log` and
`audit-v1-{inspect,evidence}.json`, exited 1 after VPWR PSM succeeded: it tried
to open an error report that successful standalone PSM does not create.
It did not reach VGND or STA. V2 corrects only this target-side observer
assumption, rejects stale/nonempty error files, and changes no production gate.

Three public `OpenROAD.STAMidPNR` invocations then read the **same accepted
step22 state**, one per configured corner. Their logs explicitly load the
respective libraries, use **placement-estimated parasitics**, and their
`resolved.sdc` retains the **10.4 ns clock**, **0.25 ns uncertainty** and
`set_propagated_clock`; detailed paths include clock insertion delays. These
are fresh report values, not the unrelated corner metrics inherited in state
JSON, and are **not routed timing**:

| Corner | Setup WS (ns) | Setup violating endpoints | Hold WS (ns) | Hold violating endpoints | Setup register-to-register WS (ns) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `nom_fast_1p32V_m40C` | +2.81558 | 0 | −0.166903 | 2,265 | +5.83775 |
| `nom_slow_1p08V_125C` | **−4.77992** | 60 | −0.0488662 | 4 | **−2.70928** |
| `nom_typ_1p20V_25C` | −0.000924594 | 1 | −0.120523 | 56 | +2.95537 |

The slow corner has **56 register-to-register setup violations**, so the setup
problem is not confined to an external output budget. Maximum-slew violation
counts are **0 / 3 / 2** (fast/slow/typical); maximum-capacitance and fanout counts
are zero. The worst setup endpoint remains `zero_hi_out`; the worst fast hold
path is `cpu_memory._563_/Q` to SRAM `A_ADDR[1]`, with **0.276635 ns** library
hold in addition to uncertainty. Capacity success is therefore not timing
closure, and neither a false path nor a reduced hold margin is justified.

Evidence under `target/physical-audit/rebalance-m/`:

- `accepted-v2-area.tsv`: exact accepted-CTS region census and occupied bounds.
- `cts-sta-all.log` and `cts-sta-<corner>/`: fresh `or_metrics_out.json`,
  `max.rpt`, `min.rpt`, `resolved.sdc`, logs and accepted report-generation states.
- `audit-v2-final-inspect.json` and `audit-v2-final-evidence.json`: final outcome,
  **86 artifact hashes**, all **1,544** frozen files reverified unchanged, and all
  four live/generated manifests matching at **18:53:37.258839 UTC**. This remains
  evidence for the frozen h RTL snapshot, not subsequent source changes.
  Final audit receipt SHA-256:
  `0ddf6e04356a87a81d13e9c258046574b858c46145f891ce82a4df32a2e81e41`.

No accepted post-repair state, routed design, IR/EM, DRC, LVS, Tiny Tapeout pin
qualification or signoff result exists.

### Rebalance regression checks

`validation-final.log` and the final `validation-confirmation.log` record
**53 passing targeted Python tests**, clean
`py_compile`, Ruff format/check and strict mypy for both physical Python modules.
Full staged discovery (`-p '*test*.py'`) ran **129 tests: 116 pass, 13 optional-tool
skips** in `staged-all-tests.log`. The tests execute **158 static Tcl checks × four
variants**; `tcl.log` separately
records the same **158 × four** through `tclsh`. New checks reject the obsolete
west-channel/tiny boundary when combined with expanded shared, and verify all
preserved channel widths. Existing exact-85%-accept/86%-reject, ambiguous or
cyclic helper topology, PDN freshness and before/after placement/CTS checks remain.
Static fixtures are not physical run evidence.

## Connectivity-aware helper ownership

This section records historical h/l geometry, before rebalance m.
Baseline: committed `d537452`. The only flow behavior change is ownership of
hierarchy-unowned, electrically verified helpers. `physical::db_assignment` is
used by floorplan application, repair and outline auditing:

- Clock buffers follow all real downstream sinks through transparent branches.
  A uniquely local branch belongs to that region; mixed-region branches remain
  shared. Dummy loads are not real sinks, but follow their own driving subnet.
  Both buffer- and inverter-based `clkloadN` cells require one clock input and
  a disconnected output; naming alone never permits reassignment.
- Only the existing three supported `holdN` delay masters can follow a uniquely
  local destination through transparent buffers. Ordinary data buffers may be
  traversed but never reassigned. Explicit RTL hierarchy remains authoritative.
- Upstream sources and downstream destinations must be connected and
  unambiguous. Multiple drivers, direction ambiguity, helper loops, changed
  net types and missing real endpoints fail before group mutation. Verified
  helpers may transfer only between known physical groups. All instances still
  count, and every original capacity, PDN, placement and CTS gate remains.

No geometry, SDC, RTL, supply hookup, uncertainty, repair margin or 85% capacity
limit changed. In particular, no instruction-memory exception or false path
was introduced.

### Real retained-database checks

`target/physical-audit/helper-ownership/` contains the evidence. The initial
`probe.tcl` successfully audited/repaired h's **18,520-instance pre-CTS** state,
then hit OpenROAD `ORD-0047`: this runtime cannot read a second database into
an already-populated process. The corrected `probe-single.tcl` runs one database
per process. Container `physical-helper-probe-20261214-b` exited **0**, not OOM.
`probe-h34.log`, `probe-j.log` and `accounting-evidence.json` record:

| In-memory accounting only | h accepted CTS | j raw repair capture |
| --- | ---: | ---: |
| Instances assigned, none omitted | 18,939 | 21,610 |
| Clock helpers moved out of shared, including loads | 178 / 4,604.9472 µm² | 178 / 4,604.9472 µm² |
| Hold helpers moved out of shared | 0 | 1,430 / 23,351.3280 µm² |
| Shared cell area after reassignment | 126,599.7600 µm² | 146,768.6304 µm² |
| Shared usable rows, unchanged | 154,820.9376 µm² | 154,820.9376 µm² |
| Shared utilization | 81.7717% | **94.7990%** |
| Result of unchanged capacity gate | pass | **fail** |

The j rejection is `physical: overfull shared: 0.9479895463441503`, still
**15,170.83344 µm² above the 85% allowance**. It is not the broader earlier
projection that also moved ordinary data buffers. Group removal/addition was
exercised against real OpenDB. No modified database was saved by these probes:
h's old centrally placed helpers are not legalized under their new ownership;
j remains unaccepted and lacks newly inserted supply connections before the
stock global-connection stage. Probe exit 0 means the expected rejection was
observed, not successful P&R.

### Frozen replay from accepted h placement

Replay l started at **h step 33**, not the already-clocked h step 34:

- Accepted input state SHA-256:
  `48878e3a7122277a60f40f0dfa7f6eaaab2e943cf093c4c0ddfa55d1ec221747`.
- Separate output: `target/physical-brick-helper-20261214/middle/runs/u-middle-20261214-l/`.
  All four variants have generated configs; all four manifests and real flow
  schemas passed before launching CTS. h/k outputs are untouched.
- Config SHA-256, **identical to h**:
  `68b9d67a8a6a8a82a681c930a76ee80143102b889cb2d81e9b195c3a9e2b4fde`.
  New hook SHA-256:
  `f5fd2668b0986c8668cf7ad488c4293084f0cefba5c6e93acb506a9f4fb1a050`.
- `snapshot/` freezes **747 input/artifact files**, including RTL, PDK views,
  Python flow implementation, generated wrappers and every referenced h input
  view. It is mounted at the original project path **read-only**; only the
  separate run/evidence directories are writable. `snapshot-manifest.json`
  SHA-256 is `04998372c4f6c2514858790a5ddcc263e1a13e9f5db897d5d06694d4b215cee6`.
  Its source manifest differs from h only in `physical.tcl`. This characterizes
  that frozen RTL snapshot, not concurrent or future repository RTL edits.
- Immutable local image:
  `sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`;
  detached, network disabled, 4 CPUs/8 GiB, **no container timeout**. Exact argv:
  `launch-l2.json`; container `physical-helper-replay-20261214-l2`;
  persistent log `replay-l2.log`. Startup failures before any flow step are
  retained in `prestart-l-inspect.json` (missing read-only mountpoint) and
  `replay-l.log` (Python import path); `l2` supplies the frozen root via
  `PYTHONPATH`. Neither failure produced a physical result.
- Aggregate/VPWR/VGND PDN zeros are inherited from h's accepted state and checked
  before CTS. This replay does not rerun PDN and is not fresh power-connectivity
  evidence. It retains the pre-CTS placement/outline gate, helper repair before
  legalization, and post-CTS fresh placement/outline/capacity gates.

Replay **l has accepted legal CTS** (`01-openroad-cts/state_out.json`) and its
following typical-corner STA (`02-openroad-stamidpnr-1/state_out.json`), but
**post-CTS repair failed the unchanged shared-capacity gate**.
`accepted-cts-evidence.json` hashes the accepted CTS reports, database and state.
`final-l2-evidence.json` and `final-l2-inspect.json` record the completed outcome,
superseding the historical **12:41:23.944638 UTC** running snapshot in
`running-evidence.json` / `running-l2-inspect.json`. The final evidence capture
rechecked all **747** frozen hashes and all four live manifests; live source
inputs still matched the frozen inputs at that observation. This is not a claim
about later repository changes.

| CTS placement comparison | h | l |
| --- | ---: | ---: |
| Instances | 18,939 | 18,939 |
| Shared cell area (µm²) | 131,204.7072 | 126,599.7600 |
| Shared headroom below 85% (µm²) | 393.08976 | 4,998.03696 |
| Fresh placement violations | 0 | 0 |
| Total legalization displacement (µm) | 156,192.7 | 58,605.5 |
| Maximum legalization displacement (µm) | 1,082.33 | 1,016.30 |
| Legalizer HPWL increase | 7% | 1% |

Displacement is for **all moved cells**, not just clock helpers; HPWL is not
routed length. Fresh typical-corner pre-repair STA changes worst hold slack
from **−0.384520 ns to −0.354551 ns**, but total negative hold slack worsens
from **−6.36037 ns to −7.27705 ns**. Worst setup slack changes from
−0.399600 ns to −0.331191 ns. This does not demonstrate timing closure or
removal of hold-repair demand. `pre-repair-comparison.json` records the source
states; other corners inherited in those state files are not fresh STA evidence.
No post-repair fit, routed result, fresh PDN result or signoff is claimed.

### Completed l post-CTS repair: capacity rejection

Container `physical-helper-replay-20261214-l2` started at
**12:39:29.281318858 UTC** and finished at **12:42:42.631951179 UTC** on
2026-12-14, exit **1**, not OOM-killed. The persistent `replay-l2.log` and
`03-openroad-resizertimingpostcts/openroad-resizertimingpostcts.log` record:

- Setup repair found **82** violating endpoints, inserted **95** buffers and
  upsized **258** instances. It left **one** violating endpoint, `zero_hi_out`,
  with rounded WNS **−0.851 ns**, and emitted `RSZ-0062` (unable to repair all
  setup violations).
- Hold repair then found **2,294** violating endpoints and inserted **2,647**
  hold buffers. Its final console row reports WNS **+0.100 ns**, TNS **0.000 ns**
  and **+14.2%** area. These are **pre-legalization repair progress**, not accepted
  final timing closure or a measured per-region area breakdown.
- The `detailed_placement` wrapper called `physical::repair`; ownership validation
  completed, then `physical::capacity` rejected shared **before the underlying
  post-repair legalizer ran**:

  ```text
  PHYSICAL_CAPACITY shared cells_um2=146677.910 row_um2=154820.938 utilization=0.9474
  physical: overfull shared: 0.9474035790880005
  ```

| Shared capacity, unchanged geometry | µm² |
| --- | ---: |
| Usable rows | 154,820.9376 |
| 85% allowance | 131,597.79696 |
| l accepted CTS cell area | 126,599.7600 |
| l after repair, rejected | 146,677.9104 |
| Growth from l CTS | 20,078.1504 |
| Excess above 85% | **15,080.11344** |

The finer repaired area is **derived from the full-precision failure ratio ×
unchanged row area**, rounded to 0.0001 µm²; the log itself prints three decimals.
Occupancy is **94.7404%**. The tiny-region checks printed before shared passed;
the later eFPGA/SRAM/eTPU capacity checks were not reached in this invocation.
Compared with j's reclassified accounting, l has **76 more logged hold buffers**
but **90.72 µm² less shared area**. The completed l3 raw capture below establishes
l's actual per-master and destination-region distribution; it remains unaccepted.

Only steps **01 (CTS)** and **02 (typical STA)** have accepted states. Step03
saved **no output state or ODB**; step04/final STA was not reached. The raw
`or_metrics_out.json` error counter is zero, but the Tcl failure and container
exit 1 are decisive. Inherited aggregate/VPWR/VGND zeros are **not fresh PDN or
post-repair supply-connectivity proof**, including for the new repair cells.

The immediate blocker is counted shared repair area, not helper recognition or
an ownership-validation error. Local ownership improved legal CTS placement but
did not remove hold-repair demand or make shared fit. The remaining setup
violation is an additional timing blocker, not the cause of this capacity exit.

### Completed l3 raw capture and destination census

`target/physical-audit/helper-raw-l3/` retains the completed diagnostic from l's
accepted step02. Its observer wrote `repaired-before-capacity.odb` immediately
before the unchanged production hook rejected shared at **94.7404%**. The main
container exited **1**, not OOM-killed, at **12:48:06.527452146 UTC**; the separate
read-only probe exited **0** at **12:48:15.557266109 UTC**. Neither output is an
accepted post-repair state or legalized database. These retained results were
used directly for the geometry work; the l2/l3 diagnosis was not rerun.

`census-summary.json`, `capacity-summary.json`, `before-imem-summary.json`,
`negative-setup-helper-paths.json` and the retained timing reports establish:

- Shared's **146,677.9104 µm²** comprises functional logic **105,828.5088**,
  ordinary buffers **15,576.6240**, clock branches **6,217.9488**, dummy loads
  **406.4256**, and **1,142** hold cells / **18,648.4032 µm²**. All cells count.
- **1,024** shared hold cells / **16,721.5104 µm²** serve instruction-memory
  self-feedback, 128 per bank. All 1,024 fast pre-repair feedback paths are
  negative (worst **−0.055451 ns**); their typical slacks are positive but all
  remain below the unchanged +0.1 ns repair target. CRPR cancels the common
  clock contribution. This is real shared-local min-delay cost, not an external
  min-delay omission or evidence for a false path.
- Potentially local ordinary data buffers account for only **9,023.0112 µm²**;
  even reassigning all of that would leave **6,057.10224 µm²** of shared overflow.
  No such reassignment was implemented.
- The raw slow maximum-delay report's 30 worst paths include 19 negative
  endpoints, 18 traversing hold helpers. `zero_hi_out` is **−0.850550 ns** without
  a hold cell; a matrix endpoint is **−0.150700 ns**. `hold6980` is entirely
  eTPU-owned and adds **0.691501 ns** in that path. Area relief alone cannot
  establish setup closure.

The raw capture precedes stock supply reconnection: **2,741 cells / 5,482 supply
pins** are disconnected there. It is not power-safe. l inherited h's PDN zeros;
there is no fresh l3 PDN measurement. `provenance-final.json`, `final-inspect.json`
and `wrapper-verification.json` retain exact frozen-input, exit and observer
provenance. No timing/area constraint was relaxed.

### Regression evidence

**52 targeted Python tests pass**, including **156 static Tcl checks for each
of four variants**. Separate `tclsh /dev/stdin` executions also pass **156 × 4**.
The new `tb_physical_ownership.tcl` exercises production DB assignment/repair
through fake OpenDB objects: local/mixed branches, buffer/inverter dummy loads,
hold chains through data buffers, hierarchy authority, output ports, multiple
drivers, loops, missing sources/sinks, disconnected/extra pins, type mismatches,
name-only impersonation, forbidden functional/group moves and full accounting.
Existing exact 85% accept / 86% reject checks remain.

Full staged discovery: **128 tests / 115 pass / 13 optional-tool skips**.
Ruff format/check, strict mypy (`--explicit-package-bases`) and `py_compile`
pass for the unchanged physical Python modules. Logs under the evidence directory:
`tests-final.log`, `full-tests.log`, `tcl.log`, `format.log`, `lint.log`,
`types.log`, `compile.log`. These pre-replay logs were inspected during the final
Markdown/evidence-only reconciliation, not rerun. Static fixtures are not
placement or power evidence.

## Post-CTS delay cells: measured rectangular-capacity blocker

**Baseline `d537452` ended at h's legal CTS.** Run i's repair
failed on ownership, not capacity. Observational replay j captured the actual
repaired database; production confirmation k subsequently exited **1** at the
unchanged capacity gate, at **112.8561% shared occupancy**. No further strip expansion
is selected: even the full rectangular envelope cannot hold these cells.

### Actual delay-cell diagnosis and narrow fix

- Diagnostic container: `physical-delay-diagnostic-20261214-j`, ID
  `494a4092ba7a108994d4831f0fabf24db24a0cc5c4c62d9e18df45029d4cd3b1`.
- Started **12:12:57.052012564 UTC**, exited **1**, not OOM-killed, at
  **12:15:23.131183990 UTC**, reproducing i's original ownership rejection.
- `target/physical-audit/shared-budget/replay-delay.py` uses the real
  `OpenROAD.ResizerTimingPostCTS` step and the accepted pre-repair state.
  `capture-delay.tcl` observes `physical::repair` entry, before inventory.
- `repair-delay-j/openroad-resizertimingpostcts.log` records **2,571**
  `sg13cmos5l_dlygate4sd3_1` cells. The first, `hold4437`, is ungrouped; its
  input A is on `cpu_memory.sram_req_addr[4]` and output X is on `net4437`, both
  `SIGNAL` nets. The PDK Liberty/models define the three `dlygate4sd[123]_1`
  masters as non-inverting, one-input delay buffers (`X=A`). Model hashes and
  extracted definitions are in `delay-library-evidence.txt`.
- `j-repaired-before-inventory.odb` is a **diagnostic, unlegalized capture**, not
  an accepted output. Its inserted delay VDD/VSS pins are still unconnected
  before the stock view-writing/global-connection stage. This does **not**
  establish post-repair power connectivity; the original gate still stops.

`physical.tcl` now recognizes only top-level `hold[0-9]+` instances of those
three exact library masters, and checks one connected signal input, one
connected signal output, distinct nets, and no other signal-pin direction.
Malformed names, other masters, clock nets, disconnected or shorted signal
pins still fail. Recognized cells are assigned to **shared** under the existing
top-level-helper rule, counted in full, and subject to the original capacity,
outline and legalization gates. No functionality or timing constraint changed.

### Real OpenROAD capacity measurement after classification

Detached container `physical-delay-capacity-20261214`, ID
`86feb1f3e62ddd1b4ae4be7ed00a6481be6f533c548c366790082150a9cad093`, exited
**0** at **12:15:46.255172572 UTC**. `measure-delay.tcl` loads j's capture,
requires the saved zero-PDN evidence, validates every live delay cell through
`physical::db_inventory`, and calls the real `physical::repair`. It catches and
records the **expected production failure**, not a successful placement:

```text
physical: overfull shared: 1.12856121599925
```

The actual shared cell area is **174,724.9056 µm²**, up **43,520.1984 µm²**
from h. Of that, **41,983.4016 µm²** is the 2,571 inserted delay gates. Shared
contains 10,307 cells, including 6,207 helpers / 77,387.7888 µm². These are
measured database areas, not the earlier +13.8% total-repair log estimate.

| Shared rectangle (µm) | Actual row area (µm²) | Repaired occupancy | Shortfall below 85% (µm²) |
| --- | ---: | ---: | ---: |
| Current `(410,30)–(650,680)` | 154,820.9376 | **112.8561%** | **43,127.10864** |
| `(410,24)–(650,686.64)` | 157,537.0944 | 110.9103% | 40,818.37536 |
| `(408,24)–(650,686.64)` | 159,115.6224 | 109.8100% | 39,476.62656 |
| `(406,24)–(650,686.64)` | 160,378.4448 | 108.9454% | 38,403.22752 |
| Full strip `(400,24)–(650,686.64)` | 164,166.9120 | **106.4313%** | **35,183.03040** |

The last row removes the west gap entirely and is only an upper-bound
comparison. It still exceeds **100%**, never mind the unchanged **85%** guard.
Thus a larger **single rectangular shared strip** preserving every independent
footprint, U channel and the perimeter cannot fix this captured repair. This is
not a proof against every possible different floorplan or ownership strategy.
The current geometry, 10 µm west gap, 24 µm corridor, SRAM halo and PDN20 remain
unchanged. No candidate was legalized or routed, and no guard was relaxed.

Evidence is under `target/physical-audit/shared-budget/`: `measure-delay.log`,
`launch-delay-measure.txt`, `delay-measure-final-inspect.json`,
`j-final-inspect.json`, and `delay-capacity-evidence.json` (database/report hashes).

### Fresh configuration and detached confirmation k

All four variants were regenerated and hash-verified under
`target/physical-brick-delay-20261214/`, preserving all earlier outputs. The
real factory accepts all four schemas. Source comparison against h reports
**only `physical.tcl` changed**. `continue-delay.py` verifies this before loading
the accepted pre-repair state, SHA-256
`6f8b143ab1b4f758a0e8d477a30009e56a8d0e9d87f4428085756d2a3f87bbef`.

- Container: `physical-brick-postcts-20261214-k`, ID
  `51a6c4d70db45070775eb339742ca894533a41b37f86001ead0b44015569fda1`.
- Started **12:15:41.472362487 UTC**; finished **12:18:06.962495487 UTC**,
  exit **1**, not OOM-killed. Step `01-openroad-resizertimingpostcts` reports
  `physical: overfull shared: 1.12856121599925`. The wrapper stops at
  `physical::repair`, before detailed placement. There is **no accepted
  `state_out.json` and no saved ODB** in this continuation. The `RSZ-0062`
  setup warning remains; intermediate repair timing is not accepted closure.
- Run: `target/physical-brick-delay-20261214/middle/runs/u-middle-20261214-k/`.
- Persistent log: `target/physical-audit/shared-budget/middle-k.log`.
- Exact launch: `launch-k.txt`; final inspection: `k-final-inspect.json`.
  `k-final-evidence.json` records the exit, capacity error, empty accepted-state
  and ODB lists, and SHA-256 of every run file. Earlier running snapshots are
  historical only; `middle-k.log` is now the completed log.
- Same immutable image, network disabled, 4 CPUs/8 GiB, detached, **no container
  timeout**. It replays actual post-CTS timing repair with unchanged PDN,
  capacity and legalization gates; it does not rerun or remeasure PDN.

### Current regression evidence

**52 targeted tests pass**, including **118 Tcl checks for each of four
variants**. Separate `tclsh` runs also pass **118 × four**. The added negative
cases reject malformed delay names/masters, disconnected/shorted signal nets,
clock-net substitution, unexpected directions and missing signal pins.
Compilation, Ruff format/check, strict mypy and both Python editor diagnostics
pass. Full staged discovery: **128 tests, 115 pass, 13 optional-tool skips**.
Logs: `{tests,full-tests,format,lint,types,tcl}-delay.log` in the audit directory.
The final recheck also passes with the same counts and four verified manifests:
`{tests,full-tests,compile,format,lint,types,tcl}-final.log`. `git diff --check`
is clean; both physical Python files have no editor diagnostics.
No accepted post-CTS repair, routed fit, timing closure, new power-connectivity
result or signoff is claimed.

## Hold-repair root-cause investigation (read-only)

**The large repair is an internal min-delay/clock-budget problem under the
current constraints, compounded by charging every top-level helper to shared.
It is not evidence of a ULPI or other external-interface hold requirement.**
No SDC, repair margin, helper ownership, footprint or guard was changed for
this investigation.

### Fresh three-corner STA of accepted h

`target/physical-audit/hold-diagnosis/report-h.tcl` loads h's accepted
`34-openroad-cts/br_brick.odb`, k's saved timing environment and `resolved.sdc`,
the saved standard-cell/pad/SRAM Liberty selections, propagated clocks and
stock placement-estimated RC. It does not optimize, move cells or write views.
This is **fresh placement-based timing**, not inherited metrics or routed STA.
The fast standard-cell corner is −40 °C; its selected SRAM view is −55 °C.

| Corner | Endpoints with hold slack <0.1 ns | Negative endpoints | Worst hold (ns) | Sum of negative reported endpoint slacks (ns) |
| --- | ---: | ---: | ---: | ---: |
| Fast, 1.32 V, −40 °C | 2,294 | 2,263 | −0.34555 | −127.64966 |
| Typical, 1.20 V, 25 °C | 2,189 | 84 | −0.38452 | −6.36038 |
| Slow, 1.08 V, 125 °C | 25 | 22 | −0.48730 | −6.20353 |

Reports request one worst path per endpoint and up to 10,000 paths per group;
none reaches that cap. The last column is a sum of the rounded report values,
not an additional tool TNS metric. All reported near/violating min paths are
**internal → internal**, with no top-level input/output in that threshold.
The prior 84-violation typical-only report did not describe the multicorner
repair demand.

Explicit external min-path reports confirm positive worst slacks under the
**same generic SDC**, without changing any constraint:

| Corner | Worst path from a data input (ns) | Worst path to an output (ns) |
| --- | ---: | ---: |
| Fast | +1.53051 | +2.45437 |
| Typical | +1.38821 | +2.76629 |
| Slow | +1.14436 | +3.31904 |

The respective worst paths are `flag_z_hi_in` → `cpu.u_core._0997_` and
`cpu.u_core._0981_` → `trap_word[0]`. These results exclude external I/O as
the current hold-repair driver; they **do not validate** the assumed 2.08 ns
external delays against a board, PHY or adjacent brick.

The actual k resizer log runs setup repair first with **0.05 ns setup margin**,
then hold repair with **0.1 ns hold margin**, each allowing up to 50% inserted
buffers, without `-allow_setup_violations`. It starts with 94 setup endpoints,
inserts 101 setup buffers, retains `RSZ-0062`, then reports **2,294 hold
endpoints and 2,571 hold buffers**. These repair targets and intermediate
numbers are not accepted timing closure.

### Blanket hold uncertainty versus a real SRAM hold path

The saved SDC has a **10.4 ns** clock, blanket `set_clock_uncertainty 0.25`
(applying to both setup and hold), 0.95/1.05 early/late derates, and input/output
delay **2.08 ns without separate `-min`/`-max`**. Those are characterization
assumptions, not external device contracts or a 60 MHz ULPI constraint set.

As an arithmetic sensitivity check only, adding back the 0.25 ns uncertainty
penalty to each reported path leaves **9 fast / 9 typical / 14 slow** negative
paths, all at the SRAM. The worst non-SRAM hold slacks are **−0.14304 ns fast**,
**−0.06416 ns typical**, and **+0.07558 ns slow**. Thus the blanket uncertainty
accounts for most broad standard-cell hold demand in these reports. This is
**not a rerun with changed constraints**, does not establish a safe smaller
budget, and does not predict buffer count after a different repair.

The worst hold path in all three corners is real internal SRAM traffic:
`cpu_memory._566_` (`sram_req_addr[4]`) → `data_sram.u_macro/A_ADDR[4]`.
Its **typical** expanded path shows:

| Contribution | Time (ns) |
| --- | ---: |
| Launch clock at CPU-memory register | 0.58381 |
| Data arrival at SRAM address pin | 1.14751 |
| Capture clock at SRAM `A_CLK` | 0.85061 |
| Hold uncertainty | 0.25000 |
| SRAM Liberty hold requirement | 0.43142 |
| Data required time | 1.53203 |
| Hold slack | **−0.38452** |

Seven `delaybuf_*` stages appear on the macro clock branch. Capture is
**0.26680 ns later** than launch; even removing only the uncertainty penalty
arithmetically leaves **−0.13452 ns**. The fast SRAM path similarly remains
−0.09555 ns without that penalty. A representative fast non-SRAM path is
`cpu.u_core.g_nib[4].u_nib._819_` → `_858_`, slack −0.14304 ns; its expanded
clock/data/CRPR terms are saved in `representative-fast-internal.rpt`.
The SRAM requirement and the observed clock skew must not be dismissed as
unconstrained-I/O artifacts.

### Where the inserted delay cells actually connect

A separate read-only traversal of j's raw ODB follows transparent helpers to
the first non-helper drivers/sinks; it never reassigns or moves a cell.
All **2,571** delay gates have internal upstream drivers, not external input
ports. Their first non-helper sink regions are:

| Sink regions | Delay cells | Cell area (µm²) |
| --- | ---: | ---: |
| Shared only | 1,126 | 18,387.1296 |
| eFPGA only | 440 | 7,185.0240 |
| eTPU only | 395 | 6,450.1920 |
| SRAM/support only | 188 | 3,069.9648 |
| Tiny0 only | 104 | 1,698.2784 |
| Tiny1 only | 95 | 1,551.3120 |
| Tiny2 only | 90 | 1,469.6640 |
| Tiny3 only | 118 | 1,926.8928 |
| eFPGA + SRAM | 10 | 163.2960 |
| Tiny1 + Tiny2 | 1 | 16.3296 |
| Tiny0 + Tiny1 | 1 | 16.3296 |
| Tiny2 + Tiny3 | 2 | 32.6592 |
| Port + shared | 1 | 16.3296 |

These are connectivity boundaries, **not necessarily ultimate STA endpoints**.
Charging all top-level delays to shared concentrates repair cost even when
it serves another block. But even optimistically removing **all 1,445 delays
not exclusively serving shared** from its accounting leaves
**151,128.6336 µm²**, still **19,530.83664 µm² above** the current 85% limit of
131,597.79696 µm². Ownership redistribution alone, with other helpers assigned
as today, does not solve this blocker; no cell area would actually disappear.

### Fix possibilities justified by the measurements

- Audit a **separate setup/hold uncertainty budget** against actual source
  jitter, clock correlation and variation assumptions, accounting for the
  already propagated clock paths and early/late derates. The 250 ps blanket
  value drives broad repair, but the reports alone do not justify reducing it
  or show that it double-counts an approved clock budget.
- Audit **macro-versus-register CTS balancing** and true SRAM address/data
  min-delay paths. The late macro clock and positive library hold requirement
  survive the uncertainty sensitivity check. Removing balancing buffers
  blindly can worsen setup or other paths; both directions and all corners
  need validation.
- Investigate **sink-aware placement ownership** for local repair helpers,
  with explicit treatment of cross-region fanout and clock-tree helpers.
  Count every cell and retain all per-region capacity/outline/legalization
  checks; the optimistic accounting above is not a legal-placement result.
- Define real interface `-min`/`-max` contracts before interface qualification.
  The generic 20%-period budgets cannot validate a PHY or cascade link, but
  external input traffic is not the measured cause of these hold insertions.
  The resizer's additional 0.1 ns hold target also needs a justified margin,
  not arbitrary removal to fit area.

None of these possibilities has been implemented or demonstrated safe.
The blocker at that historical checkpoint was k's **112.8561% shared occupancy**,
with setup repair also incomplete. Later connectivity-aware l/l3 reduced the
counted shared occupancy to **94.7404%**, still failing; the geometry experiment
is recorded separately above. No timing or capacity relaxation was used.

### Diagnostic execution and provenance

The successful three-corner STA container `physical-hold-sta-20261214-c`
(`d97ff2b7eed8f0d61d3f4e83a4ec8aefe380e0df5cce9c295486726e213ecdb2`)
ran **12:20:51.143348266–12:21:01.355031959 UTC**, exit **0**, not OOM.
The connectivity container `physical-hold-connectivity-20261214`
(`55105c5033434c309cc0d4a69173445ee6ca2401559f3dac271d29a489657ff5`)
ran **12:20:05.085910413–12:20:06.559557276 UTC**, exit **0**, not OOM.
Both ran detached, network disabled, 2 CPUs/8 GiB, UID:GID 1001:1002, no
container timeout, using immutable **local image ID**
`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`.
This is local development-image identity, not proof of the upstream image digest.
The explicit external-path check, `physical-hold-interface-20261214`
(`841599d0678e14b27d9d3ba234f3fff7e70a18e388b8ee1bb26158d1385b60fb`),
ran **12:21:50.714314698–12:21:59.010728828 UTC**, exit **0**, not OOM,
with the same detached runtime/settings and unchanged SDC.
The exact OpenROAD executable was
`/nix/store/s1zm2zxfmpvfg51wxdi1jz6xlasbjrlk-openroad-26Q4-python3-3.13.13-env/bin/openroad`.

Artifacts under `target/physical-audit/hold-diagnosis/` include
`report-h.tcl`, `env-h.tcl`, `report-h-c.log`, all `h-*-{min,max,violations}.rpt`,
`sta-summary.json`, `uncertainty-arithmetic.json`, `trace-delays.{tcl,log}`,
`delay-endpoints.tsv`, `delay-summary.json`, and `source-snapshot.json`.
`report-interface.{tcl,log}` and `h-*-{input,output}-min.rpt` contain the external
checks. `final-evidence.json` preserves final container inspections, exact
entry points/settings and input/library/report hashes; `interface-summary.json`
records the external path slacks. `source-snapshot-final.json` separately
records the final live-input comparison without overwriting the earlier one.
The initial STA attempts failed during environment setup (missing
`_TCL_ENV_IN`, then missing runtime `_LIB_CORNER_n` lists); their logs are
`report-h.log` and `report-h-b.log`, not timing results. The successful loader
reconstructs the saved library lists and clears dont-use only for read-only
reporting, with no optimization.

The targeted suite was rerun successfully: **52 tests**, including
**118 real Tcl static checks × four cascade variants**; `tests-final.log`
preserves this run. Separate `tclsh` executions also pass **118 × four** in
`tcl-final.log`. All four generated manifests were verified. The final
**12:22:30.820551 UTC** source snapshot again finds no live-input difference
from k, and only the documented hook difference from h; no RTL input drift
was observed at either snapshot. Later edits require new validation.
These are static checks, not new placement/PDN evidence.

## CTS loads and second shared-control budget — 2026-12-14

Run g cleared the original capacity blocker: steps **31 RepairDesignPostGPL**
and **33 DetailedPlacement** both returned accepted output states, fresh
`design__violations=0`, and `PHYSICAL_OUTLINES_OK`. Shared occupancy was
**120,069.734 / 151,097.789 µm² = 79.46%**. Fresh step-20 PDN counters were
**0 aggregate / 0 VPWR / 0 VGND**. It then stopped at CTS, before legalization:

```text
physical: unowned logic: clkload27 (sg13cmos5l_inv_2)
```

Container g exited **1**, not OOM-killed, at **12:05:58.808227330 UTC**.
The CTS script wrote intermediate views before invoking its detailed placer;
those files are **not an accepted CTS result**. There is no step-34
`state_out.json`. `target/physical-audit/shared-budget/g-final-evidence.json`
records the step states and report hashes; `g-final-inspect.json` records exit.

### Actual CTS inventory and narrow classifier fix

A detached OpenROAD read of g's failed CTS ODB found **32 `clkloadN` dummy
loads**: 28 buffers and four inverters (`inv_2`, two `inv_1`, `inv_8`). Each
inverter has exactly one input on a `CLOCK` net, an unconnected output, and
VPWR/VGND supply connections. They are capacitive clock loads, not omitted
functional logic. `inspect-cts.{tcl,log}` preserves the actual per-pin inventory;
container `physical-cts-inventory-20261214` exited **0**.

`physical.tcl` now accepts `clkload[0-9]+` plus an IHP inverter master only after
checking that exact input/output topology in the live database. Arbitrary
inverters, malformed names, non-clock inputs, driven outputs and unexpected
pins still fail. All these cells join **shared**, remain inside its fence,
and count toward the **unchanged 85%** guard. No helper was removed or exempted.

### Measured CTS growth, not a guard relaxation

The failed CTS ODB contains **420 new ungrouped clock helpers**, total
**11,269.2384 µm²**. The corrected production classifier accepts the inventory,
then its unchanged capacity gate rejects shared at **86.92%**. The standalone
measurement uses the real ODB and row counter; it does not legalize a candidate.
`measure-cts.{tcl,log}` and `measure-cts-inspect.json` preserve this detached
OpenROAD measurement (exit **0**, including the expected captured rejection).

| Shared bounds (µm) | Actual row area (µm²) | g CTS area / rows | Headroom below 85% (µm²) |
| --- | ---: | ---: | ---: |
| g `(416,30)–(650,680)` | 151,097.7888 | 86.9232% | −2,905.8523 |
| **h/l `(410,30)–(650,680)`** | **154,820.9376** | **84.8328%** | **258.8242** |
| `(408,30)–(650,680)` | 156,372.2496 | 83.9912% | 1,577.4394 |

The numerator is **131,338.9728 µm²** in each projection. That historical fence
uses only 6 µm more of the unused west gap and retains **10 µm** clearance to
both west-side peripheral fences. Every independent footprint, all U channels,
the 24 µm perimeter, SRAM origin/10 µm halo and PDN20 stay unchanged. The 10 µm
west gap is a geometric reservation, not a demonstrated routed access width.
The projected CTS headroom is small; it is not a timing-repair growth allowance.

### Accepted h: exact configuration and source snapshot

All four configs were generated under `target/physical-brick-cts-20261214/`
and passed the real factory/schema. Compared with g, the source manifest changes
**only `physical.tcl` and `plan.json`**, not RTL; see `h-input-comparison.json`.

- Container: `physical-brick-middle-20261214-h`
- ID: `854ca79f3d22cf7a9726f9169d8588ee2a7f8f23af852619adda2dd94db8ce31`
- Persistent log: `target/physical-audit/shared-budget/middle-h.log`
- Run: `target/physical-brick-cts-20261214/middle/runs/u-middle-20261214-h/`
- Exact reconstructed command/settings: `target/physical-audit/shared-budget/launch-h.txt`
  and `launch-h-inspect.json`.
- Same immutable local image/Nix tools, detached, network disabled, 4 CPUs/8 GiB,
  no container timeout; requested endpoint `OpenROAD.CTS`.
- Exact config: `target/physical-brick-cts-20261214/middle/config.json`, SHA-256
  `68b9d67a8a6a8a82a681c930a76ee80143102b889cb2d81e9b195c3a9e2b4fde`.
  Its `manifest.json` SHA-256 is
  `673dacf2d5152b0d10edf2160791462eef3b5b4b5f5d25c98a43c558078a79a2`.
- `br_brick`, `deferred_flatten`, `HAS_LO=1 HAS_HI=1 N_EXT=8 N_LUT=4 N_OUT=8
  ACC_W=32`, 10.4 ns `clk`, fixed 1724.16 × 710.64 µm die, 20 µm PDN pitch,
  85% placement density and the independent 85% regional guard. One SRAM at
  (60.48,80.64), `N`/`R0`, both `VDD!` and `VDDARRAY!` on VPWR, `VSS!` on VGND.
  Shared bounds are `(410,30)–(650,680)`; other fences/channels/halo are unchanged.

The **12:20:08.826322 UTC** source comparison, saved in
`target/physical-audit/hold-diagnosis/source-snapshot.json`, found every live
manifest input identical to k's, and only `physical.tcl` different from h's.
All RTL inputs still matched h/k at that instant despite the newer repository
HEAD `f55dca3c2c675f892a4e51ce24ffda522b6d2384`; a HEAD alone does not identify
a dirty source snapshot. h's hook hash is
`31b34fce115358b8c68130907ad9ca78600d856965496344cafce17ba8b6deee`, k's is
`f5458165ab7b68fa29be113907299e2d786392b45929eb1230c9034155ce547c`.
k's config hash is identical to h's, but its manifest hash is
`2bfdd786b5723f4845fe57649e53a2f1e7c092eb1bdd1f19fb76ad96a7a711cd`.
These are frozen run identities, **not a claim that subsequently edited RTL is
physically validated**. Preserve old outputs and regenerate after any input change.

Run h exited **0**, not OOM-killed, at **12:09:58.626947443 UTC**.
Steps 31, 33 and **34 CTS** have accepted `state_out.json` files and fresh
`or_metrics_out.json:design__violations=0`. The production outline/capacity
checks pass after CTS. Shared is **131,204.7072 / 154,820.9376 µm² = 84.7461%**,
leaving only **393.08976 µm²** below the unchanged 85% limit. Its pre-CTS area
was **119,975.3856 µm²**: actual CTS growth is **11,229.3216 µm²**, not g's
projected growth. The h and g synthesized netlists have identical SHA-256
`d20434a581435aac1168d4082c9946f8b5d8073deabe41d4386da8f6edd25e3b`.

Fresh step-20 output has **0 aggregate / 0 VPWR / 0 VGND**; its input has none
of these metrics. The counters come from the two `*-grid-errors.rpt` reports,
not `or_metrics_out.json`. Later steps inherit that PDN result; they do not
re-measure post-CTS grid connectivity. Both SRAM supply hookups remain intact.

`h-final-evidence.json` records accepted states, metrics and report/view hashes;
`h-final-inspect.json` records exit. A separate detached read-only OpenROAD audit
(`audit-h.tcl`, `audit-h.log`) requires the accepted CTS state, rechecks all
placed outlines and placement legality, and lists actual group cell areas,
helper areas, bounding boxes and all three SRAM supply connections. Audit
container `physical-cts-audit-20261214-h` exited **0** at **12:10:05.415471400 UTC**;
`audit-h-final-inspect.json` records it. These are legal composed fences,
**not independent hardened footprints or routed fit**.

### Detached post-CTS repair continuation i

The next bounded flow segment starts from h's accepted CTS state, verifies its
metrics and the original input hashes, then runs `OpenROAD.STAMidPNR-1` through
`OpenROAD.STAMidPNR-2`. It includes the actual `OpenROAD.ResizerTimingPostCTS`
with the same capacity, ownership, PDN and post-legalization gates. It does not
rerun synthesis/PDN or claim new PDN measurements.

- Container: `physical-brick-postcts-20261214-i`
- ID: `e686c30c4090d7962b4941c2e44201e5b3aafe71534ea646aec518766d9e35e4`
- Run: `target/physical-brick-cts-20261214/middle/runs/u-middle-20261214-i/`
- Persistent log: `target/physical-audit/shared-budget/middle-i.log`
- Saved entry point: `target/physical-audit/shared-budget/continue-h.py`
- Exact launch/settings: `launch-i.txt` and `launch-i-inspect.json` in that audit
  directory; same immutable image, detached, network disabled, 4 CPUs/8 GiB,
  no container timeout.

The first STA step has an accepted state. Its **fresh** `or_metrics_out.json`
and `max.rpt`/`min.rpt` measure only **nominal/typical 1.20 V, 25 °C** with
placement-estimated parasitics and propagated clocks: setup WNS **−0.39960 ns**
(TNS −0.39960 ns, 1 violation), hold WNS **−0.38452 ns** (TNS −6.36037 ns,
84 violations). Worst setup starts at `cpu.u_core._1045_`, whose Q drives
`cpu.u_core.dly_n[2]`, and ends at `zero_hi_out`; worst hold runs from
`cpu_memory._566_` (`sram_req_addr[4]`) to `data_sram.u_macro`.
The state also carries earlier slow/fast-corner keys: **those are inherited,
not post-CTS measurements from this one-corner STA invocation**.
Run i exited **1**, not OOM-killed, at **12:12:25.830233127 UTC**. The actual
multi-corner repair stopped before legalization and before the capacity check:

```text
physical: unowned logic: hold4437 (sg13cmos5l_dlygate4sd3_1)
```

This is an unrecognized inserted delay gate, **not a measured shared-capacity
failure**. Only step 01 STA has an accepted output state. Step 02 has neither
an accepted state nor a saved ODB; step 03 was not reached. `i-final-evidence.json`
and `i-final-inspect.json` preserve these distinctions and the report hashes.

Intermediate setup repair resized 260 gates, inserted 101 buffers, removed one
buffer and swapped 53 pins; its log ends near WNS −0.707 ns / TNS −0.8 ns with
two endpoints still violating and `RSZ-0062`. Hold repair inserted 2,571 buffers,
reporting WNS +0.101 ns / TNS 0 and +13.8% **total** area growth. These are
pre-legalization repair logs, not accepted timing results or measured shared
area. A diagnostic replay observes the inserted delay cells before the original
inventory rejection; it does not skip that rejection or any PDN/capacity gate.

### Remaining shared-row envelope

Detached read-only jobs `physical-spare-rows-20261214` (ID
`7bb123cbaaa2aeb0c8a9c015c1b41c19574adb530b6eeb625861a18715eb13c5`)
and `physical-shared-envelope-20261214` (ID
`435d4da4a672e177e833fcec1592285415f33a3b7e48f0140106c0aa3312565d`)
both exited **0**, at **12:11:59.443944675** and **12:12:26.354697924 UTC**.
They load h's accepted CTS ODB, run the production outline checks, and project
whole-row capacity without selecting or legalizing a new candidate.
`measure-spare.{tcl,log}` / `measure-envelope.{tcl,log}`, `launch-spare.txt` /
`launch-envelope.txt` and their inspection JSONs preserve the evidence.

[AREA.md](AREA.md#remaining-rectangular-shared-row-envelope-read-only-measurement)
records all measured rectangles. Even the geometric maximum
`(400,24)–(650,686.64)` adds only **8,337.168 µm²** of cell headroom above h at
85%, and consumes the entire west gap. It is an upper-bound comparison, not a
routing-safe or selected plan. Current shared remains `(410,30)–(650,680)`.
No total repair-growth percentage has been substituted for measured shared
area in making this comparison.

### Checks after the CTS classifier/budget changes

The post-CTS gate tests additionally require PDN evidence, reject missing or
nonzero fresh placement counters, and preserve pre/post-repair capacity and
outline checks. The pre-delay-classifier check was **52 targeted tests / 128 total
(115 pass, 13 optional-tool skips)**, plus **99 Tcl checks × four variants**.
Compilation, Ruff format/check, strict mypy and editor diagnostics pass for
both physical Python files. Logs in `target/physical-audit/shared-budget/` are
`tests-postcts.log`, `full-tests-postcts.log`, `format-postcts.log`,
`lint-postcts.log`, `types-postcts.log`, and `tcl-postcts.log`.

Earlier checks before the five post-CTS tests:
Both physical Python files pass compilation, Ruff format/check and strict mypy.
**47 targeted tests pass**, including **99 Tcl checks × four variants**.
The added tests reject falsely named or functional inverter loads and exercise
the production DB inventory through a fake OpenDB boundary; these are static
checks, not P&R. Full staged discovery: **123 tests, 110 pass, 13 optional-tool
skips**. Logs: `target/physical-audit/shared-budget/{tests-cts-final,full-tests-cts,types-cts}.log`.
The resumed check reran the same **47 targeted / 123 total** tests and strict
mypy, compilation and Ruff checks successfully. A separate `tclsh` invocation
also passed **99 checks for each of the four generated variants**. Its logs are
`target/physical-audit/shared-budget/{tests-resume-h,full-tests-resume-h,types-resume-h,tcl-resume-h}.log`.
The final resumed checks again passed **47 targeted / 123 total (13 skips)**,
Ruff format/check, strict mypy, compilation and separate **99 × four** Tcl checks.
Logs are `{tests,full-tests,types,tcl}-resume-final.log` in that same audit directory.
Both physical Python files have clean editor diagnostics.

## Shared-control re-budget — 2026-12-14

The fixed die and **85%** guard are unchanged. This first re-budget grew the shared
fence alone from `(440,40)–(650,670)` to **`(416,30)–(650,680)` µm**, used by g.
The CTS measurement above subsequently extends only its west edge to 410 µm. All four tiny-CPU rectangles,
eFPGA, SRAM/support and eTPU footprints, the 24 µm perimeter, all three U wiring
channels, SRAM origin/orientation/10 µm halo, and PDN20 remain unchanged. The new
strip leaves 16 µm to the west-side peripheral fences, 6 µm to the inner corridor
at the bottom and 6.64 µm at the top. These are geometric clearances, not routed
signal-access qualification.

### Measured rows, not nominal rectangle budgeting

`target/physical-audit/shared-budget/measure.tcl` loaded run f's actual
`27-openroad-globalplacement/br_brick.odb` in OpenROAD 26Q4, validated each
candidate with the production Tcl, checked the actual core, and called the same
whole-row-site counter as the production capacity gate. Detached container
`physical-shared-measure-20261214` exited **0**. `measure.log` records:

| Shared bounds (µm) | Actual row area (µm²) | Run-f repaired area / rows | Remaining cell area at 85% (µm²) |
| --- | ---: | ---: | ---: |
| Original `(440,40)–(650,670)` | 131,620.2048 | 91.1527% | −8,098.2119 |
| Width-only `(416,40)–(650,670)` | 146,679.7248 | 81.7941% | 4,702.3801 |
| **Selected `(416,30)–(650,680)`** | **151,097.7888** | **79.4025%** | **8,457.7345** |
| Narrower west gap `(410,30)–(650,680)` | 154,820.9376 | 77.4930% | 11,622.4110 |

The ratios apply run f's observed **119,975.386 µm²** repaired shared area to the
measured candidate rows; they are projections, not measurements of a new CTS
result. Selecting the third candidate retains a larger west wiring gap than the
fourth while accommodating the observed repair growth. No helpers were removed,
reclassified or exempted from utilization. No other block budget was borrowed.

The loaded pre-repair DB contains 4,100 shared non-helper cells (**97,302.6432 µm²**)
and 1,266 shared helpers (**9,188.1216 µm²**). Their sum reproduces f's shared
**106,490.7648 µm²**. A real saved-state `OpenROAD.RepairDesignPostGPL` replay
captured the following inventory immediately before the original capacity gate:

| Helper ownership | Before count / area (µm²) | After count / area (µm²) | Net area increase (µm²) |
| --- | ---: | ---: | ---: |
| Shared | 1,266 / 9,188.1216 | 3,118 / 22,672.7424 | **13,484.6208** |
| eTPU | 358 / 2,598.2208 | 382 / 2,772.4032 | 174.1824 |
| SRAM support | 93 / 674.9568 | 143 / 1,037.8368 | 362.8800 |

Every group's non-helper count/area and the other helper groups are unchanged.
Thus all shared growth is helper area, but **not all repair growth belongs to
shared**. Counts above are net changes, not the log's gross insertion totals.
The replay reproduces exactly `physical: overfull shared: 0.9115271153262937`
and exits **1**, with **no accepted output state**. It does not bypass a gate.

- Container `physical-shared-repair-step-20261214-b`, ID
  `e8a92371bc14a1b98bb617fdddabec8d2c8a434bfbb05ea5caec305eaf690d38`.
- `target/physical-audit/shared-budget/repair-step/openroad-repairdesignpostgpl.log`
  contains the before/after inventories and original failure.
- `replay_step.py` uses the real step API on f's saved state and original copied
  plan/hooks. `capture.tcl` adds inventory logging and a diagnostic DB write before
  the unchanged guard. `f-repaired-before-gate.odb` is **not an accepted placement**.
- Earlier raw-Tcl probes (`repair-replay*.log`) lacked generated environment/corner
  settings and failed before repair; the first Python probe lacked `PYTHONPATH`.
  They are retained as setup failures, not included in the measurement.

### New generation and detached attempt g

All four variants were generated under `target/physical-brick-shared-20261214/`
and verified. The only source-manifest differences from f are `plan.json` and
`systemverilog/rtl/protocol_emulator.sv`. Thus f → g is not a one-variable
floorplan comparison; the source manifests identify both changes.
Thus g is **not** a one-variable experiment against f. The row measurement above
uses f's original ODB and is independent of that RTL change.

- Container: `physical-brick-middle-20261214-g`
- ID: `7cee003e118fc08cdddf5229216b96f1ebbd4fc5de993497f31752f3ddfb1da0`
- Persistent log: `target/physical-audit/shared-budget/middle-g.log`
- Run: `target/physical-brick-shared-20261214/middle/runs/u-middle-20261214-g/`
- Launch inspection: `target/physical-audit/shared-budget/launch-g-inspect.json`
- Same immutable local image ID and explicit Nix PATH as f; detached, network
  disabled, 4 CPUs/8 GiB, no container timeout, requested endpoint `OpenROAD.CTS`.

The real factory/schema accepted all four variants. The completed placement
gates and subsequent CTS classifier stop are recorded above. No accepted CTS
state was produced; a schema/launch result alone proves none of those gates.

### Regression checks

Targeted **47 tests pass**, including **85 Tcl checks × four variants**. New
checks preserve every independent footprint and safety reservation, serialize
the expanded fence for every cascade variant, and exercise production capacity
arithmetic at exactly 85% (accepted) and 86% (rejected) using fake OpenDB objects.
These latter checks are explicitly static, not physical measurements. Compilation,
Ruff format/check and strict mypy pass for both physical Python files. Full staged
discovery: **123 tests, 110 pass, 13 optional-tool skips**. Logs are
`target/physical-audit/shared-budget/{tests,full-tests}.log`.

## Resumed PDN diagnosis and fix — 2026-12-14

**The 17 VPWR failures are reproduced and fixed at their geometric cause.** This
supersedes the initial attempt-e blocker below; it is not a routing/signoff result.


### Controlled saved-state comparison

The two actual `OpenROAD.GeneratePDN` step replays load the **same saved pre-PDN
state** from attempt e, remapping only its archived file paths. Their resolved
config JSONs differ in **exactly one key: `PDN_HPITCH`, 50 versus 20 µm**. The
stock PDN script and real production flow subclass/gate execute in both cases.
No supply matcher, SRAM origin/orientation, netlist, halo or U fence changed.
The single-brick generator reuses `make_config(stage="bridge")` for the public
PDK/view inventory; that path left the pitch at the resolved 50 µm default.
Only the legacy `full` configuration explicitly selected 20 µm. The new target
now selects its own characterized pitch rather than inheriting that default.

| Saved-state replay | VPWR report | VGND report | Fresh aggregate | Outcome |
| --- | ---: | ---: | ---: | --- |
| 50 µm horizontal pitch | 17 | 0 | 17 | `PhysicalGateError` immediately; no `state_out.json` |
| 20 µm horizontal pitch | 0 | 0 | 0 | Actual PDN step returns a state with all three zero counters |

Root cause, from the **installed SRAM LEF and generated DEFs**, not a guessed
missing logical hookup:

- The SRAM is at (60.48,80.64) µm. Its 16 `VDDARRAY!` Metal4 rectangles occupy
  local y=45.465–64.36, hence absolute **y=126.105–145.000 µm**.
- At 50 µm pitch, the nearby 2 µm-wide VPWR TopMetal1 stripes have centers at
  **113.780 and 163.780 µm**. Neither touches that short upper supply segment.
  The 16 unconnected shapes are precisely those LEF pin rectangles; the 17th
  report entry is their unconnected SRAM instance/pin.
- At 20 µm pitch there is a VPWR stripe centered at **133.780 µm**, with
  **16 Metal4-to-TopMetal1 via landings inside the 16 actual VDDARRAY! rectangles**.
  Both VPWR and VGND receive OpenROAD's `All shapes ... are connected` result.
  This is not a fabricated zero inferred from missing reports.
- Twenty `PDN-0110` warnings remain at the lower edge of full-height VGND pins:
  the overlap y=80.640–80.780 µm is too short for a via there. Ground connects
  through other crossings and its connectivity report is zero. No warning-free,
  IR-drop, EM or DRC claim follows from the connectivity check.

Artifacts, under `target/physical-audit/pdn-fix/`:

- `step-replay-b.log`, `step-pitch{50,20}/config.json`, `state_in.json`, the ODB/DEF,
  powered netlist, original per-net reports, and the successful 20 µm state.
- `replay-evidence.json`: identical input-state SHA-256, single-key config diff,
  LEF hash, all 16 actual array-pin rectangles/via centers and report counts.
- Replay container `physical-pdn-step-replay-20261214-b`, ID
  `eb52f3f370db3b8431310b67700c2c076ba0ad814bda91a0d6584e17df74f70b`, exited 0.
  Catching the **expected baseline** gate failure did not continue that failed
  physical flow; the 20 µm experiment starts independently from the saved input.

The earlier manual replay probes (`pitch*-b.log`, `pitch*-c.log`) did **not** run
PDN: the standalone script lacked LibreLane's generated environment/corner data.
The first `step-replay.log` also stopped before PDN on an unsupported constructor
keyword. They are retained as failed setup evidence, not included as comparisons.

### Integrated fix and fresh detached flow

`physical_target.pdn_hpitch_um=20` now feeds `PDN_HPITCH` for **all four** actual
cascade variants. Python and Tcl validate the characterized setting; both logical
SRAM hookups and every stop-on-PDN/placement/CTS gate remain. Generation gains
`--output-root` below repository `target/`, allowing a new immutable generation
without deleting, moving or overwriting prior runs. This run uses
`target/physical-brick-pdn20-20261214/{standalone,low-end,high-end,middle}`;
all four loaded through the actual LibreLane factory/schema.

Fresh integrated attempt **f**, from RTL, uses the same inspected local image ID
`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`
and explicit Nix tools described below, not the absent official image digest.
It was launched **detached**, network disabled, UID:GID 1001:1002, 4 CPUs/8 GiB,
no container timeout, with the endpoint `OpenROAD.CTS`:

- Container: `physical-brick-middle-20261214-f`
- ID: `eca8168c60f6f9c0cd5f3d9a5239a0206b279204f3afbfa704b712d60dfab4ed`
- Persistent log: `target/physical-audit/pdn-fix/middle-f.log`
- Run: `target/physical-brick-pdn20-20261214/middle/runs/u-middle-20261214-f/`

The fresh run executed the real U hook (`PHYSICAL_CONSTRAINTS_APPLIED`), passed
step 20 PDN with fresh **0 aggregate / 0 VPWR / 0 VGND**, completed both global
placement steps and mid-PnR STA, then **stopped at the unchanged capacity gate**
in `31-openroad-repairdesignpostgpl`, before its detailed legalization:

```text
PHYSICAL_CAPACITY shared cells_um2=119975.386 row_um2=131620.205 utilization=0.9115
physical: overfull shared: 0.9115271153262937
```

The shared strip grew from **80.91% to 91.15%**, above the **85%** limit, after
resizer/buffer/tie repair. The log reports 1,794 repair buffers in 379 nets, 51
input and 55 output buffers, and 102 low/2,335 high tie instances. This is a
**shared-region capacity blocker**, not another PDN failure. Helper repair ran
and enforced capacity before invoking the original detailed placer; no fence,
utilization limit or connectivity gate was relaxed. There is no step-31
`state_out.json`, subsequent detailed-placement stage, or CTS directory.

The container exited **1**, not OOM-killed, at **11:30:59.775912818 UTC** after
starting at **11:28:45.062887387 UTC**. No completed legal placement or CTS result
is claimed. Old attempt-e artifacts remain untouched. The previously stopped
container inventory survived restart; there were no running containers at the
start of this resumed investigation.

Exact evidence under `target/physical-audit/pdn-fix/`:

- `attempt-f-inspect.json` and `attempt-f-final-inspect.json`: launch settings and
  final Docker state; `replay-inspect.json` records the successful controlled replay.
- `image-inspect.json`: inspected local image identity; `launch-f.txt`: equivalent
  detached invocation reconstructed from Docker inspection, including explicit
  PATH, mounts and resource limits. Its existing name/tag must not be reused.
- `run-f-evidence.json`: timestamped running snapshot; **`run-f-final-evidence.json`**:
  final gate failure, report paths/hashes, input hashes, and absent later states.
  All four current manifests still verified after exit.
- Within the run, `20-openroad-generatepdn/{VPWR,VGND}-grid-errors.rpt` and
  `state_out.json` establish zero PDN counts. The exact capacity error is in
  `31-openroad-repairdesignpostgpl/openroad-repairdesignpostgpl.log`.

The fresh `30-openroad-stamidpnr` reports are **pre-CTS and before repair**:
nominal setup WNS **−12.7289 ns**, hold WNS **−13.0490 ns**. The setup report starts
at `cpu.u_core._0968_` and ends at `pc[0]`, including an unbuffered clock network
and a high-fanout PC net. These are not final clock-tree results, a routed
frequency limit, or evidence that the brick meets either 10.4 ns or ULPI timing.

### Checks rerun after the fix

- `py_compile`, Ruff format/check, strict mypy with `--explicit-package-bases`:
  **pass** for both physical Python files; editor diagnostics clean.
- Targeted public-API suite: **44 tests pass**, including **82 real Tcl static
  checks × four variants**, invalid pitch/output paths, immutable outputs and
  the unchanged missing/fresh/nonzero metric gates.
- Full staged discovery: **120 tests run: 107 pass, 13 optional-tool skips**.
  Logs: `target/physical-audit/pdn-fix/tests.log` and the final rerun in
  `checks.log`, which also records clean Ruff/strict-mypy and targeted results.
  These are not a P&R pass.
- `git diff --check`: pass. No lint configuration edits or suppressions.

## Runnable single-brick integration (initial implementation)

`physical_config.py` now consumes `physical_target` independently of the legacy
`configure.py` / `run.py` flows. It reuses the public configuration/view inventory
and PDK hashing functions, but replaces the legacy top, masks and source list.
The physical generator and its tests are separate from the legacy
configure/run/test modules.

Generate only (no synthesis, Docker launch or placement from this CLI):

```sh
python3 -m scripts.librelane.staged.physical_config all --pdk-root target/pdk
```

Outputs are isolated in `target/physical-brick/{standalone,low-end,high-end,middle}`.
Their respective `(HAS_LO,HAS_HI)` values are `(0,0)`, `(0,1)`, `(1,0)`, `(1,1)`.
Each config has `br_brick`, deferred flattening, the 16 production sources, one real
64×16 SRAM with LEF/GDS/blackbox and all three Liberty corners, an explicit fixed
macro location/orientation, and both VDD!/VDDARRAY! power hookups. No FPGA define,
legacy stage wrapper, cache, bridge grid, or cascade tie-off is introduced.

`plan.tcl`, copied `hooks/{physical,floorplan}.tcl`, and `floorplan-wrapper.tcl`
are generated beside the config. `manifest.json` hashes all configured inputs,
PDK technology trees, the plan, both hook sources, the generator and shared
configure implementation; it also hashes the generated config/Tcl files.
Generation refuses differing existing files. Flow construction verifies these
hashes before loading the configuration, including that the selected file is the
manifest's hashed `config.json`, not a different file beside a valid receipt.
A changed input requires preserving the
old output directory and generating a new one with `--output-root`, not silently
reusing its receipt.

The runnable entry point **inside the inspected LibreLane runtime** is:

```python
from scripts.librelane.staged import physical_config

flow = physical_config.physical_flow_class()(
    "target/physical-brick/middle/config.json",
    pdk_root="/home/neo/dev/protocol_emulator/target/pdk",
)
flow.start(tag="new-unique-tag", to="OpenROAD.CTS")
```

The config names `PhysicalClassic`, not Classic: using an unregistered plain
LibreLane launcher must not silently bypass the custom hooks. The public factory
builds the actual Classic step subclasses; no global patch or legacy runner edit
is needed. Floorplan sources the built-in script, calls `physical::apply`, and
writes the constrained ODB. It is the authoritative SRAM placer, so the redundant
`Odb.ManualMacroPlacement` step is omitted: the stock placer explicitly rejects
an already-fixed instance. The exact dotted instance name remains in `MACROS`
for macro inventory validation, while the Tcl ownership code normalizes it to
slashes. The PDN subclass rejects missing/nonzero **fresh**
aggregate/VPWR/VGND metrics immediately upon returning from GeneratePDN, before
any subsequent step. Global placement and each legalization/CTS boundary require
that PDN evidence. The generated wrappers repair membership/capacity after ODB
loading and before every detailed legalization, using the existing diamond
legalizer workaround. They audit complete outlines after legalization and before
and after CTS; Python then checks the newly emitted placement counter, never an
old zero inherited from the input state. `physical::audit_outlines` separates the
ODB geometry check from these fresh metric checks; the original combined
`physical::audit` API remains available.

**Real-runtime compatibility finding:** stock scripts re-source `common/io.tcl`.
A preinstalled replacement for `read_current_odb` is overwritten by that reload.
The final wrapper instead installs a Tcl execution trace after each successful
io source; a dedicated test redefines the reader twice and proves that the
pre-CTS audit and repair still run. No metrics are created by generation or by
a run stopped before PDN. These hooks establish fail-closed checks, not a claim
that the candidate geometry or clock closes.

Validation logs are in `target/physical-audit/integration/`: **39 new public-API
tests**, including 80 real Tcl static checks for each of four variants; the full
staged discovery ran **115 tests, OK, 13 optional-tool skips**. `checks.log` also
records clean Ruff formatting/lint, strict mypy with `--explicit-package-bases`,
py_compile and `git diff --check`; both new files also have clean editor diagnostics. All four regenerated configs loaded through
the actual `PhysicalClassic` factory under LibreLane 3.1.0.dev8 (`schema.log`),
including the absence of the redundant stock macro placer. See the physical run
decision below for tool identity and the detached run, distinct from schema and
mock-tool tests.

## Initial architecture audit: historical constraints and tests

Initial audit base: `773e0c2c23702992d1b7f8caf909ddbf466c52f9` plus working-tree
inputs. This section records the pre-flow audit; the measured legal h CTS and
post-repair k blocker above supersede its initially unmeasured status.

**The old flow does not implement the current architecture.** `configure.py` still
selects `br_stage`, `pe_cache_hier`, four masked bridges and dual-port eTPUs. Its one
`cpu` fence groups all CPU/cache logic in a rectangle. It has neither eight nibble
ownership constraints nor a continuous reserved perimeter. Its full stage has four
SRAMs. Production `systemverilog/rtl/br_brick.sv` instead instantiates one data SRAM,
one `br_efpga`, one `etpu_single`, and the shared CPU-to-SRAM adapter. The old staged
bench's full-mask production comparison is consequently obsolete for today's RTL;
it was not used as current equivalence evidence.

### Delivered target contract

`plan.json:physical_target` describes a separate candidate, initially unmeasured, using the
current `br_brick` top and an explicit 16-file production source list. It is not silently
substituted into the legacy masks. `physical.tcl` implements that contract:

- Four EXCLUSIVE fences: T0 = nibbles 0/1 NW, T1 = 2/3 NE, T2 = 4/5 SE,
  T3 = 6/7 SW. Longest-prefix ownership prevents the parent `cpu` prefix from
  absorbing nibble cells. All eight real nibble hierarchies must survive mapping;
  shared instruction memory, PC/control and prefix logic occupy a separate west
  strip. No copy of the decoder, instruction memory or datapath was introduced.
- One fixed `R0` `data_sram/u_macro`, whose master and measured LEF dimensions must
  match 236.8 × 64.36 µm. The single SRAM support, west eFPGA, and east single-client
  eTPU have separate fences. Unexpected hard macros, missing live client/CPU
  hierarchy, legacy cache/grid paths and unowned non-helper logic cause errors.
- A provisional **24 µm** perimeter on all four sides, including corners, plus U
  wiring gaps, is reserved with **hard placement blockages, not routing obstructions**.
  The SRAM has a 10 µm access halo. These are candidate dimensions, not rule- or
  route-qualified clearances; there is no invented harness pin map.
- Actual cut-row capacity is checked before and after helper repair. Only PDK
  tie/buffer helpers, validated hold-delay cells and clock-only CTS loads may
  regain lost group membership. Post-placement audit checks
  entire instance bboxes (not just centers), fence membership, fixed SRAM position,
  and halo exclusion; it must also be called after CTS/repair. The audit requires
  a real numeric-zero `design__violations` placement-checker result, not just rc=0.
- `physical::require_zero_pdn` rejects missing, non-finite or nonzero aggregate,
  VPWR and VGND violation counters. Call it **immediately after PDN** before
  progressing; `physical::audit` repeats the gate. No permissive PDN switch was added.

Four-LUT count is checked by the source/parameter contract and the actual RTL capacity
bench, **not** guessed from mapped-cell generate names: LUTs are not separate RTL
modules and synthesis may erase `g_lut` cell names. These checks constrain placement,
not the exact routes of the carry/zero tree. h later establishes legal U placement;
route topology and clock closure still require a routed database.

### Legacy integration boundary

The existing Python generator/runner was deliberately **not edited**. It does not
consume `physical_target`; the separate `physical_config.py` factory above now does.
The hook is still **not** active in legacy `target/brick-stages/*/config.json` files.
Its combined Tcl interface remains:

```tcl
# ::physical_plan is a Tcl dict serialized from plan.json:physical_target.
source scripts/librelane/staged/physical.tcl
physical::apply $::physical_plan          ;# after real floorplan rows exist
physical::require_zero_pdn $pdn_metrics  ;# real flow counters, before advancing
physical::repair $::physical_plan         ;# before each legalization
physical::audit $::physical_plan $placement_metrics ;# includes placement AND PDN counters
```

Configuration inputs are the production source list, deferred flattening, the real
SRAM LEF/GDS/three timing libraries, and **both** SRAM power bindings listed in the
plan (`VDD!` and `VDDARRAY!` to VPWR, `VSS!` to VGND). The hook and plan must be in
input hashes. There must be no `br_stage`, old grid/cache source substitution,
behavioral SRAM in ASIC synthesis, or reuse of a legacy success receipt. The selected
characterization parameters `HAS_LO=HAS_HI=1` keep both external cascade directions
live. This is a **middle-brick characterization**, not a superset of standalone timing:
`HAS_LO=0` enables low-byte IN/LDI behavior, and needs its own resolved configuration.
The two endpoint variants and the standalone variant have functional test evidence
below, not physical equivalence evidence.

`floorplan.tcl` now explicitly emits `STAGED_LEGACY_LAYOUT_ONLY`; the historical
capacity experiment remains available but cannot be mistaken for this target hook.
`staged.sdc` still uses 10.4 ns and now explicitly labels its non-ULPI scope.

### Executed validation and local evidence

Logs: [`target/physical-audit/`](../../../target/physical-audit/).
Tools: Tcl 8.6.16 via Python/Tkinter, Icarus 13.0 (`v13_0-dirty`), Verilator 5.054.

| Check | Observed result | Log |
| --- | --- | --- |
| Actual plan through Tcl geometry/inventory/PDN checks | **80 checks PASS**, including swapped U order, missing hierarchy, extra macro/nibble/LUT, wrong SRAM outline, corner reservation, halo, NaN/Inf/missing/nonzero PDN rejection | `static.log` |
| Plan source manifest | All **16 production source paths exist** | `static.log` |
| Actual default `br_efpga` capacity bench | PASS: 256 combinational byte routes, four independent registered bits, registered inter-LUT hop | `efpga.sim.log` |
| Warning-fatal `-Wall` capacity bench lint | PASS, no category suppression; `--timescale 1ns/1ps` supplies the RTL's missing simulation timescale | `efpga.lint.log` |
| Production `tb_br_brick`, current ASIC wrapper + installed IHP `FUNCTIONAL` SRAM | PASS, single-brick shared SRAM/eFPGA/eTPU behavior | `tb_br_brick_pdk.sim.log` |
| Production `tb_brick_pair`, same PDK model | PASS, real 64-bit carry/shift/flags and lock-step checks | `tb_brick_pair_pdk.sim.log` |
| Both production benches with FPGA synchronous SRAM implementation | PASS as an additional functional cross-check, **not** macro qualification | `tb_br_brick.sim.log`, `tb_brick_pair.sim.log` |
| Warning-fatal production brick lint, `HAS_LO=HAS_HI=1` | PASS | `brick.lint.log` |
| `python3 -B -m unittest discover -s scripts/librelane/staged -p '*test*.py'` | **115 tests, OK, 13 skipped** optional-tool tests, including the new integration tests | `integration/checks.log` |
| `git diff --check` | PASS | terminal evidence |

The Tcl tests execute the production geometry, ownership, inventory and PDN-gate
procedures with plain data. **They do not execute OpenDB group/blockage creation,
OpenROAD legalization or PDN generation.** The static tests do not qualify those APIs or candidate capacities; any actual
OpenROAD execution is identified separately in the detached run evidence below. Existing simulation benches were read and run,
not edited. The IHP model is functional (`-DFUNCTIONAL`), not SDF/timing signoff.

Reproduce the new static checks without creating or editing a Python file:

```sh
python3 - <<'PY'
import json, tkinter
from pathlib import Path

p = json.loads(Path('scripts/librelane/staged/plan.json').read_text())['physical_target']
t = tkinter.Tcl()
def obj(x):
    if isinstance(x, dict):
        return t.call('dict', 'create', *[v for k, value in x.items() for v in (k, obj(value))])
    if isinstance(x, list):
        return t.call('list', *[obj(v) for v in x])
    return x
t.setvar('physical_plan', obj(p))
t.eval('source scripts/librelane/staged/tb_physical.tcl')
assert all((Path('systemverilog/rtl') / f).is_file() for f in p['sources'])
PY
iverilog -g2012 -s tb_efpga_capacity -o target/physical-audit/efpga.vvp \
  systemverilog/rtl/br_efpga.sv scripts/librelane/staged/tb_efpga_capacity.sv
vvp -n target/physical-audit/efpga.vvp
verilator --lint-only --timing --timescale 1ns/1ps -Wall --top-module tb_efpga_capacity \
  systemverilog/rtl/br_efpga.sv scripts/librelane/staged/tb_efpga_capacity.sv
```

### Initial physical run decision (attempts a–e)

The initial `preflight.log` checked only a tag. The follow-up checked
`docker image ls --digests --no-trunc` **and** the exact pinned digest
`ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`:
that standalone image is absent (`integration/image-check.log`). However the local development image contains
the Dockerfile's copied LibreLane Nix runtime. It was explicitly selected by
immutable image ID
`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`,
**not** represented as proof of the missing image's repository digest.
Runtime output identifies LibreLane 3.1.0.dev8, Yosys 0.70
(`28ba3cb926fe376fa05ebfc1b921747d011d4557`), and OpenROAD 26Q4.
The command explicitly puts these Nix tools before Debian tools; the development
entrypoint alone would select Debian Yosys 0.52. PDK `SOURCES` identifies
`e73adb4045731ddec21634146d536380057f6a26` and all required macro views exist.

A persistent detached container was launched, network disabled, four CPU quota,
8 GiB memory, host UID/GID 1001:1002, targeting **CTS only**, not routing/signoff:

- Container: `physical-brick-middle-20261214-e`
- Container ID: `64cf55e6798fc071bcdbbedeac6e64cf38603b91ac5e43267f83545201eb97ac`
- Persistent log: `target/physical-audit/integration/middle-e.log`
- Preserved run: `target/physical-brick-draft-6/middle/runs/u-middle-20261214-e/`
  (originally launched under `target/physical-brick/middle/runs/`).
- No timeout wraps the physical process.

Earlier attempts are preserved, not overwritten:

- `a` failed before tools because its UID could not open the log; `b` reached
  synthesis but was deliberately stopped to fix the io.tcl reload issue.
  Docker inspection: `integration/attempts-ab.json`.
- `c` completed synthesis, then failed macro inventory because deferred flatten
  emits `data_sram.u_macro`, not the slash spelling. The generator now uses the
  dotted exact name in `MACROS`. Docker inspection: `integration/attempt-c.json`;
  run preserved under `target/physical-brick-draft-4/middle/runs/`.
- `d` completed synthesis, macro inventory and the real U floorplan hook. It
  stopped at stock manual macro placement because `physical::apply` had already
  fixed the SRAM. That redundant step is now omitted, with a regression test.
  Docker inspection: `integration/attempt-d.json`; run preserved under
  `target/physical-brick-draft-5/middle/runs/u-middle-20261214-d/`.
  Its `13-openroad-floorplan/openroad-floorplan.log` contains
  `PHYSICAL_CONSTRAINTS_APPLIED tiny_cpus=4 nibbles=8 srams=1 efpgas=1 etpus=1`
  and all eight row-capacity measurements. These prove the hook ran in OpenROAD,
  not that placement or power passed. [AREA.md](AREA.md) records those **unplaced**
  mapped cell areas and the shared-strip 80.97% row-capacity utilization.

**Attempt `e` stopped at PDN, before any placement or CTS.** It completed synthesis,
macro inventory, the U floorplan hook, row cutting and tap/endcap insertion. At
`20-openroad-generatepdn`, the original `VPWR-grid-errors.rpt` has **17 violations**:
16 unconnected Metal4 shapes and one unconnected `data_sram.u_macro` instance.
The log identifies the unconnected instance pin as **VDDARRAY!**, at
(178.880, 135.552) µm. `VGND-grid-errors.rpt` is empty and OpenROAD reports all
VGND shapes connected. Both hooks matched the actual macro, and the powered
netlist has `VDD! → VPWR`, `VDDARRAY! → VPWR`, `VSS! → VGND`: the observed failure
is physical connectivity, **not a missing logical supply hookup**.

The fresh LibreLane aggregate was **17**, and our GeneratePDN boundary raised
`PhysicalGateError: STOP: ... design__power_grid_violation__count=17` immediately.
The container exited **1**, not OOM-killed, at 06:29:04 UTC after about 26 seconds.
There is **no PDN `state_out.json`**, and no global/detailed-placement or CTS step
directory. LibreLane derives these counts from the two grid reports; the raw
OpenROAD `or_metrics_out.json` does not itself contain the derived PDN counters.
No success receipt, zero placement count, or post-PDN metric was invented.

`integration/run-evidence.json` records the container state, report paths/counts,
config/manifest hashes and actual stop; `integration/attempt-e.json` preserves
full Docker inspection. The exact reports remain under the preserved run above.
After this failure, only selected-config path/hash validation and type guards were
tightened and tested; current `target/physical-brick/*` outputs were regenerated
and schema-checked.
At the end of that initial iteration, no PDN setting or physical geometry had
changed and no rerun had been launched. The resumed investigation above now
records the controlled PDN fix and fresh detached attempt f.

**Attempt e established no legal placement, connected PDN, CTS, timing, DRC/LVS,
antenna, streamout or Tiny Tapeout precheck pass.** Its placement/CTS wrappers
were not reached. Connected-PDN evidence from the resumed runs is separated above.

## ULPI findings — actual four-LUT implementation

For the requested conventional **8-bit, 60 MHz, external-PHY ULPI** bus, each active
payload cycle can carry a byte: **480 Mbit/s = 60 MB/s**, with a **16.667 ns** cycle.
Actual payload throughput depends on protocol/control cycles; this is the offered
byte-rate requirement, not a benchmark of this brick.

- **Pad count alone is not the blocker.** ULPI needs 8 bidirectional DATA pins,
  PHY-to-link CLK/DIR/NXT, and link-to-PHY STP: 12 signals; a separately driven
  PHY reset adds one. The TT module exposes 8 input + 8 output + 8 bidirectional
  user pins, plus dedicated clock/reset. Assigning DATA to all 8 UIOs, CLK/DIR/NXT
  to 3 UIs, and STP/reset to 2 UOs fits the raw directions/count. Routing the PHY
  clock to the dedicated `clk` instead would consume only 2 UIs, but board/harness
  clock routing and electrical compatibility have not been established.
- **The present wrapper is not that mapping.** `tiny_tapeout/src/tt_um_protocol_emulator.sv`
  fixes `uio_oe=8'b11111110`, uses UIO0 as load mode, drives PC/trap on UIO7:1,
  and drives `uo_out` through a loader-selected output view. It has no DATA
  turnaround, DIR/NXT/STP control or input capture interface. Its cascade links
  are tied to standalone values, not exported. The current brick link has
  **8 inputs + 8 outputs = 16 signals**. Adding all of them to ULPI needs at least
  **27 user signals** even if the PHY clock uses the dedicated clock pin (28 if
  it uses a UI), before a separate PHY reset or loader controls: more than 24.
  The unmodified full parallel link and ULPI therefore cannot coexist on the
  available user pins. This is distinct from the bare ULPI bus fitting; there
  is no implemented multiplexed edge protocol or legal physical pin map here.
- **Four LUT4s means four computational state bits.** `br_efpga` has `lut_reg[3:0]`,
  eight external inputs and eight external outputs. The 176-bit configuration
  plus 176-bit shift image are routing/truth-table configuration, not a payload
  FIFO. The capacity bench demonstrates that eight direct output routes are
  combinational; they are not eight independent capture flops. LUT-to-LUT inputs
  see registered values even when output bypass is selected. There is no fabric
  tristate/OE primitive. Eight data inputs already use all external inputs,
  leaving no simultaneous DIR/NXT inputs; eight data outputs leave no external
  STP output. Internal 2-in/3-out routes are currently the SRAM adapter interface.
  This fabric is **not a self-contained ULPI link/controller**.
- **The existing serial SRAM path cannot absorb the byte rate.** Each 16-bit word
  requires 23 serial command shifts (`write + addr[5:0] + data[15:0]`), even when
  the previous response shifts out concurrently. Ignoring arbitration/busy time,
  the ceiling is `16/23 × fclk`: **41.74 Mbit/s at 60 MHz**, **66.89 Mbit/s at
  96.154 MHz**, far below 480 Mbit/s. The uncontended three busy cycles lower a
  continuously repacked command stream to at most `16/26 × fclk` (36.92 / 59.17
  Mbit/s); contention only hurts. The single data SRAM is **128 bytes**, about
  **2.13 µs** of raw ULPI input with no draining. No parallel byte ingress/FIFO
  or dual-clock transport is implemented in this path.
- **Clocking is unresolved, not solved by the 10.4 ns target.** At 96.154 MHz the
  CPU has only 1.60 nominal cycles per ULPI byte, and at 60 MHz just one. This is
  not enough evidence for instruction-driven byte handling, especially with
  SRAM transfers/arbitration. A PHY-sourced 60 MHz clock is a distinct clock
  unless the whole brick runs from it. The current SDC has only `clk`, 2.08 ns
  generic I/O delays and a 6 fF output load; those are not selected-PHY/board
  setup/hold, clock-to-out, turnaround or load constraints. No CDC synchronizers,
  asynchronous FIFO, PHY-clock input path or protocol/PHY timing test was added.
  Running the whole brick at 60 MHz would avoid that clock-domain crossing but
  would change the system clock assumption and still require actual PHY timing
  and post-route reports. The historical 10.4 ns CPU failure below does not prove
  that the current full brick closes at 60 MHz.

These are implementation and bandwidth limits, not an expanded-fabric roadmap or
an estimate of unimplemented ULPI controller area. No particular PHY was selected,
so no vendor-specific timing/voltage figures or compliance claim is made.

---

# Historical staged results — 2026-12-10, final runs through 21:30 UTC

Everything below records the **old four-bridge diagnostic architecture at the time
of those runs**, not current source equivalence or the new target's physical result.

**All four stages, including full, passed strict detailed placement and the
reported PDN checks.** This establishes legal placement for the provisional
capacity-only plan, **not routed success, timing closure, DRC/LVS, or signoff**.
This report verifies the final runs under the current strict runner and expanded
input manifests; no new flows, code edits, or receipt rewrites were performed.

## Latest completed runs

Roots: `target/tmp/staged-run/runs/<stage>/<run-id>/`. Every linked receipt has
`status=succeeded`, `rc=docker_rc=0`, `placement_successful=true`, no timeout,
and endpoint `34 OpenROAD.DetailedPlacement` (1200 s limit).

| Stage | Fixed run ID / receipt | Bridge/eTPU masks | Elapsed (s) |
| --- | --- | --- | ---: |
| CPU | [20261210T212314.832981Z-2d829fe51f](../../../target/tmp/staged-run/runs/cpu/20261210T212314.832981Z-2d829fe51f/receipt.json) | 0/0 | 72.695 |
| Bridge | [20261210T212428.140611Z-a99cdf2cb5](../../../target/tmp/staged-run/runs/bridge/20261210T212428.140611Z-a99cdf2cb5/receipt.json) | 4/0 | 98.421 |
| eTPU | [20261210T212607.308098Z-78d0febea1](../../../target/tmp/staged-run/runs/etpu/20261210T212607.308098Z-78d0febea1/receipt.json) | 4/2 | 115.338 |
| Full | [20261210T212803.549368Z-8dd8611953](../../../target/tmp/staged-run/runs/full/20261210T212803.549368Z-8dd8611953/receipt.json) | 15/15 | 162.783 |

### Measured final placement

All values below come from each run's
`flow/34-openroad-detailedplacement/state_out.json`, **including full**.
Areas are µm², rounded as emitted; component sums can differ by rounding.

| Stage | Instance area | Standard-cell area | SRAM macro area | Instances / SRAMs |
| --- | ---: | ---: | ---: | ---: |
| CPU | 248876 | 248876 | 0 | 15712 / 0 |
| Bridge | 321275 | 306035 | 15240.4 | 19450 / 1 |
| eTPU | 373840 | 358600 | 15240.4 | 23561 / 1 |
| Full | **769612** | **708650** | **60961.8** | **48431 / 4** |

Every final state reports `design__violations=0` after the built-in placement
check, and `design__power_grid_violation__count=0`, including both
`__net:VPWR=0` and `__net:VGND=0`. Separate overlap/padding counts were not emitted.
The runner requires both aggregate counters as finite numeric zeros in the
completed detailed-placement state, plus rc=0; additional reported violations
also reject success. Global placement alone cannot unlock a stage.
PDN warnings still occur, including `PDN-0195`/`PDN-0110` in full: **zero reported
violations does not mean warning-free PDN or IR-drop/connectivity signoff**.

## Fixes and region evidence

- **Legalization:** resizer tie clones and inserted buffers lacked physical group
  membership inside exclusive fences. `floorplan.tcl::staged::repair_membership`
  now assigns only ungrouped PDK tie/buffer helpers by hierarchy, or their existing
  physical region, before diamond detailed placement. It does not discard logic,
  relax the placement checker, or absorb arbitrary standard cells. The full repair
  log records helper reassignment to all nine groups; final detailed placement
  needs no further assignments (`STAGED_FENCE_REPAIR assigned=`).
- **PDN:** full-stage `PDN_HPITCH=20` µm replaces the failing 50 µm setting,
  providing VPWR landings for upper-row SRAM `VDDARRAY!` bands. Incremental-stage
  PDN settings are unchanged. Full now completes with zero reported grid violations.

Full's `flow/34-openroad-detailedplacement/openroad-detailedplacement.log` emits
these `STAGED_REPAIRED_REGION` measurements immediately before legalization.
Ranges cover individual regions, not combined areas; utilization limit is 0.85.

| Full regions | Cell area (µm²) | Actual cut-row area (µm²) | Utilization |
| --- | ---: | ---: | ---: |
| cpu | 247288.205 | 356689.267 | 0.6933 |
| bridge_w/n/e/s | 55293.840–55511.568 | 67967.424–68939.942 | 0.8021–0.8167 |
| etpu_nw/ne/se/sw | 59456.074–59630.256 | 95201.568–95256.000 | 0.6245–0.6264 |

### What this does not prove

- These are logical standard-cell FENCE/EXCLUSIVE regions, **not reusable hardened
  CPU/bridge/eTPU macros or a faithful “add one rotated macro” demonstration**.
  Stages are fresh synthesis/placement runs, not preservation of a previous CPU
  placement. Area differences are not isolated component-area measurements.
- Full is **capacity-only, non-compass packing**: West moves from
  `(50,154)–(340,555.4)` to `(8.64,144)–(451.2,351.54)` µm; North is above it on
  the left, with East/South on the right. It is not faithful incremental geometry.
- CPU/cache remains the rectangle `(462.08,130.32)–(1262.08,580.32)` µm, not a
  U-shaped CPU proof. Only real SRAM macros are fixed `R0`; no macro rotation is
  demonstrated. `RM_IHPSG13_1P_64x16_c2` stays **64×16 unchanged**, four in full.
- No CTS, routing, extracted timing, DRC, LVS, or XOR completion is established.
  Diagnostic control/equivalence qualifications remain in [README.md](README.md).

Setup timing remains failing. These are **step-31 pre-repair/pre-CTS nominal**
`timing__setup__ws` / `timing__setup__tns`, not post-route or worst-corner claims:

| Stage | Setup WS / TNS (ns) | Nominal `max.rpt` endpoint |
| --- | ---: | --- |
| CPU | -12.2686 / -222.229 | `pc[0]` |
| Bridge | -14.1123 / -1024.91 | `pc[0]` |
| eTPU | -14.4703 / -1687.1 | `pc[0]` |
| Full | -26.4132 / -7678.16 | `pc[0]` |

Evidence: `flow/31-openroad-stamidpnr/{state_out.json,max.rpt}`; clock period 10.4 ns.

## Reproduction and provenance

From the repository root, with the pinned image and PDK already installed:

```sh
python3 -B scripts/librelane/staged/configure.py all --pdk-root target/pdk
python3 -B scripts/librelane/staged/run.py --stage cpu --to OpenROAD.DetailedPlacement --timeout 1200 --dry-run
# Run separately, only with coordinator readiness confirmation; inspect each receipt.
python3 -B scripts/librelane/staged/run.py --stage cpu --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage bridge --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage etpu --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage full --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage full --status
```

Generation refuses differing overwrites; runs receive unique preserved IDs.
`StagedClassic` must be used through the wrapper, not plain `librelane` without
its custom hooks. Receipts preserve exact Docker argv, resource limits, input
hashes and prior-stage links. Caps remain four cores/threads, 4 GiB disk minimum,
4 GiB memory headroom and ≤1200 s flow timeout plus bounded cleanup.

- Image: `ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa` (`3.1.0.dev8`).
- PDK: `ihp-sg13cmos5l`, `sg13cmos5l_stdcell`, resolved version `e73adb4045731ddec21634146d536380057f6a26`.
- **At the time of the 2026-12-10 report**, all recorded input hashes matched its files, including the strict runner
  and expanded manifests: CPU 710 inputs; bridge/eTPU/full 717 each. These cover
  configured RTL/SDC/macro inputs and installed PDK library/technology trees.
  The final rerun chain is complete; this documentation edit invalidates no inputs.

Historical script/source SHA-256 matching those final runs (not today's working tree):

```text
63139961219601d9e1291cdf30c41b721cafc109bc7acb0e071fec3acf173235  run.py
57cf6d090a70fcb13dbb2138eb0169e19f4624de61250e31b40ee5a3248d7288  run_test.py
c689ca7d1942db9a11571caa671b9a5b70147d1bda3728093fc8a9f12fb452d3  configure.py
5a2b8482981711d1d064e8f915032708b305c2f604668aa08380c29ab3c26663  floorplan.tcl
```

Frozen receipt SHA-256; config SHA-256 is recorded inside each receipt:

```text
cpu     8a9e68d76be15d75e86af4014961b5e1e4b1ff5374fb1ebb8de67e868d170803
bridge  1f5921377249578c1a92a7994eacd8d450d33ad5e400a745d9f56bb8a2b97f81
etpu    45b1a0bab6060cecde2e55ef45bd935321cc998e54e06f82d507eafaa6c9fbdb
full    1e660cfab658fb5bf90e69e292087a890c557e8654d2be4c0361d1263c3f5ddf
```

Historical contrast only: full `20261210T204440.274197Z-d13a9870dc` failed step 32
with `DPL-0036` and 34 VPWR violations (receipt SHA-256
`c0c270521e9422513e9a59f69a9bf587138851b148d531837bce41b68595af8e`).
The complete successful full run above supersedes that failure and `plan.json`'s
older “targeted fixes only / complete flow unvalidated” narrative; the plan file
was intentionally left untouched.

# Candidate D and maximal-deck geometry diagnosis — 2026-12-19

Candidate D was built from source snapshot `919814f4f6c18f204e4b9d58df544a212323b3da` using
Tiny Tapeout tools `53ac72e4`, LibreLane 3.1.0.dev8 and PDK
`e73adb4045731ddec21634146d536380057f6a26`. The pinned Tiny Tapeout submission precheck passes
10/10 applicable checks. Setup WNS is **+0.120300 / +3.008232 / +4.707256 ns** and hold WNS is
**+0.470778 / +0.206432 / +0.047413 ns**, slow / typical / fast at 10.4 ns. Routing DRC, Magic
DRC, standard KLayout DRC, LVS, antenna, power-grid, slew, capacitance and fanout checks are clean.
This is not complete signoff: the IHP maximal deck reports **11 `NW.d` errors** and detailed
routing skips **seven unsupported enclosure rules**. The maximal deck and native route therefore do
not establish complete foundry routing/DRC coverage. A fresh isolated gate-level cocotb run on D
completed with **two passes, no failures and one skipped prerequisite test**.

The maximal-deck markers occur at six facing lower-`N`/upper-`FS` row pairs whose X coverage differs
at the macro-halo cuts, but exact GDS inspection also implicates fill, decap and functional cells;
row mismatch is not a proven root cause. The baseline evidence is in
`target/row-pairs-baseline-20261219d.txt`; the six boundaries account for 2,024.160 µm of symmetric
difference. The deep-mode maximal report is `target/maximal-drc-20261219d/integrated.log` and
`integrated.lyrdb`.

A controlled KLayout comparison used the same candidate-D GDS, top cell and `NW.d`-only deck. Deep
mode reported **11 errors** in `target/maximal-drc-deep-20261219i/integrated-deep.log` and
`integrated-deep.lyrdb`; flat mode reported **zero errors** in
`target/maximal-drc-flat-20261219i/integrated-flat.log` and `integrated-flat.lyrdb`. Only `NW.d` was
run in these comparisons; a full all-rule flat maximal run has not been performed. This is a
mode/hierarchy-dependent discrepancy, not a geometry fix, physical-clean proof or waiver. The
official deep-mode report remains an open signoff gate requiring KLayout/IHP/foundry disposition.
The odd-polygon diagnostic under `target/odd-polygons-20261219i/` is inconclusive: its deep log
reports that `odd_polygons` does not perform a check in deep mode and requests
`deep_reject_odd_polygons`; both reports have empty item lists, but the deep check did not execute.
It therefore does not explain the discrepancy. No production geometry change is presently justified.

An isolated, target-local OpenDB experiment trims each affected row segment to the intersection of
its facing row's coverage. It produced zero mismatched pairs, removed 4,217 unoccupied sites, kept
all six pairs aligned, and did not move any of the 12 placed macro instances. Its report and output
ODB/DEF are under `target/row-align-20261219e/`. This is only a geometry diagnosis: it was not
carried through tap/endcap insertion, placement, routing, fill, GDS generation, or maximal DRC, so it
is **not evidence that the `NW.d` errors are fixed**.

The pinned Tiny Tapeout flow calls stock LibreLane from JSON configuration. The reviewed Tiny
Tapeout path has no supported post-`CutRows` hook for this ODB change; inserting a private hook or
editing the foundry deck would not be a valid production fix. Candidate D remains the latest
production-flow build until a supported macro/floorplan geometry or flow correction can be qualified
end to end. Bounded ±1/±2-row shifts of the SRAM, instruction memory, eFPGA, nibble groups and
eTPU found no zero-mismatch variant. SRAM `+1` or `-1` row reduced six pairs/2,024.160 µm to four
pairs/1,509.600 µm; `etpu_m1` reduced six pairs to five but left the total at 2,024.160 µm. These
ODB-only reports were not carried through routing, GDS or maximal DRC and are not fixes. Evidence is
under `target/macro-shift-20261219h/`.

A separate PDK-only diagnostic preserved each marker's actual cell orientations and bounded nearby
geometry. Flat `NW.d` runs reproduced the exact original marker in all 11 neighborhoods, plus eight
additional errors from the truncated local context. These local reproductions are context-dependent:
the full-chip flat comparison reports zero, so they do not establish a physical root cause. A
231-variant X matrix swept upper-row origins
from -4.8 to +4.8 µm in 0.48 µm steps. Nonzero shifts either retained/relocated errors or required
multi-micron separation in the isolated neighborhood; they do not establish a legal integrated
floorplan. A 197-variant single-spacer matrix found some locally clean substitutions only with
footprint-width changes or with other errors still present. Most importantly, all 314 non-baseline
width-preserving sequences of at most three fill/decap cells retained exactly one error at the
original marker. Thus neither row trimming, macro shifting, local X alignment nor bounded spacer
reselection is a demonstrated fix or a basis for a production change. Scripts, GDS, reports and
per-variant summaries are under
`target/nw-d-align-20261219i/`; none was carried into production. The pinned PDK configuration
explicitly states that IHP SG13CMOS5L has no endcap or welltie cells, so endcap insertion is not an
available supported alternative.

The seven `DRT-0349` messages occur while reading the technology LEF, before design data. They match
its seven legacy `ENCLOSURE` statements exactly: `Cont` ×1, `Via1` ×2, `Via2` ×1, `Via3` ×1 and
`TopVia1` ×2. OpenROAD skips the resulting no-`CUTCLASS` `LEF58_ENCLOSURE` rules. The messages thus
identify unsupported router-rule coverage, not seven net-specific defects; they remain open and are
not waived. See [status](../../../docs/STATUS.md#physical) and
[verification](../../../docs/verification.md#tiny-tapeout) for current gates.

# Hardened-block floorplan — 2026-12-18

Source `8499b31`. `TT_BUILD_DIR=target/harden-20261218b scripts/tt_precheck.sh`, same tools,
LibreLane and PDK as below. The harden and the precheck both exit 0. The staging repository
records its snapshot commit `806d78ce` in `tt_submission/commit_id.json`.

The top places four hardened blocks and the SRAM as fixed rectangles
([physical placement](../../../docs/architecture.md#physical-placement)). Each block is
signed off on its own first, with `scripts/librelane/tt_<block>.json` and `tt_macro.sdc`:

| Block | Run tag | Size (µm) | Cells | Setup WNS | Hold WNS | DRC / LVS / antenna |
| --- | --- | --- | ---: | ---: | ---: | --- |
| `pe_nibble` (placed 8 times) | `m1-pe_nibble` | 100.8 × 230.58 | 2,180 | +1.438 ns | +0.126 ns | 0 / 0 / 0 |
| `pe_instruction_memory` | `m1-pe_imem` | 270.72 × 559.44 | 9,829 | +2.652 ns | +0.184 ns | 0 / 0 / 0 |
| `br_efpga` | `m5-br_efpga` | 299.52 × 260.82 | 6,154 | +0.167 ns | +0.116 ns | 0 / 0 / 0 |
| `etpu_single` | `m1-etpu_single` | 310.08 × 540.54 | 16,239 | +1.748 ns | +0.105 ns | 0 / 0 / 0 |

The instruction memory has 4 max-fanout warnings inside the block (fanout 9 against 8, and the
clock root at 16); its slew and capacitance pass. The top:

| Corner | Setup WNS | Hold WNS |
| --- | ---: | ---: |
| `nom_slow_1p08V_125C` | +0.0408 ns | +0.5156 ns |
| `nom_typ_1p20V_25C` | +2.9418 ns | +0.2276 ns |
| `nom_fast_1p32V_m40C` | +4.6510 ns | +0.0308 ns |

Routing DRC 0, Magic DRC 0, LVS clean, antenna 0 nets, max slew, capacitance and fanout 0,
power grid 0, 42,464 top-level instances, utilization 54.2%, top-level wirelength 306,740 µm.
Five non-critical pins are unconnected. The gate-level cocotb run passes on the submission
netlist.

The slow-corner critical path starts at a `brick.efpga_memory` register, crosses the eFPGA's
combinational `int_in` to `ext_out` arc, then the `uo` multiplexer, and ends at `uo_out[0]`. With
20 % port budgets the eFPGA block hardened that arc to 4.25 ns, and the top missed by 0.128 ns.
The eFPGA runs that followed:

| Run | I/O budget | Post-GRT repair margins (setup) | Block setup WNS | Top result |
| --- | --- | --- | ---: | --- |
| `m1-br_efpga` | 20 % | none | +1.913 ns | top −0.128 ns |
| `m2-br_efpga` | 30 % | none | −0.167 ns | not placed |
| `m3-br_efpga` | 30 % | 0.5 / 0.3 ns | −0.015 ns | not placed |
| `m4-br_efpga` | 30 % | 0.8 / 0.6 ns | −0.275 ns: long rebuffer chains | not placed |
| `m5-br_efpga` | 29 % | 0.5 / 0.3 ns | +0.167 ns | top +0.041 ns, signoff clean |

The flat `gpf` floorplan below is superseded; `tiny_tapeout/src/pe_drop_regions.tcl` is no
longer used.

# Production wrapper closure — 2026-12-18 (flat, superseded)

Source `cd0a95b`. `TT_BUILD_DIR=target/harden-20261218a scripts/tt_precheck.sh`, tools
`53ac72e47ea11d042505263ca35e0a7683d12a86`, LibreLane 3.1.0.dev8, PDK
`e73adb4045731ddec21634146d536380057f6a26`. The harden and the precheck both exit 0; the
precheck passes all 10 checks. The staging repository records its own snapshot commit
`fa5d7b92` in `tt_submission/commit_id.json`.

| Corner | Setup WNS | Hold WNS |
| --- | ---: | ---: |
| `nom_slow_1p08V_125C` | +0.4501 ns | +0.5646 ns |
| `nom_typ_1p20V_25C` | +3.2377 ns | +0.2545 ns |
| `nom_fast_1p32V_m40C` | +4.8577 ns | +0.0807 ns |

Routing DRC 0, Magic DRC 0, LVS clean, antenna 0 nets, max slew 0, max capacitance 0,
96,599 instances, utilization 32.5%, wirelength 1,004,294 µm. One max-fanout violation
remains: `wire470` (`sg13cmos5l_buf_4`, created by post-GPL repair) drives four
instruction-memory buffers plus the five `ANTENNA_10`–`ANTENNA_14` diodes that antenna repair
added, a fanout of 9 against 8. Signoff STA lists 26 unannotated drivers: unused inputs and
CTS dummy loads (`clkload*`). Detailed routing prints `DRT-0349` seven times.

## How the congestion was found

On the previous configuration (fences kept through legalization), the full global route after
antenna repair overflowed Metal3 in one gcell column, x 1310.4–1317.6 µm, y 100–600 µm: the
eTPU fence's west edge. About 300 hold buffers were not group members and were legalized just
west of it, so eTPU-internal paths crossed the edge twice. Fifty congestion iterations detoured
about 258 nets by more than 100 µm, and mid-PNR typical-corner setup fell to −2.69 ns.

Experiments on the same RTL, under `target/fp-exp/`:

| Run | Change | Result |
| --- | --- | --- |
| `nf` | no fences | flow exit 0, slow setup +0.4035 ns, 2 slew violations; eTPU centroid (774, 134) µm, eFPGA (699, 418) µm: floorplan lost |
| `wf` | wider fences | 1248 overflows at the first global route; stopped |
| `sug` | fences of type `SUGGESTED` | Metal3 overflow 9 after antenna repair; stopped |
| `ga25` | `GRT_ADJUSTMENT` 0.25 | 0 overflow, slow setup −0.0300 ns (2 endpoints) |
| `gpf` | fences dropped after global placement | 0 overflow, flow exit 0, slow setup +0.4501 ns |

`gpf` became the production configuration: `PAD_CFG` = `pe_drop_regions.tcl` in a PadRing
step inserted after `OpenROAD.GlobalPlacement`. Its placement keeps the eTPU centroid at
(1426, 325) µm and the eFPGA at (258, 498) µm. The production harden reproduced its numbers
exactly.

# Physical audit — 2026-12-16

**Artifact loss:** the repository `target/` tree was removed on 2026-12-16 (19:28 CET) to
recover disk space. Every `target/physical-audit/...` path, ODB, SPEF, report, receipt and
target-only ECO driver cited below no longer exists. The entries remain as a record of what
was measured; none of them can be replayed or used to qualify a new candidate. Physical
closure restarts from a fresh harden of the committed RTL.

## CR — fresh pinned production mapping, physical ECO not yet qualified

Artifacts: `target/physical-audit/current-host-cr-20261216/`.
The sole mapping owner ran **only** fresh `Yosys.JsonHeader`,
`Yosys.Synthesis`, `Checker.YosysUnmappedCells` and `Checker.YosysSynthChecks`
in the pinned native image, **1 CPU / 6 GiB memory and swap / pids256 /
network none**, detached without lifetime timeout. The container exits **0,
no OOM**. There is no floorplan/place/route run or inherited lint-success state.
Native mapping reports **19,793 instances**, zero unmapped cells and zero
synthesis-check errors; area is **311,330.3634 µm²** excluding the uncharacterized
SRAM area in that synthesis total, not a placed capacity measurement.

`result/consumed-source-manifest.json` freezes all 17 consumed inputs and the
SRAM boundary model. Every hash matches the parent's immutable
`target/zero-by-cin-20261216/production-snapshot/manifest.json`
(SHA256 `484d3a9e66077cdb302e773ef06fbfe5e3449aa4bb093088209b66f78bccf199`).
Only `pe_alu_slice.sv` and `pe_nibble.sv` differ from CQ's proved source closure;
the historical 8,731-point proof does **not** cover that pair. The parent's new
wrapper-proof release is still not bound to physical acceptance here.

### Actual Liberty cone and selector audit

For **every one of the eight nibbles**, actual native-mapped candidate0 and
candidate1 cones contain **63 and 49 cells**, respectively, with **no structural
path from carry** at the explicit operand/function boundary. Their shared union
plus selector contains **72 cells**. Late carry reaches only a **single
`sg13cmos5l_mux2_1` selector**. All three outputs per nibble match independent
binary ALU arithmetic/logic on **4,096 combinations each**, and the actual mux
passes all eight selector combinations. Nibble7's selected truth-vector SHA256
`87363078656fc4f406b6237ab246b80b9988170a24854b9691a2e55fb5609417`
exactly matches the retained CQ mapped boundary. Inverted-output controls fail
all 4,096 cases in the evidence tests. This establishes function/carry structure,
**not extracted timing, legal helper sites or routed selector fit**.

The old CQ cone has 146 cells; 28 non-root cells feed outside consumers. A
Boolean-equivalent cut retaining every old cell and these consumers reduces the
new mapped insertion to **51 native cells / 515.2896 µm²**, using **17 matched
old-node aliases**, all structurally independent of old carry. Several aliases
are equivalent buffer copies, not 17 independently usable physical taps.
The added pin loads are explicitly listed; direct attachment can violate
fanout/cap/slew, so real local buffered branches are required. No buffering
choice, origin/owner assignment, local route or ownership split is accepted.

`cq_zero_tail/A` remains the existing M2 leaf/access for a new result attachment;
it has **not been cut or DRC-qualified**. Preserve the other driver stub, old
shared cells and all unselected ordinary wires. Native DRT's retained partially
routed-design limitation still applies; no full-ripup loop is substituted.
Next: bind the parent wrapper proof, qualify helper placement/input isolation
and this precise leaf transfer, then whole-chip DRC/antenna/PG/full-history
audits and fresh same-candidate RCX/three-corner STA. Fill/foundry DRC/LVS/fresh
precheck remain gated by real setup/electrical closure. **No CR physical timing
gain, accepted route or precheck is claimed.** CQ remains unchanged at
−0.326675584718 ns / one endpoint.

### Evidence and implementation boundary

- `result/production-mapping.json`: hashes of native NL, hierarchy NL, JSON,
  resolved configs, ABC script/SDC, libraries/exclusions, complete logs/states.
- `result/mapped-zero-audit.json`: all eight mapped functions/cones/selectors.
- `result/zero7-eco-logical-cut.json`: exact new-cell list, candidate old taps,
  added pin-load counts and carry-only mux selection.
- `MAPPING_HANDOFF.md`: next-step dependency and replay paths.
- Six new target-only evidence tests re-evaluate native functions and bind
  source/output provenance; their Ruff format/lint and strict mypy pass.
  Experimental mapping/audit/cut drivers remain target-only and are **not
  lint-qualified production code**. No planner is promoted.

No canonical edit, tool-pin/guard change, large snapshot or signoff claim is
added. The whole CR source/mapping evidence tree is approximately 36 MiB,
not a duplicate routed ODB/SPEF tree; the hard 30 GiB disk floor is preserved.

## CQ continuation — route-preserving wrapper setup closure

All CQ artifacts are under `target/physical-audit/current-host-cn-20261216/`.
The fully measured `runs/cq-dly1-v2/local.odb`, SHA256
`52fce690efcdd2c83cb12166ca9bc8dff89c7f2c45046ea0c555ce09b0686047`,
closes **all four CO wrapper-output setup failures**. Slow setup still fails
at **−0.326675584718 ns / one endpoint**, CPU zero-flag `_1204_/D`. Native
DRC/antenna and both power-grid connectivity checks pass. Every measured CQ
generation below has its own complete-history production and independent
physical audits, actual native NL/PNL export, fresh RCX and three-corner STA.
No old SPEF or unrelated sizing branch supplies these results.

| Qualified candidate | Slow setup WS (ns) | Failing setup endpoints |
| --- | ---: | ---: |
| CO `co-four-wirepath` | −0.513559876 | 5 |
| `cq-small-zero-v4` | −0.467990104 | 3 |
| `cq-tail-v7` | −0.382126341 | 2 |
| `cq-out6-split-v2` | −0.382126341 | 1 |
| `cq-relocate-v2` | −0.350879336 | 1 |
| `cq-zero2-v4` | −0.352542894 | 1 |
| **`cq-dly1-v2`** | **−0.326675585** | **1** |

Each candidate's native, audit and extraction receipts are respectively
`result/<candidate>.json`, `result/<candidate>-audit.json` and
`result/<candidate>-extraction.json`. Native full-chip markers and antenna
reports are in `runs/<candidate>/`; actual extracted reports are in
`runs/<candidate>-2-OpenROAD.STAPostPNR/<corner>/`.

### Qualified local changes and preserved geometry

- `cq-small-zero-v4` is a direct CO descendant. It changes `wire6025`
  buf1→buf2 and wrapper `_468_` and3_1→and3_2, and adds `cq_zero_isolation`
  buf8 to isolate nibble7 ALU `_261_/Y`. Outputs4/3 close.
- `cq-tail-v7` adds `cq_zero_tail` buf8 on nibble7 `_0949_/Y` and `cq_out7`
  buf8 on wrapper `_310_/Y`. Downstream native metal and `ANTENNA_49` stay.
  Collision-checked ordinary M2 extensions repair two actual native
  minimum-area landing islands; no markers are filtered. Output7 closes.
- `cq-out6-split-v2` adds `cq_out6` buf8 at DBU **(590400,635040), MX**.
  It splits the actual M2 trunk at x591840: the input retains y632100–637140
  and the output retains y638400–646380, with checked local stitches to the
  helper. This avoids the blocked old-pin escape. A native minimum-area
  island is repaired geometrically. Output6 closes.
- `cq-relocate-v2` upsizes and legally relocates only `rebuffer6543`
  buf2→buf8 to DBU **(702720,521640), MX**, and nibble4 `_0694_` inv1→inv4
  to **(1218720,268380), R0**. Only four incident ordinary nets change;
  all other cell entries, wires, native groups and PG entries are identical.
  Larger masters at the original sites were genuinely illegal and were not
  accepted. All original origins remain in the audit history.

For `cq-dly1-v2`, maximum original-origin displacement is
**34.56/37.8 µm**, peak regional utilization **62.610173%**, and the cell
census **25,063**, including exactly one SRAM. The fixed
**1724.16 × 710.64 µm die, 10.4 ns clock, eight-nibble U, 500/100 µm
original-origin bounds and 85% capacity guard remain unchanged**.

| Corner | Setup WS (ns) | Failing setup endpoints | Hold WS (ns) | Slew / cap / fanout / hold violations | Partial annotations |
| --- | ---: | ---: | ---: | --- | ---: |
| fast | +3.539585614 | 0 | +0.036587678 | 0 / 0 / 0 / 0 | 0 |
| slow | −0.326675585 | 1 | +0.426864223 | 0 / 0 / 0 / 0 | 0 |
| typical | +2.235333759 | 0 | +0.181649478 | 0 / 0 / 0 / 0 | 0 |

### Earlier relocation-generation zero-flag root

The exact slow path starts at `dly_n[3]` (`_1253_/Q`), crosses nibble0
operand/control and group generate, `cy[1]`/`cy[2]`, nibble2 ALU arithmetic,
then nibble2 `_0949_/Y` (`result_zero`), `wire17`, and core
`_0692_`/`_0703_`/`_0714_`/`_0792_` to `_1204_/D`. Nibble2's native
`nor4_2` is already the largest available `nor4`; it drives **0.093312 pF**,
with **1.156367 ns gate delay / 1.271777 ns slew**, followed by
**0.428215 ns** at `wire17`. This identifies actual load isolation, rather
than a fictitious larger master, for the subsequent local experiment.

### Native-clean nibble2 isolation: timing shifts, not closure

`cq-zero2-v4` is an exact `cq-relocate-v2` descendant. It adds only
`cq_zero2_tail` buf8 at DBU **(1020960,415800), MX**, in `physical_tiny1`.
All **25,062 pre-existing cells**, **24,962 unselected ordinary nets** and
PG entries are unchanged. Its output joins the **actual retained M2 trunk**
at **(990720,415800)**; the trunk was outside the first two trials' search
window. Including its nearest actual conductor projection fixes that bounded
planning error without changing spacing, route ceiling or unrelated wires.

Trial `cq-zero2-v3` then routes both stitches and passes antenna but fails
one same-net M2 spacing notch: Via2's enclosure protrudes 5 DBU beyond a
short elbow at **(1009920,463680)**. A collision-checked M2 union rectangle,
DBU **(1009815,463535)–(1010025,464200)**, repairs the actual native marker.
The failed trial remains retained; it is not filtered or waived.

The saved `cq-zero2-v4` ODB SHA256 is
`3bff6a1dc87baead3f0052f6d58ed503f904905981b18e8b95ef5259b6c9d797`.
Full native DRC/antenna/VPWR/VGND pass, as do both complete-history physical
audits. Fresh actual-netlist RCX/three-corner STA remains fully annotated,
with **slew0 / cap0 / fanout0 / hold violations0** in every corner. Overall
slow setup is **−0.352542893745 ns / one endpoint**, about 1.664 ps worse
than the parent's overall WNS: this is **not a timing-closure improvement**.
The worst path shifts to `dly_n[1]` (`_1251_/Q`), through nibble2 group
generate/carry and nibble7 result logic, then the same zero flag. Its
`rebuffer6397` buf2 drives **0.144608 pF** at **0.465694 ns gate delay**;
`fanout595` buf4 adds **0.417447 ns**, including the slow input transition.
These two real distribution buffers motivate the subsequent qualified repair.
Five public-output tests in `test_cq_zero2_evidence.py` bind the exact saved
ODB, unchanged geometry, real trunk attachment, rejected notch/repair and
same-candidate audits/RCX/STA. They pass Ruff format/lint and strict mypy.

### Qualified distribution-buffer repair and current setup blocker

`cq-dly1-v2` is an exact `cq-zero2-v4` descendant. It changes only:

- `rebuffer6397`: buf2→buf8, DBU **(722400,423360), MX**;
- `fanout595`: buf4→buf8, DBU **(902880,423360), MX**;
- the ordinary routes `brick.cpu.u_core.dly_n\[1\]` and `net6397`.

All **25,061 unselected cells**, **24,962 unselected ordinary nets**, native
ownership groups and PG entries remain unchanged. `fanout595/X` retains its
old contained access, so `net595` does not change. Trial `cq-dly1-v1` fails
one real M2 minimum-area island at the new input landing. V2 adds a
collision-checked ordinary M2 extension from DBU **(904285,425460)** to
**(904285,425985)**, satisfying the unchanged **144000 DBU²** minimum area.
Full native DRC/antenna/VPWR/VGND, both complete-history physical audits and
fresh actual-netlist RCX/three-corner STA pass their respective non-setup
gates. Four additional evidence tests bind the measured sites, untouched
geometry, retained failed trial, actual repair and fresh same-ODB extraction.

Overall slow setup improves by **25.867309 ps**, to **−0.326675584718 ns**,
but remains unclosed. The exact fresh report is
`runs/cq-dly1-v2-2-OpenROAD.STAPostPNR/nom_slow_1p08V_125C/max.rpt`.
Its remaining path is:

```text
nibble0 memwb_reg[0] (_1280_/Q)
→ fanout450 / rebuffer6403 / wire6257 / max_length452 / rebuffer6544
→ nibble2 operand selection and group generate
→ carry_g_prefix[2] / wire42 / wire6009
→ core carry selection / cy[6] / fanout21 / cy[7] / fanout20
→ nibble7 ALU result / _0949_ result_zero / cq_zero_tail
→ core _0692_ / _0703_ / _0714_ / _0792_ / zero flag _1204_/D
```

`cy[7]` arrives at **8.005195 ns**, nibble7 `alu_f[2]` at **9.865828 ns**,
`_0949_/Y` at **10.284248 ns**, and `cq_zero_tail/X` at **10.521914 ns**.
Zero-flag D arrives at **11.534521 ns**, versus **11.207846 ns** required.
The critical nibble2 `_0765_` NAND4 input already uses characterized-fastest
pin A. Several path gates have no larger native master. These are actual
mapped depth/delay observations, not evidence that every native ECO is
exhausted or that RTL restructuring is strictly necessary.

### Rejected pin-map experiment: bounded local-access limitation

Target-only `cq_pin_arc_route.py` checks the native Boolean functions in all
three Liberty corners and exhaustively validates equivalent permutations:
nibble7 `_0949_` B↔D, core `_0692_` C↔A, nibble2 `_1121_` C↔A and nibble2
`_1110_` B2↔B1 (16/16/16/32 combinations). Both retained trials exit1,
without OOM, **before DRC and without saving an accepted ODB**.

The first reconnect, nibble7 `_0949_/D` on `alu_f[2]`, has no legal Via1
landing under the unchanged retained-wire rules. V2 also tries a bounded
collision-aware M1-only escape: ±6 µm, at most 48 via candidates and 12,000
search states each. All **17 actual candidate searches fail**; the exact
`CQ_PIN_M1_ESCAPE_EXHAUSTED` marker and exception remain in
`result/cq-pinarcs-v2.log`. The qualified candidate remains `cq-dly1-v2`.
A further native attempt needs genuine leaf-branch cut/ownership transfer or
another legal pin access, not the same failed append-only escape. Native
DRT's retained partially routed-design limitation prevents treating a full
ripup as selected-net ECO routing.

`result/cq-characterized-arcs.json` contains Liberty interpolation diagnostics,
**not measured network timing gains**. The parent-owned, target-only parallel
zero-precompute proposal remains independently identity-proven for all 4,096
inputs and Yosys SAT, but is not integrated or mapped. It directly targets
the measured late `cy[7]`→ALU result→zero chain. Any canonical implementation
needs a fresh source snapshot/equivalence proof and new mapped/routed timing;
no current setup closure can be inferred from the identity alone.

At CQ measurement/consolidation, all 17 canonical input hashes matched the
retained **8,731-proven / zero-unproven default-mode sequential proof** below.
The subsequent two-file CR zero change requires the new proof noted above. The four
source differences versus the original CL snapshot are explicitly covered;
the proof does not extend to later source edits or cascade-enabled behavior.
No canonical RTL is changed by CQ. Experimental routing drivers remain
**target-only and unpromoted**; native trials are detached, sequential,
1 CPU/6 GiB, with no container lifetime timeout and a 30 GiB disk floor.

`result/cq-closure.json` consolidates the exact best-candidate hashes, measured
gates, remaining setup path, rejected pin-map experiment and source recheck.
All **62 relevant tests pass**: the existing 31 lower-metal/CO tests,
26 CQ generation tests and five consolidation tests in
`test_cq_closure_evidence.py`. The three new zero2/dly1/consolidation test
files also pass syntax compilation, Ruff format/lint and strict mypy.
Commands, exits and log hashes are in `result/cq-final-checks.json`.
Experimental routing drivers remain target-only, not lint-qualified
production code.

**No CQ fill, foundry DRC/LVS or fresh precheck acceptance is established.**
Setup must close first; historical BL precheck cannot qualify a CQ candidate.
The separate 25-unrouted-net experiment remains excluded.

## CO continuation — default equivalence proven; targeted timing ECO investigation

Artifacts remain under `target/physical-audit/current-host-cn-20261216/`.
The CO-stage fully measured, native-clean physical candidate is
`runs/co-four-wirepath/local.odb`, SHA256
`28e804f448b0ab6ec016d0bdb5cadd493dd7ccf2aa0b9f41f413a9c6a29da396`:
slow setup **−0.513559875828 ns / five endpoints**, with native antenna/DRC,
three-corner electrical/hold/full-annotation and complete-history physical
gates passing. Setup still fails; this is not an accepted signoff candidate. It derives only from CN's qualified `upsize-legal-notches`
ODB; no unrelated sizing branch is incorporated. CO does not import the separate 25-unrouted-net experiment
or historical BL precheck. No timing/signoff/precheck acceptance is claimed.

### Default-mode source equivalence, including explicit SRAM boundary

`result/co-default-equivalence-qualified.json` binds the proof scripts,
logs, exact frozen/current source hashes and resource-limited container exits.
Pinned **Yosys 0.70** proves **8,731 equivalence cells, zero unproven** in
36.13 seconds, 142.90 MB peak, for the actual default
`tt_um_protocol_emulator` configuration (eight nibbles, `SRAM_HOST=1`,
`CASCADE_SYNC=0`). All 17 canonical physical RTL inputs are frozen read-only
under `runs/co-default-equivalence/source/`, approximately 97 KiB total.
At consolidation, all 17 live canonical hashes match this proof snapshot;
the four previously reported differences versus routed CL sources are covered.

`runs/co-default-equivalence/explicit-sram-cut.ys` independently elaborates
and flattens frozen CL and frozen-current sources, maps inferred memories,
then explicitly externalizes the unchanged `brick.data_sram.u_macro` with
`expose -evert`. It asserts that no SRAM black-box cell remains. Identical
unconstrained SRAM read data feeds both designs; every SRAM input pin and
wrapper output is an equivalence obligation. `equiv_simple -seq 2` proves
all points; `equiv_induct -seq 4; equiv_status -assert` passes. This is a
**default-mode sequential proof**, not cascade-enabled behavior, arbitrary
parameter combinations, physical timing, or filled signoff.

The separate `negative-control.ys` inverts all eight `uo_out` bits. It exits1
without OOM and reports exactly **eight unproven output bits**, with base-case
divergence; the remaining 8,723 points prove. This checks harness sensitivity,
not merely a successful proof command. Both logs are retained under
`result/co-equivalence-{explicit-sram-cut,negative-control}.log`. No proof
may be silently extended to later source hashes.

### Exact mapped setup roots and bounded isolation mechanism

Fresh CN slow `max.rpt` maps `_1281_/Q` to nibble0 `memwb_reg[1]` and
`_1204_/D` to the core **zero flag**. The path crosses nibble5 WB forwarding
and operand selection (`pe_nibble.sv:85–127`), ALU group generate,
`carry_g_prefix[5]`, shared carry selection, nibble7 ALU result/zero,
then the core zero reduction/flag control. The nibble5 ALU `_200_/Y`
`nor2_2` drives **0.173028 pF**, taking **0.886818 ns** with **1.119196 ns**
slew, followed by another **0.400000 ns** at `wire39`. Its actual loads
are two antenna diodes and `wire39/A`. `result_zero = (alu_f == '0)` is
`pe_nibble.sv:140`; arithmetic carry/result and group-generate equations
are in `pe_alu_slice.sv:25–46`. These observations identify a concrete
load-isolation target without assuming an RTL rewrite is necessary.

The seven harness failures start at `ui_in[2]`, pass programmable eFPGA
routing/LUT selection (`br_efpga.sv:81–107`), then the wrapper's output-view
mux. Exact slow slacks for `uo_out[1,2,5,7,6,4,3]` are **−0.357778,
−0.349770, −0.342102, −0.152830, −0.097728, −0.064965, −0.028727 ns**.
Wrapper `_445_`, `_457_`, `_514_`, `_310_`, `_334_` use the library's sole
`a221oi_1` drive strength, with output loads **0.036340–0.075761 pF** and
gate delays **0.722003–1.082496 ns**; fabric `_1844_` and `_1820_` add
similar targets for outputs4/3. There is no larger native `a221oi` master to
substitute. Actual local isolation, not a fictitious upsize, is investigated.

`co_sites.py` places eight prospective `buf8` helpers in their drivers'
actual native groups while locking all old cells. Native legalization and
placement pass; all **25,054 existing cells remain unchanged**. Exact sites,
M1 pin polygons and retained native access vias are in
`result/co-isolation-sites.json`. This probe saves no ODB. The earlier
`co_isolation.py/.tcl` fixed-old-SPEF diagnostic is **not** a measurement of
isolated routing capacitance and is not accepted evidence of timing gain.

`co_route_isolation.py` tests an actual isolated carry driver using a fresh
M1 pin-contained access via, a new short input net and two collision-aware
M1/M2/M3 stitches. Original downstream routing and diodes stay on the helper
output net. All unrelated ordinary wires, original cells and PG DEF entries
remain byte-identical. Its first native check has **antenna0** but one
**duplicate Via2 cut short at DBU (1003680,269220)**; it is rejected and no
ODB is saved. `co_route_isolation_reuse.py` explicitly recognizes existing
native transitions and reuses that exact Via2 instead of encoding a duplicate.
All drivers remain target-only experiments; the unlinted CM planner is not
promoted into the production flow. Fresh native qualification and actual
NL/PNL-bound RCX/three-corner STA are mandatory before any timing claim.

### Qualified routed carry isolation: fresh −0.513560 ns

`result/co-isolate-carry-reuse.json` records **full native antenna0 / DRC0 /
VPWR and VGND pass**, all **25,054 existing cells unchanged**, all **24,954
unselected ordinary nets byte-identical** and unchanged PG DEF entries.
One `buf8` helper at DBU **(1020480,275940), R0**, owned by `physical_tiny2`,
is added. The old carry output routing/diodes stay on the helper output net;
the original gate drives only the new local input net. There is no full
reroute, cell deletion or original-origin reset.

`co_measure_isolation.py` runs the production physical audit and independent
complete-history audit, adding the helper's first actual origin to the carried
history. Maximum original displacement stays **30.24/37.8 µm**. It exports
actual native NL/PNL, checks the exported DEF is byte-identical, removes
inherited derived views and timing metrics, then performs whole-candidate RCX
and sequential three-corner STA. Primary receipts are
`result/co-isolate-carry-reuse-{audit,extraction}.json`; actual reports are in
`runs/co-isolate-carry-reuse-{views,1-OpenROAD.RCX,2-OpenROAD.STAPostPNR}/`.
All three corners retain **slew0 / cap0 / fanout0 / hold violations0 / partial
annotations0**. Fast/typical setup and all hold slacks remain as in CN's table.
Slow setup improves by **167.671 ps**, to **−0.513559875828 ns**. The worst
register path now starts at **`dly_n[1]` (`_1251_/Q`)**, crosses nibble2 operand
selection and the carry prefix, then nibble7 arithmetic/zero and core zero-flag
reduction. Seven harness failures are unchanged. Nine public-output integration
tests pass in `test_co_evidence.py`, including the deliberately rejected first
cut, exact preserved geometry, proof snapshots and same-ODB audit/RCX/STA.

### Four-helper route-preserving repair and fully annotated extraction

The initial four-helper and marker-blocked trials remain rejected. Their
net29/VPWR shorts came from **retained M1 wiring through helper1's footprint**,
not just the new stitch. Native placement legality alone did not detect this.
`co_route_aware_site_v2.py` locks all old cells and finds a helper1 site at
DBU **(593760,646380), R0**, with no retained-M1 intersections in its expanded
whole-cell bbox; the previous site had nine. Only this new helper moves.
Two collision-checked, same-net-contacting M2 union patches then repair native
minimum-area islands without duplicate vias. These are geometric repairs,
not marker waivers. The receipt is `result/co-isolate-four-landings.json`.

That four-helper candidate passes native antenna0 / DRC0 / VPWR/VGND and
both physical audits, but its fresh extraction has **one partially unannotated
driver in every corner**, `_514_/Y` → `co_isolation_3/A`. Its qualification test
correctly fails. No timing result from that partial graph is accepted.

`co_input3_wirepath.py` encodes an ordinary M1 wire from DBU
**(605360,640500) to (606320,640500)**, entirely inside the previously checked
M1 rectangle. The metal union is unchanged; only `co_isolated_input_3`'s wire
representation changes. All component and SPECIALNETS entries are identical.
Native antenna, full DRC and both power-grid checks pass, exit0 / no OOM.
This repairs RCX's connection to the rectangle-only helper-input extension;
no SPEF is edited. The saved candidate is `runs/co-four-wirepath/local.odb`.

`co_measure_wirepath_v2.py` inherits the four-helper audit history, verifies
all four existing helper first origins and sites, and appends its new record
without resetting origins. Production and independent complete-history
physical audits pass. All **25,054 old cells** and **24,951 unselected ordinary
nets** remain unchanged, with four actual `buf8` helpers added. Maximum
original displacement stays **30.24/37.8 µm**; peak regional utilization is
**62.61%**, below the unchanged 85% guard. Actual native NL/PNL export,
byte-identical DEF binding, fresh RCX and three-corner STA all complete:

| Corner | Setup WS (ns) | Failed setup endpoints | Hold WS (ns) | Slew / cap / fanout / hold violations | Partial annotations |
| --- | ---: | ---: | ---: | --- | ---: |
| fast | +3.472374042 | 0 | +0.036587900 | 0 / 0 / 0 / 0 | 0 |
| slow | −0.513559876 | 5 | +0.426864889 | 0 / 0 / 0 / 0 | 0 |
| typical | +2.106932022 | 0 | +0.181650145 | 0 / 0 / 0 / 0 | 0 |

The five fresh slow failures are **zero-flag `_1204_/D` −0.513560 ns** and
`ui_in[2]` → `uo_out[7,6,4,3]` at **−0.161393, −0.097751, −0.065048,
−0.028742 ns**. The other three formerly failing wrapper outputs now pass
on a fully annotated graph. All nine candidate evidence tests, four new M1
repair/annotation/diagnostic tests and two zero/site tests pass. Sixteen production
lower-metal tests also pass. The first measurement-driver revision failed
Python syntax before native work; the failed log is retained, and v2 is
syntax-checked and successfully executed.

Receipts are `result/co-four-wirepath{,-audit,-extraction}.json`, with actual
reports under `runs/co-four-wirepath-2-OpenROAD.STAPostPNR/<corner>/`.
No fill, foundry DRC/LVS or fresh precheck is run while setup fails. The old
BL precheck and separate 25-unrouted-net branch cannot qualify this candidate.

### Remaining common timing roots and target-only zero proposal

On the freshly extracted carry-isolated candidate, the worst register path
still spends **0.701139 ns** at nibble7 ALU `_261_/Y` (`a221oi_1`, load
0.031691 pF), **0.415869 ns** at `_272_` (`or2_2`), **0.601368 ns** at
nibble7 `_0949_` (result-zero `nor4_2`), **0.415452 ns** at core `_0692_`
(`nand4_1`) and **0.309819 ns** at `_0703_` (`nor2_2`). Native libraries have
no larger `a221oi`, `nand4` or `o21ai` master. Late `cy[7]` arrives at
**8.027642 ns**; nibble7 `result_zero` reaches **10.572291 ns**, and zero-flag
D reaches **11.721119 ns** versus **11.207559 ns** required.

A deliberately separate native what-if (`co_targeted_sizing.py/.tcl`,
`runs/co-targeted-sizing-fixed-rc/diagnostic-targetedsizingpinswap.log`) upsizes
`rebuffer6397` buf2→buf8 and `fanout595` buf4→buf8 on the high-load `dly_n[1]`
control distribution. The worst path shifts to `_1280_/Q`, still approximately
**−0.51 ns**. Commutative swaps at core `_0692_` B/C and `_0703_` A/B estimate
improvement, but four total swaps plus those two resizes still leave the
register endpoint approximately **−0.32 ns**; overall WNS is approximately
**−0.36 ns** because wrapper paths remain. These changes are **unrouted,
unlegalized and not in any accepted ODB**. Fixed-RC estimates do not satisfy
physical acceptance or establish that RTL restructuring is mathematically
necessary.

A concrete parent-owned RTL candidate is to compute nibble arithmetic-zero
for carry0/carry1 and logic-zero in parallel, then select late by actual carry
and `fn[2]`, without changing `f`, group generate/propagate, state or latency.
For four-bit arithmetic, carry1 zero reduces exactly to `&p`; carry0 uses
`~|(p ^ c_zero)`. The target-only
`runs/co-zero-precompute-v2/co_zero_miter.sv` compares this identity with the
unchanged frozen `pe_alu_slice`. **Icarus -Wall, all 4,096 input combinations,
Verilator -Wall, and Yosys `sat -verify -prove different 0` pass without
warnings**. The original prototype's unused `g[3]` Verilator warning was
rejected, retained and corrected by narrowing the actually used generate
vector, not by suppression. `result/co-zero-proposal-v2-proof.json` binds all
inputs, commands and logs. This is an actionable equivalence-checked **local
zero-function proposal only**, not a canonical edit, full-core replacement
proof, mapped timing gain or physical signoff. Parent must own any canonical
`pe_alu_slice`/`pe_nibble` integration, then refreeze and reprove/rebuild.

### Native pin-swap diagnostic rejected after round-trip check

`co_local_sensitivity.py/.tcl` runs **34 bounded native what-if trials** on the
exact four-helper ODB and its extracted RC, trying symmetric pin pairs and
specific existing-driver sizes. It exports no physical views. Its apparent
final setup **−0.258669538 ns is disqualified as evidence of gain**: some
rejected swaps, when undone, do not restore the preceding STA objective.
The unchanged routed candidate remains **−0.513559876 ns**, not the optimizer's
more favorable number. A successful optimizer process is not timing closure.

`co_swap_roundtrip_v2.py/.tcl` independently reproduces this on the original
candidate. `_0793_` A1/A2 swap-and-restore changes apparent WNS/TNS by
**+9.464430 ps**, `_0794_` by **+0.212275 ps**, and `_334_` B1/B2 changes
TNS by **+7.490009 ps** despite restored connectivity. Reloading the unchanged
original SPEF restores **exactly the baseline WNS, TNS and hold slack** in all
three trials. `result/co-swap-roundtrip-qualified.json` binds the raw native
log, same ODB and these numerical comparisons. This is an observed parasitic
state side effect of the native reconnect diagnostic, not a demonstrated
physical timing gain or a waiver. The first round-trip driver attempted the
unsupported native `update_timing` command and failed; v2 removes that
assumption and completes exit0 / no OOM. Both failure and correction are kept.

Actual useful pin swaps require legal route-preserving terminal reconnection
and **fresh whole-candidate RCX/STA**, not old-SPEF reconnect/rollback numbers.
The measured next local targets remain nibble7 `_261_`'s five-load
`a221oi_1` output, its late result-zero reduction, and wrapper `_310_`/`_334_`
outputs. Increasing downstream `wire38`, `wire45` or `wire32` is not assumed
beneficial: it adds input load to already weak complex gates. The parallel-zero
proposal above is a parent-owned alternative, **not proven necessary**, and
would require complete-core/default proof and fresh physical implementation.

`result/co-closure.json` consolidates the exact preferred ODB/native views,
full-history audits, fresh three-corner metrics, all 17 current source hashes,
default proof, tests and every new resource-limited container exit. All live
canonical inputs still match the proved frozen snapshot; exactly four differ
from the original routed source. All new jobs have exited with **no OOM**.
At consolidation only **30.555 GiB** remains free, about **0.555 GiB above
the mandatory floor**. No further geometry export or multi-GiB fill/signoff is
started, no evidence is deleted, and no unrelated ECO is combined.

`result/co-resume-final-checks.json` records **31 passing tests** (15 target
evidence tests plus 16 production lower-metal tests), syntax checks, and the
expected failing parent annotation negative control (eight pass, one fails).
The new evidence-test file also passes Ruff format/lint and strict mypy.
Native experimental drivers still fail configured format/lint/strict types;
these failures remain explicit and prevent any planner/production-hook
promotion. Filled foundry DRC/LVS and fresh precheck remain **not run for this
candidate because setup fails**. No constraint, source, origin or signoff guard
is relaxed to obtain acceptance.

### Earlier broader-isolation failures; no planner promotion

The eight-helper native placement feasibility is not a routing guarantee.
`co-isolate-eight` cannot access helper3; `co-isolate-eight-access` adds four
collision-checked M1 extensions but cannot stitch helper4 in its bounded
M1–M3 window. `co-isolate-eight-pinwalk` also tries actual M1 pin endpoints;
that bounded search still fails. `co-isolate-seven` excludes helper4 and
finds the same bounded stitch obstruction at helper5. These probes save no
accepted ODB and are not claims that routing is impossible.

The earlier smaller `co-isolate-critical-four` attempts carry0 and the three worst
wrapper drivers `_445_`, `_457_`, `_514_`. It preserves unrelated wires/cells
and passes full antenna0, but native DRC finds **five M1 shorts between net29
and VPWR** and **one isolated M2 minimum-area island on
`co_isolated_input_3`**. It is rejected with no ODB saved. An earlier bounded
marker-driven retry blocks those exact native short locations and removes
an unnecessary up/down endpoint transition instead of keeping a disconnected
via island. No failed candidate or old precheck can qualify the clean carry
candidate. Python syntax and nine output tests pass; the experimental Python
drivers still fail configured Ruff formatting/lint and strict typing
(including missing native API stubs). Receipts are
`result/co-experimental-checks.json` and referenced logs. **No new planner,
production hook or relaxed rule is promoted.**

## Latest CN evidence — same-candidate RCX and electrical closure, setup open

All CN artifacts are under `target/physical-audit/current-host-cn-20261216/`.
This continues **accepted CM local detour candidate5**, never the separate
25-unrouted-net sizing branch. **No filled signoff, fresh precheck or current
production-source equivalence is claimed.** The fixed 1724.16 × 710.64 µm die,
10.4 ns clock, eight-nibble U, one SRAM, 500/100 µm original-origin bounds,
85% capacity and all ownership/row/placement/PG gates are unchanged.

### Qualified SRAM-isolation candidate and extraction

`runs/inline-sram-landing/local.odb`, SHA256
`964f3ef5f4d3371c8792bec53e6d5e7b93a6298dca8682839d8e031c43a981b1`,
passes full-chip **native antenna0 / native DRC0 / VPWR and VGND**. Production
physical auditing and a separate independent complete-history audit pass.
All original 25,052 cells retain their master, position and orientation; two
`sg13cmos5l_buf_4` cells bring the total to 25,054. Carried original-origin
maximum displacement remains **30.24/37.8 µm**, not a reset ECO reference.

Actual SRAM DOUT9 and DOUT11 now drive `brick.sram_arbiter.cn_dout9` and
`brick.sram_arbiter.cn_dout11`, at DBU (219360,64260) and (241440,64260), R0.
Original register and diode loads move downstream together; existing downstream
routes remain, with collision-aware native stitches and three marker-driven M2
minimum-area landing patches. Fresh native STA closes the former **0.065650 /
0.066211 pF > 0.064000 pF** macro-output capacitance failures.

Before insertion, fresh CM5 extraction exposed a split resistor graph on
`net6189`, despite native antenna0/DRC0. `split_bridge.py` removes only its
redundant M4 bridge and two Via3s, retaining the checked lower-metal connection.
Full native antenna0/DRC0/PG and preservation of every other ordinary net/cell
pass. This is actual topology repair: no SPEF is edited. Native `orderWires`
experiments were rejected because they either changed unrelated wiring or
introduced extensive Metal1 DRC; their evidence is retained, not accepted.

**STA must read actual ECO netlists.** The initial `result/inline-extraction.json`
STA entry inherited CL netlists and is invalid for the connectivity-changing
ECO (its RCX geometry is valid). Native `write_views` from the accepted ODB
regenerates NL/PNL; the corrected `result/inline-netlist-bound-sta.json` binds
STA to those netlists and the same ODB's fresh RCX. Every corner now reports
**zero partially unannotated drivers**, zero slew/capacitance/fanout violations,
and zero negative hold slack:

| Corner | Setup worst slack (ns) | Hold worst slack (ns) |
| --- | ---: | ---: |
| Fast | +3.379890241 | +0.036587900 |
| Slow | **−0.701177802** | +0.426864889 |
| Typical | +1.974438002 | +0.181650145 |

The eight slow setup failures comprise `_1254_/Q → _1204_/D` at −0.701178 ns
and `ui_in[2] → uo_out[1,2,5,7,6,4,3]` at −0.357778, −0.349770, −0.342102,
−0.152830, −0.097728, −0.064965 and −0.028727 ns. Local routing/electrical
closure does not satisfy the unchanged setup gate.

Primary evidence:

- `result/split-net6189-bridge.json` and `result/split-extraction.json`.
- `result/inline-sram-landing.json`, `result/inline-landing-stitches.json`,
  `result/inline-min-area-landings.json`.
- `result/inline-independent-audit.json` and
  `runs/inline-independent-audit-bounded/{prepare,independent}.{tcl,log}`.
- `result/inline-netlist-bound-input.json`,
  `result/inline-netlist-bound-sta.json` and
  `runs/inline-netlist-bound-STA/<corner>/{checks,max,violator_list}.rpt`.
- `runs/inline-1-OpenROAD.RCX/nom/tt_um_protocol_emulator.nom.spef` and
  `runs/inline-native-views/`.

### Qualified local driver upsize: fresh −0.681231 ns, still eight setup failures

The latest qualified routed ODB is `runs/upsize-legal-notches/local.odb`, SHA256
`9e7ec62e48ee280415399e31da631ba0488f37a9b5e27bc5464a9bff5a9d6c5e`.
`upsize_legal_notches.py` performs native `replace_cell wire6216
sg13cmos5l_buf_8`, then one-cell native incremental legalization with all other
cells temporarily locked and their statuses subsequently restored. Native DPL
finds DBU **(902400,487620)**, R0. All other **25,053 cells**, **24,953 ordinary
nets** and both PG entries remain byte-identical. Only `net573` and `net6216`
are locally reconnected to exact native pin-access vias; no full router runs.

The first sparse-track walks had two duplicate Via2 cut shorts and two same-net
M2 spacing notches. The successful encoder reuses the actual existing Via2 at
(918720,488880) on net573 and (919200,487200) on net6216. It fills only the
marker-driven M2 notch rectangles, DBU **(907895,488730,908065,488985)** and
**(921495,488135,921710,488320)**. Foreign native geometry/wide spacing and
same-net conductor contact are checked before encoding; the complete unchanged
native deck validates the resulting polygon union. Native **full antenna0 /
DRC0 / VPWR0 / VGND0**, production physical auditing and a separate complete
history/ownership/capacity/row/placement/PG audit pass. Earlier conservative
planning rejections and native four-marker DRC evidence are retained separately.

`measure_upsize.py` exports actual native NL/PNL, verifies the exported DEF is
byte-identical to the accepted candidate, removes inherited derived-view
references, then runs fresh whole-candidate RCX and sequential three-corner STA.
All corners have **partial annotations0 / slew0 / cap0 / fanout0 / hold
violations0**. Fast/typical setup and all hold slacks remain as in the table
above. Slow setup improves only **19.947 ps**, to **−0.681231090820 ns**;
the worst path shifts to `_1281_/Q → _1204_/D`. The same seven `ui_in[2]`
to `uo_out[1,2,5,7,6,4,3]` failures remain unchanged. This is actual routed
improvement, **not timing acceptance**.

Evidence:

- `result/upsize-legal-notches.json` and
  `result/upsize-legal-notches-plan.json` (exact paths, patch boxes and via reuse).
- `runs/upsize-legal-notches/{antenna.rpt,native.drc,candidate.def,local.odb}`.
- `result/upsize-independent-audit.json` and
  `runs/upsize-independent-audit/{prepare,independent}.log`.
- `result/upsize-measurement-input.json`, `result/upsize-extraction.json`,
  `runs/upsize-native-views/`, `runs/upsize-1-OpenROAD.RCX/` and
  `runs/upsize-2-OpenROAD.STAPostPNR/<corner>/`.
- `result/native-upsize-tests.json`: **five native-output integration tests
  pass**, checking exact nonselected-route/cell/PG preservation, existing-via
  reuse, ODB hash/audit/extraction binding and three-corner full annotation.

A separate bounded native fixed-RC diagnostic (`timing_probe.py/.tcl`) performs
four passes of sizing/pin swaps with buffering, buffer removal, gate cloning,
size-down and last-gasp changes disabled. It makes **four pin swaps, zero gate
resizes**, and estimates WNS only **−0.485 ns**, still eight failing endpoints;
RSZ-0062 explicitly reports incomplete setup repair. The four changed instances
are core `_0692_`, nibble5 ALU `_200_`, nibble7 `_0949_` and nibble7 ALU `_162_`.
`result/timing-native-fixed-rc-plan.tcl-list` and
`runs/timing-native-fixed-rc/diagnostic-fixedrcsizingpinswap.log` preserve the
exact proposal. **These swaps are not in the qualified ODB, are not locally
re-routed or freshly extracted, and must not be claimed as a routed result.**
A separate **40-pass / 10-iteration maximum** diagnostic
(`timing_probe_bounded.py/.tcl`, `runs/timing-native-bounded-fixed-rc/`) stops
at iteration10 with **three upsizes / seven pin swaps / estimated −0.385 ns /
eight failed endpoints**, again RSZ-0062. Its exact proposal is
`result/timing-native-bounded-fixed-rc-plan.tcl-list`. There are no inserted,
removed or cloned cells, but its changed pin accesses/master geometry have
**not** been routed or freshly extracted. No diagnostic exports an accepted
ODB. Increasing this optimizer's search budget or observing its provisional
slack does not qualify a routed candidate.

### CN stopping boundary and exact blockers

`result/cn-closure.json` binds the latest accepted local ODB hash, native
NL/PNL/DEF/SDC hashes, independent audit, fresh extraction, all-corner metrics,
17 frozen/current canonical source hashes, resource limits and container exits.
All 17 frozen CL source files still match the routed manifest. The current
canonical tree differs in exactly the four files listed below; no new default
source-equivalence claim is made. The separate old CM unrouted sizing branch,
BL precheck and fixed-RC diagnostic proposals are explicitly excluded.

**Closure remains blocked by measured setup, not antenna, electrical, power,
disk or an asserted physical impossibility.** The qualified routed candidate
has one −0.681231 ns register path and seven failing harness combinational
paths (worst −0.357778 ns); finite native sizing/pin swapping does not establish
a passing replacement. A next timing ECO must repair both classes, route its
actual changed pin accesses/connectivity without changing unrelated routes,
then repeat the full-history audit and fresh RCX/three-corner STA using its
native NL/PNL. The retained ten-cell native proposal identifies concrete
further local changes, but **even its fixed-RC estimate fails**; it is not a
ready signoff candidate. No equivalent RTL change is requested or proven
necessary by this experiment.

Same-candidate fill, foundry Magic/KLayout DRC, LVS and fresh Tiny Tapeout
precheck were **not run** because the unchanged setup gate is still failed.
No waiver, guard/clock/layer change, old precheck substitution or default
production promotion is made. All newly launched CN containers exited without
OOM; no physical container was left active. Final available disk is
**38.399 GiB**, above the 30 GiB floor. No files were deleted and no commit or
push was made.

### CN validation, provenance and resource limits

Four canonical RTL files still differ from frozen CL routed sources:
`protocol_emulator.sv`, `pe_cpu32.sv`, `br_brick.sv` and
`tt_um_protocol_emulator.sv`. Native jobs reuse frozen sources/tools and record
all current differences; default-off cascade options are not an equivalence
proof. No production synthesis or formal default-equivalence result is
inferred from these physical measurements.

`launch.py` enforces sequential detached native execution, **1 CPU / 6 GiB
RAM+swap / 256 pids / network disabled**, no container lifetime timeout and a
30 GiB disk floor. Only accepted candidates are saved as ODBs; no full source
snapshot is repeated. The pinned image and PDK are unchanged. On resumption,
no physical job was active, disk free was 39 GiB and available RAM 32 GiB.

Re-run CM planner/component/reuse tests: **14 pass**; staged lower-metal tests:
**16 pass**. `result/native-inline-tests.json` records **five pinned-native
tests**, including exact real SRAM wire round-trip with RECT and explicit
point extensions. New executed drivers pass syntax checks. The target-only
CM planner still fails Ruff formatting/lint (57 lint findings on recheck),
although strict mypy passes both pure modules (re-run after the local timing
ECO). **No planner or new default production hook is promoted.** Five additional
native-upsize integration tests pass as recorded above; they do not convert
the remaining setup failures into acceptance. `git diff --check` for the
owned staged subtree passes.

## Latest CM evidence — bounded native ECO and real M2 protection, not signoff

**Local detour candidate5: antenna0 / native DRC0 / PG pass. No integrated
timing/signoff candidate, filled signoff or new precheck.** All CM
artifacts are under `target/physical-audit/current-host-cm-20261216/`. CM operates
on frozen CL candidate4; it does not synthesize concurrently edited canonical
RTL. The fixed die, clock, U/nibble/SRAM architecture, original-origin limits,
capacity guard and power gates are unchanged. No waiver or production hook is
introduced. There are two separate diagnostic branches; their favorable results
must not be combined into a signoff claim.

### Small native sizing and SRAM-output isolation

`eco.py` / `eco.tcl` load candidate4's real extracted timing. Native
`replace_cell` changes `wire6216` from `buf_1` to `buf_8` and `fanout571` from
`buf_4` to `buf_8`. Their measured worst-path delays were 0.539046 ns at
0.102527 pF and 0.472565 ns at 0.076925 pF. A controlled same-original-SPEF
what-if changes displayed WNS only from −0.70 to −0.68 ns and shifts the worst
path: these upsizes alone are insufficient and this is not fresh extraction.

Native `insert_buffer` isolates SRAM DOUT9 and DOUT11 with two actual `buf_4`
cells. Each original output has exactly one functional register load plus an
existing diode; both actual loads move downstream together. DOUT9 loads are
`ANTENNA_87/A` and `brick.sram_arbiter._849_/D`; DOUT11 loads are `ANTENNA_82/A`
and `brick.sram_arbiter._851_/D`. The new cells are `cm_sram96651` and
`cm_sram116652`, legally placed at DBU (218400,158760) and (241440,158760).

The native run exits0/no-OOM with **25,054 cells**. Both original-origin
legalizers and a separate independent full-history/ownership/capacity/row/
placement/VPWR/VGND audit pass. Maximum carried original-origin displacement
is **30.24/37.8 µm**, against unchanged 500/100 µm limits. Only incident wiring
of changed or moved cells is invalidated: **25 dirty nets**, 23 existing wires
removed, **24,930 nonselected ordinary nets unchanged**, both PG entries
byte-identical. This is an **incompletely routed ECO**, not an electrical or
timing closure claim; stale SPEF/SDF/LIB views are removed from the emitted
state references, not deleted from disk.

Evidence: `result/small-eco-state.json`, `result/independent-small-eco.json`,
`runs/independent-small-eco/audit.log`, `result/dirty-nets.json` and
**`result/route-preservation-v2.json`**. The older `route-preservation.json` is
**invalid**: its parser ignored indented DEF entries. The corrected standalone
`route-proof.py` enforces section-header counts, >20,000 ordinary nets and an
exact VPWR/VGND census; v2 explicitly supersedes the invalid receipt. The old
route-proof portion of `audit.py` must not be reused; the separately logged
native physical audit is unaffected.

### Append-only native M2 bridge: protection proved; rejected by native DRC

`local-bridge.py` starts independently from the fully routed candidate4 ODB,
not from the incomplete sizing ECO. Native `odb.dbWireEncoder` appends two M2
segments to `net648`, parallel to existing M3 bridges, without removing any
wire: (437760,283920)–(444480,283920) and
(440640,328860)–(444960,328860), DBU=1000. These join the victim's M2 component
to existing driver diffusion before M3 fabrication; no LEF, diode, rule, gate
area or threshold is altered.

Fresh selected-net verbose native antenna checks prove bank4 `_391_/A`
changes from **M2 ratio 227.64 / 200 (violated)** to **292.21 / 14136**, with
**zero selected-net/pin violations**. This is actual earlier-layer diffusion
protection, not inference from guides. All **25,052 cells** (masters, locations,
orientations), **24,952 other ordinary nets**, and both PG DEF entries remain
unchanged. See `result/local-bridge-preservation.json`,
`runs/local-bridge/{before,after}-antenna.rpt` and
`runs/local-bridge/patched.odb`.

**The bridge is rejected: four real Metal2 shorts.** The two initial pure native
`drt::check_drc` attempts exit137 / OOMKilled at the former hard 2 GiB limit during
initialization after importing 535,073 guides; neither emits a DRC report.
The first retains Python/DEF maps; the second is a fresh Tcl-only process.
These were environmental failures, not evidence of invalid or valid geometry.
Their logs and launch receipts remain unchanged.

A subsequent explicitly authorized **one-shot 6 GiB / 1 CPU** detached native
check reloads the identical saved ODB and executes the same Tcl-only checker.
It completes **exit0/no-OOM**, from **07:19:21.083875397Z** to
**07:20:24.984535430Z** on 2026-12-16. Tool exit0 means checker completion, not
DRC acceptance: `runs/local-bridge/fresh-tcl-native.drc` is **548 bytes**, with
these four native `Short` markers (coordinates in µm):

| Other net crossing `net648` | M2 marker bounds |
| --- | --- |
| `clknet_leaf_30_clk_regs` | (441.0200,283.8200)–(441.2200,284.0200) |
| `net6079` | (441.9800,328.7600)–(442.1800,328.9600) |
| `brick.cpu.mem_rsp_data[5]` | (443.9000,328.7600)–(444.1000,328.9600) |
| `brick.cpu.u_core.u_imem.bank_data[73]` | (444.3800,328.7600)–(444.5800,328.9600) |

Evidence: `result/local-bridge-drc-6g.log`,
`result/local-bridge-drc-6g-launch.json`, and
`result/local-bridge-drc-6g-result.json`. No ODB/DEF/source copy or full reroute is
made. The seven native `DRT-0349` unsupported enclosure warnings are retained,
not waived. The antenna-protection mechanism is real, but direct M2 duplication
of the two existing M3 spans is not a legal repair: local M2-or-earlier detours
must avoid these four other-net crossings before the mechanism can be extended.
The direct spans are not integrated with the 25-dirty-net ECO or promoted.
The subsequent legal-detour branch below supersedes this failed geometry.

### Collision-aware, append-only lower-metal detours

The retained target-only `detour_search.py` indexes native signal and PG
rectangles, positioned cell pins/OBS, foundry via enclosures and cut spacing.
`detour_components.py` binds each actual failing gate to existing diffusion
through its real lower-layer connected components. No gate-area, antenna-rule,
diode model, routing ceiling or wire of another net is changed.

**Local candidate2 passes fresh native DRC0, selected `net648` antenna0 and
VPWR/VGND connectivity.** Full-chip antenna improves from 14 to **13 nets**.
The two 9.24/13.56 µm walks use M1 underpasses with four exact `Via1_XY`
transitions, avoiding the four direct-span shorts. All 25,052 cell entries,
24,952 other ordinary nets and both PG entries are unchanged. The accepted
local ODB/DEF are `runs/detour-candidate-2/accepted-local.{odb,def}`; native
reports and `result/detour-check-2{,-preservation}.json` retain the proof.
This is a qualified local diagnostic, **not timing or integrated signoff**.

The first detour trial is rejected with 15 native markers. It exposed an
encoder-layer-state error: points after `addTechVia` inherited an unintended
layer. Candidate2 explicitly starts every metal/via path on its native layer
and requires exact native decoder events to equal original events plus the
planned layer/point/via events before running any checker. Failed trial
artifacts remain; no rejected ODB/DEF is exported.

The topology-driven batch plan covers all 14 original offending nets.
A full obstacle-edge Cartesian grid exhausted its 300,000-state bound near
`bank_data[18]`; this was not proof of physical impossibility. The subsequent
`detour-tap-plan.py` uses a sparse pin-access grid (194 x 232 coordinates),
reserves the other 13 planned routes and finds a 49.99 µm lower-metal path
within a 24 µm halo. `result/detour-plan-all-tap.json` has no unresolved
connections. It preserves the already qualified `net648` walks. Every added
edge still undergoes native-geometry collision/spacing checks; the plan alone
is not native DRC acceptance.

**Multi-net candidate3: antenna0, rejected with eight native DRC markers.**
The markers expose disjoint same-net metal spacing, overlapping/duplicate
same-net cuts and the native wide-metal/parallel-run spacing requirement to
VPWR. The corrected model checks same-net spacing unless conductors physically
merge, forbids shifted cut overlaps and reuses existing native via transitions
instead of encoding duplicate cuts. `detour-rule-probe.py` exports actual
`findV55Spacing` upper bounds and confirms all three early metals have native
`isRightWayOnGridOnly=False`; manufacturing-grid coordinates remain mandatory.
No rule is changed. Tests cover native cut reuse, shifted-cut rejection and
wide-PG spacing.

**Multi-net candidate4: antenna0, one remaining native M2 spacing marker.**
Replanning only the four affected nets removes the cut and VPWR markers.
For `bank_data[18]`, a 115 nm pin-access adjustment reuses the existing native
Via1 at (448320,628320); all added M1 metal is proven contained in the original
driver-diffusion pin. The remaining matrix-net marker is a 175 nm notch between
a 210 nm-wide foundry Via2 M2 enclosure and its adjacent 200 nm-wide stem/bend,
not a short to another net. Candidate3/4 are rejected; neither exports an
accepted ODB/DEF. Their complete reports and JSON receipts remain in
`runs/detour-candidate-{3,4}/` and `result/detour-check-{3,4}.json`.

The fifth and final allowed local candidate uses two ordinary M2 stitches,
centers x1439515/x1439525 from y215880 to216300, to form a continuous 210 nm
landing and fill that exact notch. Native signal/PG/OBS geometry and all other
planned nets are checked before this marker-driven proposal is emitted in
`result/detour-plan-all-landing.json`. It adds no via, changes no original wire
and preserves the other thirteen selected-net plans.

**Candidate5 passes the actual final native gate: full-chip antenna0,
all fourteen selected-net verbose antenna reports0, native DRC0 (empty report)
and fresh VPWR/VGND connectivity.** It exits0 without OOM at the authorized
6 GiB / 1 CPU limit. Accepted artifacts are
`runs/detour-candidate-5/accepted-local.{odb,def}`;
`runs/detour-candidate-5/{native.drc,full-antenna.rpt}` and
`result/detour-check-5{,-launch,-preservation}.json` retain the measurements,
resource caps, exact input/accepted hashes and source drift. The independent
DEF proof requires all **25,052 cell entries**, **24,939 other ordinary nets**,
all functional pin connections, both PG entries and **every DEF section
outside ordinary NETS byte-identical**. Exactly the fourteen selected nets
change; native decoder preflight proves every original wire event is retained.
Only accepted local candidates2/5 export ODB/DEF; failed trials are not frozen.

A subsequent **fresh independent native audit passes** on the saved candidate5
ODB, using the complete unchanged original-origin chain and original plan.
It verifies ownership, rows/sites/blockages, the 85% regional capacity guard,
one fixed SRAM, both PG nets, and the clock-leaf eight-load/diode invariant.
Maximum original-origin displacement remains **30.24/37.8 µm**, against the
unchanged **500/100 µm** limits. Its log is
`result/detour-5-independent-audit.log`; the exact adapted Tcl is
`runs/detour-candidate-5/independent-audit.tcl`. It exits0/no-OOM in a separate
**2 GiB / 1 CPU** container after the native DRC container exits. The final
consolidated receipt is **`result/detour-closure.json`**. No physical job remains
active; final free disk is **48.73 GiB**, above the unchanged 30 GiB floor.
Accepted ODB SHA256:
`3ceaec94a8f0b9d410eb4434f48e0d16cff1ac44e18b279a1bb4dcabda0952fc`.
All 17 canonical source hashes are rechecked after the audit: the four recorded
source differences remain stable during the run; no equivalence is inferred.

This qualifies the **target-only route-preserving lower-metal protection
mechanism** on the frozen candidate4, not a default production hook. The
separate 25-unrouted-net sizing ECO is not included. Candidate5 has no fresh
extracted timing/electrical, fill, foundry Magic/KLayout DRC, LVS or precheck;
original candidate4's −0.701167144 ns/eight setup paths and two SRAM-capacitance
violations remain historical measurements, not candidate5 results. A current
production default-equivalence proof or fresh synthesis is also still absent.

### Resources, source boundaries and verification

`launch.py` enforces one physical job at a time, disk free ≥30 GiB, detached
**1 CPU / 2 GiB RAM / 2 GiB memory+swap / 256 pids**, network disabled and no
lifetime timeout. Explicitly authorized native DRC checks use **1 CPU / 6 GiB
RAM and memory+swap**, with the same disk floor, pids, network and mount
constraints. The local-detour assignment is limited to five candidate checks;
lightweight planning probes do not run DRC. The pinned image is unchanged. Existing frozen
sources are reused; no new full-tree snapshots are made. Launch receipts record
driver hashes and current-source differences. Four canonical RTL files differ from the
routed sources: `protocol_emulator.sv`, `pe_cpu32.sv`, `br_brick.sv` and
`tt_um_protocol_emulator.sv`. Default-off opt-ins do **not** establish equivalent
production sources; formal/default equivalence or fresh production synthesis
is still required before any production signoff claim. Inspection of the exact
current core at the 6 GiB launch finds that `CASCADE_SYNC=0` reduces `arch_run`
and `retire_run` to `!trap`, restores the original `mem_done`, `mem_rsp_w`,
`mem_req_valid` and `q_sel` behavior, and retains the original memory-inflight
acceptance/clear conditions in a separate sequential block. The deadlock fix
therefore appears default-equivalent by inspection; **this is not a formal
proof**, and no current-production synthesis or signoff is claimed. The launch
receipt records all 17 current and routed source hashes rather than silently
assuming equivalence. The final comparison detects that canonical
`protocol_emulator.sv` changed again during this check (latest recorded SHA256
`5241122a267a8a44c82740f4052634be7309a293887429ee56b3426a37c15904`). The
physical input ODB hash is unchanged, so the DRC measurement remains valid for
that frozen candidate only; no source-equivalence assessment is silently carried
forward to a later canonical revision. Both launch-time and after-check hashes
are retained in `result/local-bridge-drc-6g-result.json`.

The earlier saved-bridge retry ended with 55 GiB free; the subsequent detour
work started with 49 GiB free. These historical measurements supersede the
older 58 GiB/no-DRC-output receipt below without overwriting any evidence.

All 14 target-only planner/component/reuse tests and the 16 source lower-metal
tests were rerun successfully. Latest logs are
`result/detour-tests-typed-final.log` and
`result/lower-metal-tests-detour-final.log`; earlier test logs remain intact.
The two pure planner modules pass strict mypy after adding an explicit native
component-set annotation. **Production qualification is not clean:** Ruff
format-check rejects both modules and lint reports 57 findings. Exact commands,
exit codes and logs are in `result/detour-python-qualification.json`; these are
not suppressed or waived. The experimental native drivers are syntax-checked
and actually executed with real tools but are not fully strict-qualified.
No target-only code is promoted into the production flow. The previously retained CL checks below
remain the source-helper validation; no production implementation is expanded
for an unqualified bridge. `result/cm-bounded-evidence.json` records final job
states/limits, authoritative candidate4 metrics, input/proof hashes and the fresh
canonical-source comparison. At that receipt no physical job remains active;
disk free is 58 GiB, above the 30 GiB floor.

## Latest CL evidence — routed sizing and lower-metal mesh, not signoff

**No accepted integrated route/fill/signoff/precheck yet.** All CL artifacts are
under `target/physical-audit/current-host-cl-20261216/`. The frozen baseline is
`4f64569f39407131074784c1d924364e00cccf73`; the routed inputs remain CA's immutable
config and its manifest, not concurrently edited canonical RTL. The fixed
1724.16 × 710.64 µm die, 10.4 ns clock, eight-nibble U, one SRAM, 500/100 µm
first-origin limits, 85% capacity limit and fresh PG gates remain unchanged.
No waiver, tool-pin change or production-default change is made.

### Actual routed/extracted progression

Each row is a distinct, fully routed **unfilled diagnostic**, not a combination
of favorable measurements from different candidates. The antenna column uses
the fresh native report, not inherited state counters.

| Candidate | Native DRC | Antenna | Slow setup WNS / paths | Electrical / hold |
| --- | ---: | ---: | --- | --- |
| `sized-route` (CK sizing finally routed) | 0 | 16 | −0.789322 ns / 7 | slew0, cap0, fanout0, hold0 |
| `eco-native-route` (candidate2) | 0 | 14 | −0.704627 ns / 10 | slew1, cap0, fanout0, hold0 |
| `eco-mesh-route` (candidate3) | 0 | 9 | −0.551423 ns / 7 | slew3, cap1, fanout0, hold0 |
| `eco-dense-route` (candidate4) | 0 | 14 nets / 16 layers | −0.701167 ns / 8 | slew0, cap2, fanout0, hold0 |

All four pass separate independent first-origin/history, ownership, capacity,
rows, native placement and fresh VPWR/VGND checks. The original clock leaf37
has at most eight loads and retains `ANTENNA_34`; the clock correction is not
implemented by removing its diode. The mesh route has fast worst hold
**+0.041888 ns**. These audits are not timing, antenna or integrated signoff.

Candidate2 performs native setup repair (seven timing buffers, 13 upsizes,
30 pin swaps) and 16 real victim-net splits. The clock victim gets a clock-typed
`buf_8` branch. It has 25,038 cells. Fresh extraction still finds SRAM
`A_ADDR[2]` slew **0.610975 > 0.595200 ns**. Blind splitting leaves violations
on upstream buffer inputs, so it is not repeated unchanged.

Candidate3 starts from that exact extraction, performs native electrical/setup
repair (18 upsizes, 26 pin swaps), explicitly upsizes the measured critical
buffer chain and SRAM address driver, and splits only the remaining M2 and
SRAM-connected victims. It has 25,040 cells. `RSZ-0062` and provisional
`EST-0026` warnings are retained; estimated slack is never used as closure.

### Real lower-metal implementation and mesh result

`lower_metal.tcl` now supports explicit `global` input without accepting any
retained ordinary wire. Exact OpenDB array names are translated to STA names
and checked against the selected native objects before mutation. Both native
calculation-layer ranges are temporarily M2–M3, because GRT otherwise uses the
combined clock/data maximum. Non-selected guides and all cell coordinates must
remain unchanged; final runtime configuration remains M4.

Remapping the native 6.3 µm M3 grid to the original 7.2 µm grid requires more
than rounded rectangles: M1 access uses individual original GCells, M2/M3
corridors use single-GCell-width strips, and orthogonal guide connections join
strips split by remapping. The retained `candidate-global-v5/` implementation
passes native DRT connectivity and full routing. Earlier disconnected-guide
attempts and their `DRT-0218` failures remain in the evidence tree.

The mesh preparation selects **24,458 internal signals / 24,936 total guides**.
Harness- and SRAM-connected nets retain their required M4 pin access; they are
not exempted from antenna checking. Full DRT ends at zero native DRC. The
fresh report `runs/eco-mesh-route/antenna.rpt` still contains these violations:

| Net | Victim | Layer | Ratio / limit |
| --- | --- | --- | ---: |
| matrix `_3315_` | matrix `_7340_/A2` | M3 | 203.77 / 200 |
| CPU `pc[5]` | `hold4156/A` | M2 | 201.13 / 200 |
| `net92` | CPU `_1076_/A` | M3 | 257.33 / 200 |
| `net4509` | `wire402/A` | M3 | 224.21 / 200 |
| `net6000` | `wire14/A` | M3 | 257.66 / 200 |
| `net6086` | `wire6085/A` | M3 | 654.52 / 200 |
| `net6163` | `wire6162/A` | M3 | 571.25 / 200 |
| `net6169` | nibble2 `_0606_/B` | M3 | 231.94 / 200 |
| `net6245` | `wire431/A` | M3 | 202.12 / 200 |

The original candidate2 offenders are absent from this fresh violation list,
but lower guides are not hard detailed-routing constraints: new M4 detours
can still prevent earlier diffusion protection. No antenna acceptance is
inferred from the guides. Actual mesh extraction also finds three accelerator
port slew violations (worst **2.514966 > 2.507400 ns**) and SRAM DOUT11
capacitance **0.065853 > 0.064000 pF**. The seven setup paths are one
`dly_n[4]` to flag-register path, reset to accelerator-port data, and five
`ui_in[2]` to output paths. Exact reports are in
`runs/mesh-2-OpenROAD.STAPostPNR/nom_slow_1p08V_125C/`.

### Focused candidate4 continuation

`repair-mesh.py` applies fresh extracted native electrical/setup repair, five
real antenna-victim buffer upsizes and four real victim splits. Unlike a blind
repeat, the upstream split buffers are `buf_16`; five existing buffer inputs
become `buf_8`. The foundry LEF input gate areas are 0.1807, 0.2132, 0.3146,
0.7254 and 1.4508 µm² for `buf_1/2/4/8/16`, respectively. No LEF area or antenna
rule is edited. The native repair finishes with **25,052 cells**, preserving
the full first-origin chain and all physical/PG guards. Eight of its 12 new
buffers come from native timing repair; four are explicit victim splits.

`dense-sequence` completed preparation, native detailed routing, extraction and
the independent audit: exit0/no-OOM. The authoritative final entry of
`result/eco-dense-route-extraction.json` is `OpenROAD.STAPostPNR`, not the earlier
RCX entry with inherited timing. Native DRC is zero; fresh `antenna.rpt` finds
14 offending nets/pins with 16 layer violations (four M2, twelve M3). The
inherited state antenna count of 17 is stale and is not used for acceptance.

Fresh slow setup is **−0.701167144 ns / eight paths**, TNS **−1.980207165 ns**.
All three corners have zero slew/fanout/hold violations, but two SRAM output
capacitance failures remain: DOUT11 **0.066202 > 0.064000 pF** and DOUT9
**0.065650 > 0.064000 pF**. Fast worst hold is **+0.036587734 ns**.
The worst setup path is CPU `_1254_/Q` to `_1204_/D`; the other seven are
`ui_in[2]` to `uo_out[2,5,1,7,6,4,3]`. These are actual unfilled extracted
results, not closure. Candidate4 does not pass the gates for fill or precheck.

### Reproducibility, source differences and checks

`source/` freezes the incoming source; `candidate-global-v5/` freezes the exact
helper and tests used by the mesh/dense preparation. The pinned image remains
`ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`.
All CL native containers run sequentially, detached, network-disabled, with
**2 CPU / 6 GiB RAM / 6 GiB memory+swap / 512 pids**, without a lifetime timeout.
Only target outputs are writable. Old results and failed attempts are retained.

`result/mesh-measured-evidence.json` freezes the current canonical comparison
and records the completed mesh container exit0/no-OOM plus actual metrics.
Four canonical files differ from the routed snapshot: `protocol_emulator.sv`,
`pe_cpu32.sv`, `br_brick.sv` and `tt_um_protocol_emulator.sv`. Their opt-in cascade
changes are **not automatically considered equivalent** merely because the
new default is off. The physical candidate stays isolated; no current-production
signoff claim is made.

`final-validation-v3/commands.json` records all seven scoped checks passing:
Python compilation, **171 staged tests (13 optional skips)**, **62 physical-config
tests**, Ruff format/lint, strict mypy and scoped whitespace checking. The
16 lower-metal tests cover global-input rejection, exact names, unchanged
non-selected guides, original-grid access/strips/connections and restoration.
The helper hash is
`2655e6d0655a4f8201b331a8b498cd291b26168168b70b6e3bb7bc4a2088a3f2`;
the test hash is
`ed4da9ac4e0dae7177058aae20a979915aea100a2a541b886ced0b8dfaccb3fb`.

`signoff-dense.py` is prepared but not yet executed. It gates fresh antenna,
DRC, independent physical checks and all-corner setup/hold/slew/cap/fanout,
records current-source differences, refreshes the native antenna counters and
then resumes the unchanged native signoff flow. `precheck.py` and
`launch-precheck.py` are also prepared, not claimed as validated native results:
they require successful filled signoff, use that candidate's **`pnl`** netlist,
frozen `info.yaml`, fresh terminal export, full DEF/GDS invariance and the real
pinned precheck. BL's old 10/10 result cannot qualify any CL candidate.

## Latest CK evidence — actual lower-metal protection, not integrated signoff

**No accepted outer detailed route, filled signoff or fresh submission precheck.**
CK adds a tested, explicit lower-metal guide capability and demonstrates actual
Metal3 diffusion protection on all five CI offenders. The fresh native detailed
route completes at DRC0 but has **six different antenna offenders**, so it is not
promoted. BL's historical real precheck remains 10/10 applicable checks on its
separate experimental submission; it does not qualify CK or the production flow.

All CK artifacts are under `target/physical-audit/current-host-ck-20261215/`.
`source/` freezes the incoming source before changes; `candidate-v3/` freezes the
retained implementation and tests. Actual routing uses the immutable CA config,
its exact canonical-source manifest and CI's frozen routed ODB. It never reads
concurrently edited root RTL. No canonical RTL, tool/PDK pins, default physical
configuration, 10.4 ns clock, fixed 1724.16 × 710.64 µm die, U topology, eight
nibbles, one SRAM, 500/100 µm first-origin bounds or 85% capacity guard is changed.
The experimental PDN, reservations and regional rebudget remain target-only.

### Retained explicit capability and native proof

`lower_metal.tcl` exposes `physical_lower::prepare <exact-net-list> <output>`.
It prevalidates exact ordinary signal nets, rejects ambiguous/pattern-expanded
selections and existing output evidence, and checks existing native diodes without
inventing a requirement that every selected net contain one. Native selected-net
GRT creates M2–M3 guides while non-selected guides and all cells remain unchanged.
`.before` and `.raw` preserve the native evidence. Because this PDK changes GRT's
pitch from 7.2 µm at M4 to 6.3 µm at M3, the final guide is snapped to the original
native GCell grid; M1 pin-access rectangles are split into individual original
GCells. Router commands and the M4 runtime ceiling are restored on success/failure.
This API is **not enabled by default** and is not an antenna waiver.

`result/native-capability.json` and `result/capability-v3.log` prove the retained
helper actually executes in the pinned native tool: exactly five selected nets,
24,910 total guides, all non-selected guides unchanged and all **25,014 cell
coordinates unchanged**. Original-reference maximum motion remains
**30.24/30.24 µm**; fresh VPWR and VGND checks pass. Guide generation itself is not
a routed result and its inherited timing/antenna metrics are not authoritative.

`lower-grid-route.py` reloads the frozen CI ODB in a fresh process, rips up ordinary
wires only, reads the validated guide file and performs full native DRT under the
unchanged M4 ceiling. Native DRT cannot consume a partly routed database; selected
wire ripup alone is insufficient. The final native DRC iteration sequence is
16,175 → 11,002 → 10,442 → 1,348 → 128 → 28 → 6 → 6 → 2 → 2 → 2 → **0**.
There is no new diode insertion or cell movement in this route.

Fresh verbose `check_antennas` reports in `runs/final-native-check/net*.rpt`
show **Metal3 diffusion-adjusted required ratios**, rather than CI's unprotected
200 limit. This is actual routed connectivity evidence, not an inference from
guide geometry or simply from omission in a violation list:

| Original net | CI failing M3 ratio / limit | CK maximum M3 cumulative ratio | CK native M3 required ratio |
| --- | ---: | ---: | ---: |
| `net71` | 265.38 / 200 | 266.63 | 14,136 |
| `net647` | 205.00 / 200 | 99.73 | 14,136 |
| `net757` | 231.32 / 200 | 227.72 | 28,272 |
| `net3237` | 207.05 / 200 | 199.35 | 56,544 |
| `net6072` | 321.56 / 200 | 486.49 | 120,924 |

`net71` has no native antenna diode; connected driver diffusion can provide the
protection. No rule value, gate area, geometry or checker is patched.

### Exact remaining antenna and extracted timing blockers

Both `runs/lower-grid-route/lower-antenna.rpt` and a fresh independent
`runs/final-native-check/antenna.rpt` report these six violations, all with the
unchanged limit 200:

| Net | Victim | Layer | Ratio |
| --- | --- | --- | ---: |
| nibble6 `op_m[3]` | `wire72/A` | M3 | 258.68 |
| nibble6 `reg_view[25]` | `hold5918/A` | **M2** | 244.18 |
| `net72` | `brick.cpu.u_core._1093_/A` | M3 | 217.30 |
| `net95` | `brick.cpu.u_core._1071_/A` | M3 | 225.70 |
| `net305` | nibble0 `_0898_/A1` | M3 | 202.38 |
| `net6168` | nibble2 `_0612_/B2` | M3 | 227.65 |

A full reroute can change unrelated detailed wires despite preserving their
global guides. Repeating the same ripup loop is not closure. In particular the
M2 victim needs diffusion connected at M2 or an actual split of its exposed wire;
merely moving a guide to M3 cannot prove protection at M2.

`result/independent-lower-route.json` records an exit0 independent native audit:
all insertion histories, first origins, ownership, capacity, placement, exact
210 original rows/eight obstacles, lower-PDN geometry and both fresh grids pass.
Its `INDEPENDENT_ACCEPTED_VIEW_PASS` marker names a physical audit, **not outer
route acceptance**. Maximum original-reference motion is still 30.24/30.24 µm.
The audit uses BI's independent checker, not the production acceptance method.

`result/lower-route-extraction.json` contains actual native RCX and three-corner
STA on this exact **unfilled/unaccepted** route. The slow result is
**−0.801378542 ns**, five setup violations, TNS **−1.291651267 ns**; two are
register-to-register. Fast worst hold is **+0.052352735 ns**, with no negative
hold slack in any corner. The failing paths are `_1253_/Q` (`dly_n[3]`) to
`_1204_/D` (−0.801379 ns), the same start to nibble7 `_1212_/D` (−0.020189 ns),
and `ui_in[7]` to `uo_out[5,2,7]` (−0.227944/−0.154270/−0.087869 ns).
The main internal path still traverses nibble5 carry logic and nibble7 zero logic.

Slow SRAM `A_DIN[7]` slew is **0.598861 > 0.595200 ns**. SRAM `A_DOUT[11]`
capacitance is **0.068925 > 0.064000 pF** (one cap violation in every corner).
Clock leaf37 retains **fanout9 > 8**; its ninth load is a real native diode, not
a removable reporting artifact. Exact reports are under
`runs/final-native-check/2-OpenROAD.STAPostPNR/`. Inherited route metrics (including
the old antenna17 count) are not substituted for fresh antenna6 or fresh STA.
There is no filled Magic/KLayout/LVS or new precheck claim for CK.

### Separate bounded native sizing diagnostic

This probe starts from CI's exact extracted ODB/SPEF, **not CK's lower-guide
route**. Its results cannot be combined with CK's antenna results as closure.
The first attempt upsizes the SRAM driver before native setup optimization and
fails `EST-0104` (inconsistent estimator state). `native-sizing-ordered.py` instead
enables incremental GRT estimates, loads the matching immutable SPEF for all
three corners, runs native setup repair first, and only then performs the direct
replacement and clock-branch insertion. It rebuilds all routing estimates before
reporting the changed design. The corrected native step exits **0**.

The bounded setup command uses `-setup_margin 0.5 -repair_tns 100 -max_passes 100
-max_iterations 15`, with cloning, removal, downsizing, buffering and last-gasp
operations skipped. The 0.5 ns value is an internal optimization target, not a
relaxed timing constraint. Native repair performs **six upsizes and nine pin
swaps**; it warns `RSZ-0062` and ends with provisional optimizer WNS **−0.136 ns**.
The direct SRAM DIN7-driver replacement is `wire6027` → `sg13cmos5l_buf_4`.
Native `insert_buffer` creates actual `clkbuf_eco_fanout6613` /
`clknet_eco_fanout6613` (the tool appends its index to the requested stems), moving
only bank7 storage `_630_/CLK` and `_663_/CLK` to a new `sg13cmos5l_buf_8` branch.
The native diode is retained. There are **25,015 cells**, one more than CI.

Each change retains all old first origins and records a new origin only at first
native observation. Both same-origin legalizers complete; initial negotiation
leaves one unresolved cell, then the required diamond finishing pass resolves
it. Final native placement, ownership/capacity/outlines and both fresh grids
pass, with maximum original-reference motion **30.24/30.24 µm**. Rebuilt GRT has
zero congestion and reports estimated slow setup approximately **+0.68 ns** and
no electrical violators. Those are **GRT estimates, not fresh extracted timing**;
the negative optimizer result and positive rebuilt estimate are deliberately
not substituted for routed signoff. The emitted diagnostic state drops stale
SPEF/SDF/LIB. No reroute, final hold validation, filled signoff or precheck has
been run on the resized branch; no sizing policy is promoted to the default.

`result/independent-sizing-exact.json` records the final independent native audit
exit0: all 25,014 old first origins are retained, the sole new buffer has its
first native origin, 25,015 cells pass independent ownership/capacity/placement,
all 210 rows/eight obstacles and both grids pass. Actual native input-load
counts are **8 on the original leaf and 2 on the new branch**, with `ANTENNA_34`
still connected. The exact SRAM-driver and clock-buffer masters are checked.
Two earlier audit adapters remain as failures: one assumed unsuffixed native
names, the other substituted an `INPUT` placeholder inside a direction test.
The final adapter scopes substitution to braced placeholders and checks the
actual suffixed names; no physical predicate or native result is waived.

### Validation, reproducibility and acceptance boundary

The pinned image remains
`ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`.
Every CK native task is detached and finite, network-disabled, limited to **two
CPUs / 6 GiB RAM / 6 GiB memory+swap / 512 pids**, with only its target output
directories writable. Tasks run sequentially, without an overarching timeout;
launch receipts retain exact argv, frozen source manifests and container exits.
All CK containers have exited; the final extraction/sizing sequence and final
independent sizing audit exit0, with no OOM. No failed experiment or prior result is deleted or overwritten.

`final-validation/commands.json` records seven successful commands: compilation,
**165 staged tests (13 optional skips)**, **62 physical-config tests**, Ruff
format/lint, strict mypy with explicit package bases, and scoped whitespace
checking. `postdoc-validation/commands.json` repeats the same seven checks after
local documentation updates and verifies all retained source hashes. The ten new lower-metal tests cover exact selection, rejection before
mutation, preserved non-target guides, native-grid pin access, native-command
restoration and unchanged layer ceiling. These unit tests do not replace the
actual native capability, routing, antenna, extraction and independent audits.
Retained implementation hashes, also matched against frozen `candidate-v3/`:

- `lower_metal.tcl`: `d4bb02c76ae3e31e658aa9daa0acdbe126883ab764687445676bade065806e1c`
- `test_lower_metal.py`: `62ad343f45e0da53d6ab3046fd9f2c801f81f275acc6854fab23d1254142528a`

Key artifact paths relative to the CK root:

- `result/native-capability.json`, `runs/native-capability-v3/lower.guide` and
  its `.before` / `.raw` counterparts: retained helper proof.
- `result/lower-grid-route-state.json`, `runs/lower-grid-route/lower.drc` and
  `lower-antenna.rpt`: completed **internal diagnostic** route, not acceptance.
- `result/independent-lower-route.json`, `runs/final-native-check/`: independent
  physical checks, fresh per-net antenna reports, actual RCX and three-corner STA.
- `result/native-sizing-ordered-state.json`, `runs/native-sizing-ordered/`:
  separate unrouted sizing diagnostic, complete history and native reports.
- `result/independent-sizing-exact.json`, `runs/independent-sizing-exact/`:
  independent sizing origin/ownership/placement/PG/fanout proof.
- `result/final-sequence.json`: extraction and corrected sizing task exits.
- `final-evidence.json`: immutable-input verification, retained hashes, container
  limits/exits, explicit fresh-STA metrics and **no integrated signoff claim**.

The next integrated attempt needs an actual M2 solution for `hold5918/A`, closure
of the other five new antenna victims, then one combined physically legal route
and fresh extracted setup/hold/slew/cap/fanout checks before fill and precheck.
There is not yet evidence that an RTL change is necessary; no exact-equivalent
RTL change is requested by this workstream.

## Latest BN–CJ evidence — strict electrical guards and native repair integration

**There is still no integrated signoff pass.** The immutable BL real submission
precheck remains a 10/10 applicable-check pass, not timing/antenna/Magic
qualification. New full continuations are separate candidates, not replacements
for BL's submission or reports. No RTL, die, clock, uncertainty, hold constraint,
500/100 µm first-origin limit, 85% regional capacity or PG guard is relaxed.
The production plan/grid is unchanged; the shared-region rebudget, lower-metal
PDN, macro-boundary routing reservations and terminal export remain target-only.

### Actual extracted path and two material physical candidates

The original BK extracted slow path is inspected before changing repair policy.
BN's native repair retains the 10.4 ns clock and existing margins, enables
post-GRT setup repair for all endpoints, and uses 20% slew/cap repair margins.
GRT/DRT antenna repair uses actual native diodes, five iterations and a 30%
repair ratio margin, not a changed antenna rule. The second BR/BW candidate
additionally removes redundant pre-CTS buffers and lets native repair determine
wire-length buffering (`DESIGN_REPAIR_MAX_WIRE_LENGTH=0` and its GRT equivalent).
The zero selects the native computed wire optimum, not disabled electrical
checking. BR is a bounded prefix integration, not completed routing/signoff.

BN independently inspects all four actual BK Magic marker geometries. They
occur at SRAM lower-metal boundaries: M2.f twice, M3.f once and M2.e once.
Target-only 0.70 µm M2/M3 boundary reservations address the actual 0.600 µm
wide-metal spacing rule. The lower M2 barrier leaves a 2 µm macro pin-escape
channel. BO's initial rectangular reservations overlap existing PG extensions;
fresh native `PSM-0069` correctly rejects them. BQ subtracts actual native PG
geometry plus a 10 nm exclusion from eight desired rectangles, producing 25
actual rectangles. Both grids and independent outline/ownership checks pass;
that is not a DRC certificate and does not promote the PDN.

BQ completes three native-DRC-zero detailed routes, then fails native
**diamond search** after its third diode batch on existing `ANTENNA_9`.
The initial unflagged call uses negotiation, but later unflagged calls silently
retain diamond mode; CE isolates this pinned native state behavior below. Its raw origin
and unchanged position are `(350.880,672.840)` µm; owner is shared and shared
utilization is 57.48%. This is a legalizer repacking failure, not insufficient
whole-region capacity. BQ has **no accepted DRT `state_out.json`**. Its completed
routing intermediates are explicitly diagnostic only.

BW independently completes three native-DRC-zero route passes. Native repair
inserts 61, 24 and 17 diodes; the first two batches pass both same-origin
legalizers with maximum motion 3.84/7.56 µm. The third initial call, which
actually retains native diamond mode rather than negotiation, fails
`delaybuf_0_clk` (`DPL-0017`). BW exits 1 on 2026-12-15 15:54:38 UTC, with **no
accepted DRT output, filled signoff or fresh submission precheck**.

### Focused retained legalizer correction and independent native proof

For the current TT wrapper's **nested `OpenROAD.DetailedRouting` diode repair
only**, `physical_config.py` requests native incremental negotiation,
then retains the existing incremental-diamond finishing pass. Other TT
boundaries still request full negotiation; CTS and bare-brick choices are
unchanged. **Only the first pair is proven to select those two algorithms.**
The pinned native diamond choice is sticky within a process, so this policy
alone does not qualify repeated nested legalization. There are no
cell-name exceptions, coordinate setters, origin resets, protected arbitrary
instances or wider bounds. Both original displacement audits, native legality,
connectivity-derived ownership, inventory/capacity/outlines and both fresh PG
checks remain mandatory.

BZ's finite native third-batch counterpart proves both legalization passes and
an independent all-three-Liberty-corner audit. It reproduces every pre-existing
coordinate/owner and the 14 violations/15 native diodes, but two genuinely new
diodes, `ANTENNA_83/84`, swap adjacent raw positions. It is explicitly **not an
identical replay** of BQ. Both the original BQ reference and actual counterpart
raw map are retained and checked: original-reference maximum motion is
26.88/37.80 µm; actual-counterpart raw maximum is 15.36/3.78 µm. All 210 original
rows/eight obstacles, native legality, outlines/capacity and fresh grids pass.
This is placement-only diagnostic evidence, not routed acceptance. Earlier
replay identity, read-only-path and mismatched-assignment-proof failures remain
preserved and are not called passes.

CA freezes the final implementation and starts a full continuation from BQ's
**accepted post-GRT `state_out.json`**, not any rejected/intermediate ODB.
There is no `to=` stop. It completes three native-DRC-zero routes and inserts
39, 17 and 15 real diodes. The first two batches pass both strict placement
passes, same-first-origin motion 20.16/37.80 µm, native legality and fresh PG
checks. At 17:15:13 UTC the third initial call fails `ANTENNA_9` with
`DPL-0017`. Its log says diamond search, despite an explicit false native
diamond argument. CA exits 1 with **no accepted DRT output, new filled signoff
or new submission precheck**. Its diagnostic intermediate is not promoted.

Fresh generated configs also force `MAX_SLEW_VIOLATION_CORNERS=["*"]` and
`MAX_CAP_VIOLATION_CORNERS=["*"]` **after external TT settings merge**. Native
checker defaults otherwise match no corners. CA's actual negative regression,
without selector overrides, rejects BK's measured five slow-corner slew
violations and one capacitance violation in each corner. This closes a checking
hole, not the electrical violations themselves. Old generated configs remain
immutable and require explicit supplementary electrical checks.

### Diagnostic extraction and native ECO — not signoff evidence

CA performs real native nominal RC extraction and all-three-corner STA on the
completed, **unaccepted/unfilled** BQ route2 and BW route1 intermediates solely
to distinguish buffering/mapping effects from estimates:

| Diagnostic view | Slow setup (ns) | Setup violations | Slow slew/cap | Worst hold (ns) |
| --- | ---: | ---: | ---: | ---: |
| BQ route2 | −2.209810 | 61, TNS −47.163554 ns | 0 / 2 | +0.093681 |
| BW route1 | −2.159295 | 95 | 56 / 10 | +0.021814 |

These are not accepted main-flow measurements. BQ cap count is two in every
corner; BW cap count is ten in every corner, and its fast/typ slew counts are
2/11. Aggregate electrical metrics are maxima, not corner-count sums.
BQ's two cap offenders are
SRAM `A_DOUT[11]` (0.068077 pF) and `[8]` (0.065535 pF), both above 0.064 pF.
BQ has a clock-leaf fanout 9 versus limit 8. The actual BQ worst path starts
`brick.cpu.u_core._1269_` (EX/MEM writeback control), crosses fanout467/466,
operand select, nibble0 carry prefix, `cy[1]/cy[2]`, nibble2 ALU/shift and
`result_zero`, then ends at shared flag register `_1204_`. It has 37 cell arcs,
11.901165 ns cell delay and 0.112718 ns explicit-net delay; eight buffer arcs
contribute 3.210538 ns. Cell delay includes extracted load/slew effects, so
this is not a zero-wire or logic-only decomposition. Nibble2 `nor4_1` alone
contributes 1.622555 ns; the library has an eligible stronger `nor4_2`.

The target-only native ECO prototype preserves every old first origin and adds
new ones only at first native observation. It first exposes stale native GRT
pin trees (`RSZ-0074`) if ordinary detailed wires are retained. Ripping up only
ordinary wires and rebuilding actual guides fixes that; PG is untouched.
Without enabling native incremental global-route parasitics, the optimizer
reports `EST-0027` wire-load fallback, so its provisional +0.021 ns is **not
closure evidence**. That placement nevertheless passes independent histories,
all-corner ownership, legality, exact restored rows/obstacles and PG, with
25.44/30.24 µm maximum original-reference motion.

A separate corrected probe enables `estimate_parasitics -global_routing` before
loading the immutable original extracted SPEF. There is no `EST-0027` fallback.
Native setup repair makes 127 upsizes, 61 pin swaps and 48 buffers, but still
warns `RSZ-0062` and reports provisional **−0.061 ns** optimizer WNS. Both
legalization passes and the independent audit pass: 24,792 cells,
13.44/22.68 µm maximum motion, complete first-native histories, unchanged
210 rows/eight obstacles and both grids. No ECO capability/configuration is
promoted, and neither estimate is called freshly extracted timing. A clean
accepted routed seed, bounded native ECO, rerouting and fresh extraction are
required before deciding whether RTL changes are necessary.

A real **filled/tapped** diagnostic DRC on BQ's unaccepted route2 reports
**Magic DRC0**: all four original macro-boundary markers are gone. The full
native CMOS5L KLayout deck also completes with **DRC0** (425.61 s, completion
16:24:53 UTC). This is separate from accepted signoff and from BL precheck;
neither the diagnostic input nor the experimental PDN is promoted. No result
is inferred from the earlier unfilled 1,550-NW.b report.

### CC final target-only native ECO candidate from accepted BK routing

CC starts from BK's **accepted detailed-routing state**, not BQ/BW diagnostic
intermediates. It performs new native RC extraction on exactly that unfilled
ODB and three-corner STA before changing anything. The fresh slow result
reproduces BK's −3.313411 ns / 67 setup violations. It then adds the PG-aware
25 macro-boundary reservations and runs a target-only native ECO prototype:
ordinary-wire ripup, real GRT, incremental GRT estimates enabled before loading
that exact matching immutable SPEF, native electrical/setup/hold repair, strict
same-first-origin legalization, legality/outlines, both fresh grids, and fresh
guides after every actual cell/coordinate change.

Native setup repair makes **148 upsizes, 59 pin swaps and 83 buffers**, with
`RSZ-0062` and provisional optimizer WNS **−0.071 ns**. No hold buffer is needed
in that estimate. Both legalizers and the independent all-corner/native-history/
row/ownership/capacity/PG audit pass, with maximum original-reference motion
**15.36/18.90 µm**. `EST-0027` is a hard prototype failure; it is absent. Old
SPEF/SDF/LIB views are invalidated after ECO rather than passed off as data for
the changed netlist; inherited metrics are not rewritten. The strict production
factory runs full detailed routing onward, **without a `to=` stop**. CC completes
two native-DRC-zero routes and passes both legalizers after 23 and 18 inserted
diodes; the second pair actually uses sticky diamond twice. It is intentionally
stopped during the third route at 18:06:17 UTC (Docker exit 137, not OOM), freeing
its 2 CPUs/6 GiB for independently audited CG below. This is neither a completed
nor a naturally failed full flow. CE continues the same ECO netlist with corrected
native process lifetime. The exact inspection, stop command and allocation reason
are in CG's `result/resource-reallocation.json`. No accepted CC DRT, filled
signoff or CD precheck exists. The prototype is not promoted, and no RTL changes.

CE's separate real extraction of CC's completed **unaccepted/unfilled route0**
measures slow setup **−1.527091385 ns**, 54 setup violations (44 register-to-register),
TNS **−23.942878580 ns**, and fast worst hold **+0.052186312 ns** with no hold
violations. Capacitance violations are zero in every corner; slew counts are
fast/slow/typ **0/3/1**. SRAM slow slews are `A_ADDR[2]` 0.745238 ns, `A_DIN[4]`
0.620818 ns and `A_ADDR[5]` 0.598572 ns, each above 0.595200 ns. Clock leaf37
still has fanout9 versus limit8. This is diagnostic, not accepted route/signoff.
The initial extraction adapter completes native RCX but fails JSON serialization
of Decimal metrics; a separately named STA continuation consumes that exact
completed extraction and writes through the native serializer. Both logs remain.

The freshly extracted worst path starts `brick.cpu.u_core._1282_` (MEM/WB
forwarding/register-select control), traverses nibble0 operand select/carry prefix,
`cy[1]/cy[2]`, nibble2 ALU and `result_zero`, ending at shared flag register
`_1204_`. Its 40 cell arcs contribute 11.305458 ns, including 12 buffer arcs /
3.627382 ns; explicit net arcs add 0.110826 ns. Cell arcs include extracted
load/slew effects, not zero-wire logic delay. The remaining nibble2 `nor4_2`
contributes 0.887214 ns and is already the library's strongest NOR4. Several
`buf_1` stages drive approximately 66 fF and cost approximately 0.4 ns each.
The much better provisional optimizer WNS is therefore not timing closure.

### CE native algorithm-state root cause and context-isolation prototype

CE's finite one-core native test starts from BZ's legal placement-only
counterpart, without setting any cell coordinates. It calls incremental
placement, incremental-diamond placement, then incremental placement again.
An execution trace at the real SWIG entry records diamond booleans **0, 1, 0**;
the actual native algorithms are **negotiation, diamond, diamond**. All three
calls retain the same first map, have zero displacement and pass native
placement. This is a tool-state diagnostic, not routing/signoff acceptance.

The published `26Q4` `src/dpl/src/Opendp.cpp:141` contains
`use_diamond_legalizer_ |= use_diamond_legalizer`; the SWIG wrapper passes the
boolean unchanged. The native trace independently demonstrates this behavior
in the pinned binary. No vendor source, binary or tool pin is modified, and
`set_extra_dpl_cmd` is not misused as a reset. Exact downloaded bytes, the
native procedure body, argv and actual log are retained under CE.

A second finite native regression runs **two fresh processes / four native
placement calls** on the same legal diagnostic fixture. Each process selects
negotiation then diamond, retains 26.88/37.80 µm same-original motion, and passes
native legality, outlines/capacity and both fresh PG checks. Its first-origin
map is byte-identical across processes (SHA256
`84272b19730fd9d8c55e22e6b42931f83f82ed9adeaccb07588a0dcee1989cdf`).
The first harness attempt fails because it omits the displacement environment
variables required by ownership assignment. A separately named corrected
harness supplies the unchanged 500/100 limits; both receipts remain intact.
This validates process lifetime and original-map persistence, not routed
acceptance or the complete orchestration.

CE's separate **target-only** full continuation isolates each native antenna
batch into a fresh process, starting from CC's independently audited native
ECO state (itself from accepted BK routing), not a rejected detailed-route
intermediate. It copies the pinned DRT setup/route arguments and retains the
five-batch repair budget, seed42, native diode/routing flags, original native
physical wrappers, all same-first-origin displacement/ownership/capacity/
legality guards and fresh VPWR/VGND checks. Each process reads the preceding
complete first-origin map as data; old entries are never recaptured. Only
native new diodes receive their first observed raw origins. A complete
independent combined-history/ownership/row/PG audit and actual native
antenna0/DRC0 are required before the outer DRT result may continue to the
unchanged full native fill/extraction/signoff sequence. Internal worker states
are not final accepted DRT/signoff results. CE completes **all six internal
routes and all five diode batches**, each with native routing DRC0. Fresh
antenna counts after routes0–5 are **16, 12, 14, 15, 9, 5**; native diode batches
are **23, 12, 14, 15, 9**. Every batch now actually selects negotiation then
diamond, passing the unchanged original-origin/native/ownership/capacity/PG
guards. The independent complete five-batch history/rows/PG audit passes,
24,878 cells with maximum original-reference motion **30.24/18.90 µm**.
CE naturally exits 1 at **21:33:54 UTC**, not OOM: the unchanged five-batch
repair budget is exhausted with five antenna violations. There is **no accepted
outer DRT state**, filled signoff or CF submission precheck. No production
capability/configuration is promoted. CF's prepared export/precheck recipe
requires the completed independently audited antenna0/DRC0 outer DRT and
actual filled/streamed/IR outputs; it cannot consume these diagnostic workers.

Commands executed for the diagnostic and full candidate:

```sh
python3 -B -m py_compile target/physical-audit/current-host-ce-20261215/launch-mode.py
python3 -B target/physical-audit/current-host-ce-20261215/launch-mode.py
python3 -B -m py_compile target/physical-audit/current-host-ce-20261215/context-flow.py target/physical-audit/current-host-ce-20261215/launch-context.py
python3 -B target/physical-audit/current-host-ce-20261215/launch-context.py
```

CE records the exact before/after resource allocations: CC is reduced to
2 CPUs/6 GiB before CE receives 2 CPUs/6 GiB. Both jobs remain finite detached,
network-disabled processes, with no overarching Docker timeout. The source and
PDK stay read-only; writable paths are narrowly rooted in their target runs.

### CG stricter-margin native ECO and second context-isolated full candidate

A bounded second native ECO starts from exactly CC's accepted-BK + PG-aware
obstruction seed and the matching immutable original extracted SPEF. Its only
optimization changes are **1.75 ns internal setup-repair margin**, **40% slew
margin**, and the retained 20% cap margin; the actual 10.4 ns clock, 0.25 ns
uncertainty and all hold/signoff constraints stay unchanged. Native setup repair
makes **532 upsizes, 193 pin swaps and 254 buffers**. It still warns `RSZ-0062`
(58 endpoints miss the tighter optimization target), reporting provisional
**+0.164 ns**, not fresh extracted closure.

Both native legalizers and the independent complete-history/ownership/capacity/
restored-row/PG audit pass. Maximum original-reference motion is
**411.36/37.80 µm**, within unchanged 500/100 µm. CE's separate
`result/independent-margin-eco.json` records the successful independent check;
`result/margin-inputs.json` fingerprints the actual script, seed, SPEF and exact
overrides. No ECO/configuration/PDN capability is promoted.

CG starts its full fresh-process-per-batch continuation from that audited state.
It retains the same five-batch budget and all native/original-origin/independent
route gates as CE. CG completes **all six internal routes and all five diode
batches**, each with native routing DRC0 and successful negotiation→diamond
same-origin legalization. Antenna counts after routes0–5 are **21, 13, 3, 5,
7, 7**; inserted-diode batches are **21, 14, 3, 7, 7**. Final original-reference
motion is **41.28/30.24 µm**. The final independent five-batch audit also
passes all 25,028 cells, all 210 original rows/eight obstacles, regional
ownership/capacity, native placement and both fresh grids; its fresh antenna
report independently reproduces seven violations. CG naturally exits 1 at
**22:10:37 UTC**, not OOM,
with seven antenna violations after exhausting the same repair budget.
Internal worker states are **not accepted final routing**. CH's prepared
export/precheck recipe is blocked by the missing antenna0/DRC0 outer route,
not run against diagnostic workers or reused BL masks.

```sh
python3 -B -m py_compile target/physical-audit/current-host-cg-20261215/context-flow.py target/physical-audit/current-host-cg-20261215/launch-context.py
python3 -B target/physical-audit/current-host-cg-20261215/launch-context.py
```

CG intentionally stops only CC after checking its exact command and the successful
second-ECO independent proof. CE and CG each have 2 CPUs/6 GiB, with narrow target
writes, read-only source/PDK and disabled network. There is no Docker timeout.
The parent buildkit and unrelated containers are untouched.

CG's completed **internal, unfilled route0** is separately extracted with actual
native RCX and all-three-corner STA inside its existing cgroup. It measures slow
setup **−0.755664885 ns / 10 violations**, no setup failures in fast/typ, and
fast worst hold **+0.053594242 ns**, with no hold violations in any corner. Slow
SRAM slews remain `A_ADDR[2]` 0.759305 ns, `A_DIN[4]` 0.625405 ns and `A_ADDR[5]`
0.599086 ns against 0.595200 ns; fast/slow/typ slew counts are 0/3/1. SRAM outputs
`A_DOUT[8]` 0.066915 pF and `[11]` 0.065481 pF exceed 0.064000 pF; cap count is
two in every corner. Clock leaf37 still has fanout9 versus limit8. This is a real
improvement, **not closure or accepted routing/signoff**.

CG's actual worst path starts `_1280_` (MEM/WB register-select bit0), enters
nibble4, crosses the carry prefix into nibble7 and `result_zero`, then ends at
flag register `_1204_`. Its 39 cell arcs / 10.488117 ns include 11 buffer arcs /
2.617829 ns; explicit net arcs add 0.160406 ns. A residual `rebuffer6543` `buf_1`
drives 0.131569 pF and contributes 0.685295 ns; nibble7's `nor4_2` contributes
0.544242 ns. These load-dependent arcs do not prove the RTL intrinsically cannot
meet 10.4 ns. The probe's native `repair_design` reports 21 slew / 3 cap targets
but makes **zero resizes / zero buffers**; setup repair does make the recorded
532/254 changes. Increasing its internal margin alone is not an SRAM repair.
Native published repair sources are retained for diagnosis, not patched.

A possible parent-authorized RTL proposal is to precompute each nibble's
arithmetic-zero for carry0/carry1 and logic-zero in parallel, then late-select
by actual carry and `fn[2]`, keeping `f`, group generate/propagate and every
pipeline/state boundary unchanged. CE's binary mathematical check covers all
**4,096** operand/function/carry combinations with zero mismatches. It is **not
formal or RTL equivalence, mapped timing, or an implemented change**; no RTL is
written. The completed physical attempts do not establish that an RTL change
is necessary: substantial load-dependent buffer delay remains.

### CI supported global jumpers — real geometry limitation, not a waiver

Independent fresh native antenna reports reproduce CG routes0–3 counts
**21, 13, 3, 5**. Each immediately previous offender set is repaired, but full
signal rerouting exposes a different set. The actual reports and net-set
comparison are in CG `result/antenna-{analysis,offender-comparison}.json` and
`runs/diagnostic-antenna-analysis/`. This is not simply the original six nets
persisting without diodes.

A post-DRT `repair_antennas -jumper_only` probe leaves five antenna violations,
inserts no cells and preserves all 25,014 cell coordinates/PG. Published
`26Q4` `GlobalRouter.cpp:775–776` explicitly skips jumper insertion when
`haveDetailedRoutes(nets_to_repair)` is true. The first probe harness has an
incorrect StepDir and fails before the intended experiment; the separately
named corrected harness reaches the native call. Only the no-op diagnostic
process tree is intentionally stopped; CG's main flow continues. Both failed
harness evidence and `result/jumper-probe-intentional-stop.json` are retained.
No vendor source or pin is changed.

CI therefore makes a materially different, supported attempt from CG's
completed third worker, carrying all original first origins and actual native
insertion history from accepted BK→audited stricter ECO. It removes only
ordinary signal/clock routing, rebuilds real global guides, and runs native
jumper-only repair **before detailed routes exist**. Native repair inserts
**six actual jumpers on six nets** and reports global antenna0. An independent
coordinate comparison proves every one of the **25,014 cells unchanged**;
original-reference motion stays **30.24/30.24 µm**. Fresh ownership/capacity,
placement and VPWR/VGND checks remain mandatory, with Metal4 still the signal
ceiling. This does not change an antenna rule, netlist origin or PG shape.

The resulting real detailed route reaches native **DRC0**, but its fresh native
antenna report finds **five violations**, all Metal3 cumulative-area ratio:

| Net | Actual victim gate/pin | Measured ratio | Limit | Metal4 limit after diffusion is connected |
| --- | --- | ---: | ---: | ---: |
| `net71` | shared `_1090_/A`, `and2_1` | 265.38 | 200 | 14,136 |
| `net647` | imem bank2 storage `_391_/A`, `buf_1` | 205.00 | 200 | 14,136 |
| `net757` | imem bank5 storage `_504_/A`, `buf_1` | 231.32 | 200 | 28,272 |
| `net3237` | nibble6 ALU `_261_/A1`, `a221oi_1` | 207.05 | 200 | 56,544 |
| `net6072` | `wire6071/A`, `buf_1` | 321.56 | 200 | 135,096 |

Exact hierarchical names and layer-by-layer reports are in CI
`result/final-antenna-{offenders,layer-comparison}.json` and
`runs/01-native-global-jumper/final-antenna.rpt`. The Metal3 limit remains 200,
whereas Metal4 receives the diffusion-dependent allowance: diode connectivity
only protects those gates once the Metal4 connection exists. Increasing diode
count does not establish pre-Metal4 protection. Published
`RepairAntennas.cpp:1144–1165` requires `routing_level+2 <= max_routing_layer`
for native jumpers; Metal3→Metal5 is unavailable with the retained Metal4
ceiling. **The minimal next physical capability is to connect victim and diode
through Metal2/Metal3 before the long Metal3 exposure, or genuinely shorten/
split that exposure.** Another identical full-ripup diode loop is not an
established fix, and neither raising the layer ceiling nor suppressing checks
is used.

CI naturally exits 1 at **22:16:03 UTC**, not OOM. Its internal `state_out.json`
is **not an accepted outer route**. CF/CH/CJ are prepared separate export/
precheck recipes, but none is run: their mandatory antenna0/DRC0 outer-route
input does not exist. There is no new accepted fill, extracted signoff,
Magic/KLayout/LVS/IR or submission-precheck result for CE/CG/CI. The earlier
filled/tapped BQ diagnostic Magic0/KLayout0 and immutable BL real precheck
remain separate evidence, not substitutes.

Commands executed for the final attempts and bounded diagnostic collection:

```sh
python3 -B target/physical-audit/current-host-ce-20261215/audit-final-history.py ce
python3 -B -m py_compile target/physical-audit/current-host-ci-20261215/global-jumper-flow.py target/physical-audit/current-host-ci-20261215/launch.py
python3 -B target/physical-audit/current-host-ci-20261215/launch.py
python3 -B -m py_compile target/physical-audit/current-host-ci-20261215/final-native-evidence.py target/physical-audit/current-host-ci-20261215/launch-final-evidence.py
python3 -B target/physical-audit/current-host-ci-20261215/launch-final-evidence.py
```

The separately named final diagnostic container has **2 CPUs/6 GiB**, network
disabled, source/PDK read-only and only CI target result/runs/work writable.
It completes at **22:23:46 UTC**, exit0, not OOM. Both independent final-history
audits pass: CG has 24,976 old cells + 52 first-native diodes; CI has the same
24,976 old cells + 38 first-native diodes, **30.24/30.24 µm** maximum motion,
unchanged 210 original rows/eight obstacles and valid ownership/capacity/native
placement/both fresh grids. Fresh native antenna independently reproduces
**CG7 / CI5**. These diagnostic audit passes do not accept nonzero-antenna
routing. Exact commands/results are in CI
`result/independent-final-histories.json` and `runs/diagnostic-final-evidence/`.

Real nominal RCX and all-three-corner STA on the **unaccepted, unfilled CI**
route complete successfully as diagnostic tools, measuring:

| Corner | Setup worst slack (ns) | Setup violations | Hold worst slack (ns) | Hold violations | Slew / cap violations |
| --- | ---: | ---: | ---: | ---: | ---: |
| fast | +3.439208571 | 0 | +0.048734351 | 0 | 0 / 0 |
| slow | **−0.696808853** | **4** | +0.455610451 | 0 | **1 / 0** |
| typical | +2.060724982 | 0 | +0.201503153 | 0 | 0 / 0 |

Slow TNS is **−1.221400793 ns**. The one remaining SRAM slew offender is
**`brick.data_sram.u_macro/A_DIN[7]` 0.599175 ns > 0.595200 ns**. No output-cap
failure remains in this diagnostic view; that does not repair the earlier
CG route0 results or qualify a final filled view. Clock leaf37 still has
fanout9 > 8 in every corner. Actual slow setup failures are one register path
plus three harness input/output paths:

- `brick.cpu.u_core._1253_/Q` (`dly_n[3]`) → nibble5 control/ALU →
  `carry_g_prefix[5]` → `cy[6]/cy[7]` → nibble7 `result_zero` → shared flag
  register `_1204_/D`: **−0.696809 ns**.
- `ui_in[4]` → `uo_out[5]`, `[2]`, `[7]`: **−0.240695 / −0.169791 /
  −0.114106 ns**, respectively.

The freshly extracted worst path has **39 cell arcs / 10.335514 ns**, including
**11 buffer arcs / 2.885343 ns**; explicit net arcs add **0.144453 ns**.
Nibble5 `nor2_2` `_200_` drives **0.144271 pF**, costing **0.751531 ns**, and
nibble7 `nor4_2` costs **0.554457 ns**. This points to remaining real electrical
load/buffering opportunities rather than proving an unavoidable RTL limit.
The analysis checks its printed-arc sum against actual data arrival; exact
arcs and fresh corner metrics are in CI
`result/diagnostic-final-path-decomposition.json`. The three I/O setup paths
are separate obligations: an RTL zero-detection proposal alone cannot claim
to close them.

This is evidence collection, **not signoff or another physical candidate**.
The receipt/log are `result/final-evidence-launch.json` and
`result/final-evidence.log`; extracted state/reports are in
`result/diagnostic-final-extraction.json` and
`runs/diagnostic-final-evidence/02-diagnostic-openroad-stapostpnr/`.
The diagnostic container exits naturally; no own physical container remains
running. The parent's buildkit is untouched.

```sh
python3 -B -m py_compile target/physical-audit/current-host-ci-20261215/analyze-final-timing.py
python3 -B target/physical-audit/current-host-ci-20261215/analyze-final-timing.py
```

### Fresh final-source scoped validation and native integrations

CA's seven scoped validation commands all exit 0: four-file Python compile,
**155 staged tests / 13 optional skips**, **62 physical-config tests**, Ruff
format/check, strict mypy and scoped diff check. The final BN–CJ handoff reruns
all seven commands on the current root source, again **all exit0** (155 tests
in 2.588 s with 13 skips; 62 tests in 0.106 s). Fresh logs/argv/tool hashes are
in BX `final-validation/validation-{01..07}.log` and
`final-validation/validation-commands.json`. The collector independently
verifies all **23 top-level executable staged source/test files** byte-match
the tested immutable CA snapshot; no executable change is hidden by the
Markdown-only reconciliation. Native optional tests run
**13 cases: 11 pass, two explicit legacy four-bridge saved-state skips**; all
17 actual native tool commands are recorded. Current one-SRAM equivalents
are exercised separately, not substituted into incompatible legacy fixtures.

Fresh native reservation creation/negative lifecycle, exact release/placement/
both-grid checks, current-wrapper floorplan→PDN and reserved-placement→CTS
integrations, and the independent CTS audit all pass (5 recorded entries).
BU's initial independent BR pre-CTS adapter incorrectly expected restored rows
while reservation was deliberately active; that audit correctly fails. CA's
separate corrected replay uses the independent **reserved-site** audit and
passes ownership/raw-origin/PG plus actual missing-site/shadow accounting;
BU's failed receipt remains intact.

The pinned precheck **software** suite passes 15 cases with 52 explicit skips:
other-PDK cases and the pinned missing IHP5L Magic-LEF case. It is not a new
submission precheck. BY/CB export/precheck recipes refuse to start without a
unique **accepted** route, actual fill, KLayout streamout and IR state. They
retain original-route/fill audits, native terminal export, non-PINS DEF
invariance, recursive mask invariance, all-corner extracted electrical/timing
checks and separate real pinned TT precheck reports.

Exact argv/results are in each launch/validation JSON. Commands executed:

```sh
python3 -B target/physical-audit/current-host-ca-20261215/prepare.py
ulimit -v 1048576
taskset --cpu-list 0 python3 -B target/physical-audit/current-host-ca-20261215/validate.py
python3 -B target/physical-audit/current-host-ca-20261215/launch.py
python3 -B target/physical-audit/current-host-bw-20261215/launch.py
docker exec -d physical-current-host-ca-route-20261215 python3 -B /home/neo/dev/protocol_emulator/target/physical-audit/current-host-ca-20261215/native-tests-final.py
docker exec -d physical-current-host-ca-route-20261215 python3 -B /home/neo/dev/protocol_emulator/target/physical-audit/current-host-ca-20261215/native-saved-integrations.py
docker exec -d physical-current-host-ca-route-20261215 python3 -B /home/neo/dev/protocol_emulator/target/physical-audit/current-host-ca-20261215/precheck-tests-details.py
python3 -B target/physical-audit/current-host-bx-20261215/analyze-timing.py
```

Initial parallel BW/CA caps are 2 CPUs/6 GiB each; diagnostics share CA's cap.
After BW exits, CA grows to 4 CPUs/12 GiB. Before launching CC it shrinks back
to 2 CPUs/6 GiB; CC gets 2 CPUs/6 GiB. Exact inspections/update argv are in
CA `result/resource-update{,-after-bw}.json` and CC
`result/resource-allocation.json`. Native routing remains two threads. Jobs are finite detached, network-disabled containers, source/PDK
read-only with narrow target output mounts. No overarching Docker timeout,
source pin change, staging or commit is used.

Current executable SHA256 fingerprints:

```text
physical_config.py 99d7c08961248c371b2d93847174f62618a9ccd2dcf1afa2edb40c82192fadd6
physical.tcl e0208cf69a3c847dde2319df9a6f6acae2022d514bf62e19477f668342c2fe4e
eco_reservation.tcl 66a0f92b22dee68d93b4ce348feddbe59336eeb652f42bc25d9294800aaa61d4
plan.json 254f192510ba91427db1a3bf194bc750a7e1c807850caf59440ffb4666af4981
CA generated config ba241431a52b08d0175db0c0cce3e793572ed40a135119d07a77ffd3c4071238
CG resolved config 943d70c5120bb57aa9cd54be981ea394ab154b6670c01fea9a11c8708809526f
CI resolved config 762119a10cfec210c6b6667dc35bc8b55b011f3dcad1441edbfc9d790be9c540
PDK 1717-file manifest b52c50162ea43474eab72015f964537507280c8e5edaaa3964c001d07d27341a
```

Pinned runtime remains LibreLane 3.1.0.dev8 / OpenROAD 26Q4 / Yosys 0.70 /
Magic 8.3.706 / KLayout 0.30.13. The image digest is
`sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`;
PDK commit `e73adb4045731ddec21634146d536380057f6a26` and support-tools commit
`53ac72e47ea11d042505263ca35e0a7683d12a86` are unchanged. Fresh tool ELF/vendor
source fingerprints are in CA `result/tool-runtime-inventory.json`.

Final evidence is indexed under
`target/physical-audit/current-host-bx-20261215/evidence/`: source and frozen
executable comparisons, canonical RTL comparison, complete PDK manifest,
resolved configs/prototype scripts, actual native origin histories/reports,
command receipts, diagnostic versus accepted native stage states, explicit
outer-route rejection, immutable BL submission integrity, pinned precheck
source integrity and final container inspections. Diagnostic extracted timing
has its own index and is never put in the accepted full-flow timing list.
The collector verifies unchanged executable sources against the tested CA
snapshot and unchanged canonical RTL/PDK against BK; it does not promote a
prototype or turn native stage success into integrated signoff.

```sh
python3 -B -m py_compile target/physical-audit/current-host-bx-20261215/validate-final.py
ulimit -v 1048576
taskset --cpu-list 0 python3 -B target/physical-audit/current-host-bx-20261215/validate-final.py
git --no-pager diff --check -- scripts/librelane/staged
python3 -B -m py_compile target/physical-audit/current-host-bx-20261215/collect.py
python3 -B target/physical-audit/current-host-bx-20261215/collect.py
docker ps --format '{{.Names}} {{.Status}}'
```

## BG–BM evidence — reservation resolves displacement; real precheck passes

**Spatial ECO reservation resolves the placement blocker; strict detailed
routing completes and the filled candidate passes the real pinned Tiny
Tapeout precheck (10/10 applicable checks).**
There is still no integrated signoff pass: **the unchanged full flow exits 1
on four Magic DRC errors and slow-corner setup**; fresh antenna/electrical
checks also fail qualification. The full continuation has no `to=` stop; native
signoff and the separate submission-precheck outcomes are recorded below. No RTL, die, 10.4 ns
clock, timing margin, 500/100 µm raw-origin bound, 85% region guard, paired-byte
U, shared fetch, SRAM placement/halo/views/supplies or physical checker was
relaxed. The 60 µm shared-region rebudget and lower-metal PDN stay target-only.
The production plan/grid is unchanged. No staging or commit was performed.

### Two material reservation attempts and the measured integration cause

| Attempt | Concrete result |
| --- | --- |
| BG: real per-instance site padding | Three 0.48 µm sites on each side of 7,852 original shared/eFPGA cells. Padded row budgets are 70.0637%/79.1229%. Native legalization runs 547.45 s, leaves 194 violations, and strict displacement rejects `_451_` at **3.497/117.863 µm**. Raw/rejected ODBs are retained; no pass is inferred. |
| BH: spatial whole-row vacancies | Withhold every fourth complete real row, phase 1, in shared/eFPGA before fresh GPL. A hard-blockage-only model fails: **1,602** cells enter reservations, independently matching native `DPL-0004`. A cuts-only GPL has exactly the same **21,112 raw origins** as the unreserved run, SHA256 `24371c15fbea74aaba787deca8784299ebf1355e2557d5c522d65db20abf00f7`; that diagnostic is deliberately stopped, not completed. The correct dual representation—actual missing row sites for fenced DPL plus matching hard GPL density shadows—passes strict post-GPL and DPL. |

The combined policy withholds **61 segments**: **63,273.5712 µm² shared** and
**21,065.184 µm² eFPGA**. Remaining capacities are **188,349.2352/64,365.8400
µm²**, still subject to the unchanged regional limit. Original row count 210
becomes 271 split rows. Independent native-site accounting finds **606,533
active sites**, no invented/reoriented/overlapping rows, no occupied reserved
site and no change to the eight original obstacles. SRAM pin-access halo and
PG geometry are untouched.

Holding those vacancies through CTS is wrong: native CTS creates
`clkbuf_2_3_0_clk_regs` requiring **512.219/37.800 µm** movement, correctly
rejected. Releasing them immediately **before the first CTS/ECO insertion**
restores exactly all 210 original rows, removes only tagged shadows, and
independently proves all **21,189 existing cell coordinates unchanged**. Native
CTS then passes. This is a pre-insertion spatial budget, not post-capture
coordinate fixing, cell protection or an origin rewrite.

The first released post-CTS continuation inserts **2,751 hold buffers** and
passes raw displacement (**345.596/62.314 µm**), but native placement rejects
two blocked-pin sites: `brick.accelerator.port._1509__1149` and `wire184`.
The retained correction applies the same general incremental-diamond PG-pin
finishing pass already used after GPL/GRT and diode repair, now also after CTS
repair. It has no cell-name list, coordinate setter or new origin capture.
Both passes use the same first raw record; native legality and both fresh grids
must pass after the finishing pass. The accepted maximum is
**346.076/62.314 µm**. `first-raw.odb`, both observed ODBs and the append-only
`legalization-inputs.tcl-list` remain in the stage directory.

### Independent accepted evidence and retained capability

BI's independent checker does not call production ownership or displacement
routines. It checks actual electrical endpoints, passive load nearest-owner
selection over real sites, every loaded Liberty corner, first raw origins,
outlines, complete-row capacity, native placement, supply pins, fresh VPWR/VGND
connectivity, allowed PG layers and all **56 SRAM PG extensions**. Its lower-PDN
marker explicitly checks layer use/nonvia macro-obstruction intersections;
it is **not a DRC or final signoff certificate**.

| Accepted candidate view | Cells | Independent maximum x/y displacement (µm) |
| --- | ---: | ---: |
| Dual reservation, post-GPL repair | 21,189 | 326.400 / 66.125 |
| Dual reservation, detailed placement | 21,189 | 0 / 0 |
| Released CTS | 21,608 | 398.970 / 73.645 |
| Polished post-CTS repair | 24,370 | 346.076 / 62.314 |
| Post-GRT repair | 24,649 | 288.960 / 56.700 |
| Nested antenna insertion, 15 native diodes | 24,664 | 16.800 / 26.460 |

BI passes all six views, with independent reservation accounting before CTS and
exact original rows/obstacles after release. The earlier interrupted live audit
is not substituted for these completed checks. The failed unpolished post-CTS
view has no `state_out.json` and is explicitly skipped, not accepted.

`eco_reservation.tcl` retains the tested lifecycle as an explicit integer
`physical_target.eco_row_reservation=1` capability for the current TT wrapper.
It is **off by default**. Missing/corrupt persistence, unsupported lattice,
SRAM/obstacle overlap, changed original row inventory, occupied vacancies,
implicit adoption and recreating a released reservation fail closed. New
immutable configs copy/fingerprint the module; old generated configs must not
be mixed with the new factory. Neither experimental geometry nor PDN is
promoted. Unit tests and native creation/release tests accompany the module.

BJ separately replays the **final lint-clean implementation through the
unmodified production factory**, using the same accepted reserved pre-CTS
state, target-only geometry/PDN and explicit opt-in. CTS and post-CTS repair
pass, with **2,751 hold buffers** again. Both accepted states pass fresh
independent ownership/raw-origin/placement/PG and exact row-restoration checks.
This is a deliberately bounded prefix integration (`to=ResizerTimingPostCTS`),
not the full BH continuation or final routed signoff.

The corrected local-demand census is in
`target/physical-audit/current-host-bj-20261215/result/analysis.json` with native
TSV exports. The worst sampled complete-row shared window is
**`(350,582.12)–(550,676.62)` µm**, **67.9605% raw demand**, versus the earlier
99.2733% original-geometry / 95.9668% unreserved-rebudget candidates. These are
sampled demand/real-row ratios, not a proof over every sliding window and not
master-specific PDN-pin accessibility. Shared final demand is
143,270.4672 / 251,622.8064 µm² = **56.9386%**.

Functional `_564_` keeps its new pre-CTS/CTS/raw position
**`(389.280,657.720)` µm** and legally finishes at `(392.160,653.940)` µm:
**2.880/3.780 µm** motion. This different initial position comes from fresh
reserved GPL, not a changed post-capture reference. Four original AV focus
names survive in this fresh placement; the census explicitly lists 13 absent
old clone/resizer names rather than pretending they identify newly generated
helpers. Acceptance audits the entire actual census, not just those names.

### Fresh scoped tests and exact commands

- Host staged discovery: **151 run, 13 optional skips**, no failures/errors.
- `test/test_physical_config.py`: **62 pass**.
- Python compile, Ruff format/check, strict mypy on all four scoped Python
  files, and scoped diff check: **all exit 0**.
- BI native optional regressions: **13 run, 11 pass, two explicit skips**.
  The skipped legacy four-bridge floorplan/repair saved-state integrations
  cannot consume current one-SRAM wrapper states. Current-wrapper equivalents
  run separately and pass **2/2**.
- Retained native reservation creation/negative lifecycle and exact
  release/placement/both-grid tests: **2/2 pass**.
- BI independent candidate views **6/6**, independent stable original-geometry
  CTS **1/1**, BJ final production-factory prefix **1/1** plus independent
  accepted CTS/post-CTS views **2/2**.
- Cached pinned TT precheck unit suite: **15 pass, 52 explicit skips**. These
  are precheck software tests, **not the real submission precheck**. The
  detailed skip log identifies other-PDK-only cases and the pinned tool's
  missing Magic LEF-read check for `ihp-sg13cmos5l`.

Exact launch argv, resource caps, paths and tool exits are retained in each
launch JSON and test command receipt. Executed preparation/launch commands:

```sh
python3 -B target/physical-audit/current-host-bh-20261215/prepare-polish.py
python3 -B target/physical-audit/current-host-bh-20261215/launch-polish.py
python3 -B target/physical-audit/current-host-bi-20261215/prepare-retry.py
python3 -B target/physical-audit/current-host-bi-20261215/launch.py
python3 -B target/physical-audit/current-host-bi-20261215/validate-final.py
python3 -B target/physical-audit/current-host-bj-20261215/prepare-final.py
python3 -B target/physical-audit/current-host-bj-20261215/launch.py
python3 -B target/physical-audit/current-host-bj-20261215/analyze.py
docker exec -d physical-current-host-bh-polish-20261215 python3 -B /home/neo/dev/protocol_emulator/target/physical-audit/current-host-bh-20261215/precheck-tests-details.py
```

BH starts at 4 CPUs/12 GiB. During concurrent BI/BJ validation it is capped at
3 CPUs/10 GiB, and the validation container at 1 CPU/2 GiB; afterward BH returns
to 4 CPUs/12 GiB. BG/BH earlier concurrent preparation trials share 2 CPUs/6 GiB
each. Aggregate heavy-container allocation never exceeds 4 CPUs/12 GiB.
Containers are detached, network-disabled, with source/PDK read-only and only
narrow `target/` result/cache mounts writable, polled separately without an
overarching Docker timeout. Precheck software tests share BH's cap.

Initial Tcl file-open mode, native OpenROAD CLI argument passing and copied TT
alias preparation failures were corrected; their run logs remain under BG/BI.
BI's initial attempt is not a pass. Corrected BI/BJ executions above exit 0.

### Native detailed-route supply-initialization correction

BH's full polished continuation reaches zero native routing violations after
iterations **16732, 11169, 10107, 1225, 53, 4, 4, 0**. Native antenna repair then
inserts **30** diodes. Insertion, raw-origin displacement, both legalization
passes and fresh global routing pass, but the stage fails before accepting a
routed output: `set_global_connections` reads missing `::env(VDD_NET)`.
BH has **no DRT `state_out.json`**; its observed ODB is diagnostic only.

BK inspects the actual pinned runtime, not guessed supply definitions:
`TclStep.prepare_env` exports config values, while native
`common/set_power_nets.tcl` derives the `VDD_NET`/`GND_NET` Tcl aliases from
optional universal `VDD_NETS`/`GND_NETS`, or the exported `VDD_PIN`/`GND_PIN`.
Native `pdn.tcl` sources that initializer before global connections. The local
routing wrapper omitted it. The production correction sources that exact
native initializer before reconnecting diodes; it does not hardcode supplies,
add substitute variables, modify the vendor classes or weaken any PG check.

A finite native regression loads BH's failed diagnostic solely for testing
reconnection, never writes or accepts it, makes **60 connections / 0 conflicts**,
passes native placement and both grids, repeats through explicit paired supply
arrays, and proves **all 24,694 coordinates unchanged**. Its required
`NATIVE_SUPPLY_INITIALIZATION_PASS` marker and exit 0 are retained in
`current-host-bk-20261215/result/native-supplies-retry.log`. The initial test
harness omitted `SCRIPTS_DIR`; that failed attempt remains in the separate
`native-supplies.log`, `commands.json` and exited initial BK container.

The corrected full continuation uses the **unmodified production factory**,
with regenerated immutable config, the same explicit row-site opt-in and
previous target-only geometry/PDN. It starts at `OpenROAD.DetailedRouting` from
BH's accepted **`09-openroad-detailedrouting/state_in.json`**, not the moved
failed intermediate ODB. There is no `to=` limit. Its first native routing pass
reproduces the exact eight violation counts above. The 30-diode insertion then
passes the previously failing supply boundary: 60 connections / 0 conflicts,
legal placement/outlines/region capacity and both fresh grids. The unchanged
500/100 µm displacement guard measures **12.960/18.900 µm** after negotiation
and **16.800/18.900 µm** after incremental diamond. **24,534** ordinary wires
are ripped up before fresh global routing; PG is untouched. The native second
detailed-route pass is required after that motion and completes successfully.

Scoped validation after the correction: **152 staged tests, 13 optional
skips; 62 physical-config tests; Python compile, Ruff format/check, strict mypy
and scoped diff check all exit 0**. The new regression requires native supply
initialization before reconnection; executable Tcl tests start without derived
aliases. The earlier 151-test tally describes the pre-correction implementation.

Executed commands (full argv/caps are also recorded in launch JSON):

```sh
python3 -B target/physical-audit/current-host-bk-20261215/validate.py
python3 -B target/physical-audit/current-host-bk-20261215/prepare.py
python3 -B target/physical-audit/current-host-bk-20261215/launch.py
python3 -B target/physical-audit/current-host-bk-20261215/launch-retry.py
```

The first launch exits 1 in the native test harness, before routing. The retry
runs the native regression followed by the complete downstream flow. Both are
detached, capped at 4 CPUs/12 GiB, source/PDK read-only, narrow `target/` output
mounts writable, network disabled, with no overarching container timeout.

`DRT-0349` remains explicit: seven unsupported no-CUTCLASS LEF58 enclosure
warnings (Cont, Via1 twice, Via2, Via3, TopVia1 twice). Zero native routing DRC
cannot qualify omitted rules. Actual final PDK DRC, filled/tapped layout,
antenna/timing/LVS and real TT submission precheck remain separate required
gates; the prior 1,550 `NW.b` partial-layout report is not final DRC.

### Completed strict routing, filled layout and extracted timing

BK accepts `runs/BK_NATIVE_SUPPLIES/01-openroad-detailedrouting/state_out.json`
after four complete native detailed routes. Their successive violation counts
are:

1. `16732, 11169, 10107, 1225, 53, 4, 4, 0`;
2. `16164, 11101, 10340, 1275, 114, 0`;
3. `16136, 10810, 10371, 1026, 94, 51, 0`;
4. `16114, 10680, 10556, 839, 31, 0`.

The three native repair batches insert **30 + 21 + 7 = 58 new diodes**, in
addition to the 15 pre-route diodes. Every insertion, ownership, whole-row
capacity, same-first-origin displacement, both native legalization passes,
placement and fresh VPWR/VGND check passes. The final routed census is
**24,722 cells**, with maximum x/y motion **27.840/18.900 µm**. Successive
ordinary-wire ripups are **24,534 / 24,538 / 24,634**, never PG. Routing DRC0
is not final PDK DRC and does not waive the seven `DRT-0349` warnings.

A fresh **independent** routed-view check passes, including the 58 newly added
diodes, **1,560 helpers**, **49,445 PG pins**, real electrical owners, all three
Liberty views, restored 210 rows/eight original obstacles, SRAM and 56 PG
extensions. It does not invoke the production audit/ownership routines.
Independent route-to-fill comparison then proves all existing masters,
coordinates, orientations, placement statuses and signal connections unchanged;
only **59,911 actual `CORE_SPACER` filler/decap cells** are added. The final
filled layout has **84,633 instances** and passes native placement and both
power grids. These are not DRC/LVS certificates.

Fresh downstream antenna extraction reports **six net/pin violations**:

| Net | Violating pin | Layer | Reported partial ratio / limit |
| --- | --- | --- | ---: |
| `net6088` | `wire6087/A` | Metal3 | 609.36 / 200 |
| `net6106` | `wire6105/A` | Metal3 | 331.35 / 200 |
| `brick.cpu.u_core.u_imem.bank_data[18]` | `brick.cpu.u_core.u_imem._076_/A2` | Metal2 | 235.45 / 200 |
| `net98` | `brick.cpu.u_core._1073_/A` | Metal3 | 221.06 / 200 |
| `brick.cpu.u_core.g_nib[6].u_nib.reg_view[25]` | `hold5918/A` | Metal2 | 205.09 / 200 |
| `net557` | `brick.cpu.u_core.g_nib[2].u_nib._0681_/A` | Metal3 | 200.74 / 200 |

The full `antenna.rpt` is authoritative for cumulative ratios, e.g. `net6106`
has **333.08 > 200** on Metal3. The routed stage's inherited antenna count7
is not the final check's count6 and must not be mistaken for antenna closure.
Reports are under BK `03-openroad-checkantennas-1/reports/`.

Extracted all-corner STA, BK `12-openroad-stapostpnr/summary.rpt`:

| Corner | Worst hold slack (ns) | Worst setup slack (ns) | Setup violations | Max cap | Max slew |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fast 1.32 V, −40 C | +0.0642 | +3.0995 | 0 | 1 | 0 |
| Slow 1.08 V, 125 C | +0.6367 | **−3.3134** | **67** (51 reg–reg) | 1 | **5** |
| Typical 1.20 V, 25 C | +0.3085 | +1.5001 | 0 | 1 | 0 |

Slow setup TNS is **−88.5460831941 ns**. The worst path is
`brick.cpu.u_core._1280_` → `brick.cpu.u_core._1204_`: nibble0
`memwb_reg[0]`, operand/ALU logic, carry prefix/`cy[1..4]`, nibble4 ALU/shift,
`result_zero`, and the shared flag register. Arrival is **14.516501 ns**;
required time **11.203091 ns**. Decomposition of the printed data-path arcs
finds **13.078963 ns cell delay / 0.110685 ns explicit net delay**, including
clock-to-Q but excluding clock-tree arcs. Twelve named inserted buffers
contribute **3.738042 ns** of those cell delays. Cell delay includes the
extracted loading/slew effects: this is not a zero-wire timing estimate.
The minimum next timing work is real slow-corner mapping/buffer/cone
optimization, not another whitespace reservation or relaxed clock. No RTL
change or claim that pipelining is required is made.

Slow SRAM slew failures, limit **0.595200 ns**: `A_ADDR[0]` **0.668691**,
`A_DIN[9]` **0.615731**, `A_ADDR[4]` **0.599530**, `A_ADDR[2]` **0.596216**,
`A_DIN[3]` **0.595390 ns**. `A_DOUT[10]` has **0.070311 pF > 0.064000 pF**
in every corner; `clkbuf_leaf_37_clk_regs/X` has fanout **9 > 8**. Default
corner-selector aggregate zeros cannot replace these all-corner reports.

Native IR analysis reports both grids connected; typical-corner worst drops
are **0.844 mV VPWR / 0.721 mV VGND**, total estimated power **20.3 mW**.
These vectorless estimates are not a board/power-integrity certificate.
Native Magic/KLayout streamout, LEF and XOR complete; XOR is **zero**.

### Actual filled-artifact Tiny Tapeout submission precheck

Unlike the earlier software unit suite and unfilled 1,550-`NW.b` diagnostic,
BK runs the **actual pinned precheck CLI** on accepted final routed/filled
native streamout, native LEF and powered netlist, with the unchanged canonical
`info.yaml`. Input receipts: BK `result/submission-inputs.json`;
actual reports: **BK `precheck/reports-final/results.{xml,md}`**. The host
`precheck/support/precheck/reports/` contains old copied unit outputs and is
not the current report location: the container overlays `reports-final/` there.

The initial actual submission run exits **1**: **9/10 applicable checks pass**.
The full **CMOS5L KLayout DRC deck has zero report items**, as do pin-label
purpose overlap and zero-area checks. KLayout structural checks, boundary,
layer, cell-name, analog-pin applicability and powered Verilog syntax pass.
The sole failing precheck is **Pin check: 20 LEF errors**. Five Metal4 supply
stripes per net are cut around the SRAM halo, exporting ten partial rectangles
per supply; each fails one tile-edge reach requirement. Reports identify
`VGND`/`VDPWR` fragments ending at **y=70.400 µm** or starting at
**y=155.240 µm**, rather than spanning to both tile edges. No signal-pin,
GDS-correspondence or mask DRC errors are reported by this check.

The pin-generation cause is target PDN `define_pdn_grid ... -pins Metal4`:
its native BTerm has one BPin with **40 rectangles per supply**, including
these internal macro-cut fragments. This is separate from actual PG metal
connectivity. The target-only terminal-export correction and full rerun are
recorded with the final signoff outcome below; no LEF text is hand-rewritten.

Exact additional preparation/launch commands:

```sh
python3 -B target/physical-audit/current-host-bk-20261215/prepare-precheck.py
python3 -B target/physical-audit/current-host-bk-20261215/launch-final-checks.py
python3 -B target/physical-audit/current-host-bl-20261215/launch.py
python3 -B target/physical-audit/current-host-bl-20261215/launch-retry.py
python3 -B target/physical-audit/current-host-bl-20261215/launch-export.py
python3 -B target/physical-audit/current-host-bm-20261215/launch.py
```

BK final-checks shares **3 CPUs/8 GiB**, main signoff **1 CPU/4 GiB**.
After initial precheck exits, main briefly returns to 4 CPUs/12 GiB, then
BL export/precheck shares 3 CPUs/8 GiB with main 1 CPU/4 GiB. During independent
BM native signoff diagnostics, allocations are main **1 CPU/3 GiB**, BL
**1 CPU/4 GiB**, BM **2 CPUs/5 GiB**. Aggregate remains at most **4 CPUs/12 GiB**.
All are detached/network-disabled, read-only source/PDK and narrow writable
`target/` output/cache mounts. No overarching Docker timeout is used.
The two initial BL setup failures (ODB supply name `VPWR` versus exported
`VDPWR`; one multi-rectangle BPin versus many single-rectangle BPins) occur
before mutation; their logs remain under `result-initial/` and
`result-retry-setup/`. The actual native terminal census is retained.

### Native terminal-export correction: actual precheck 10/10 pass

BL derives a new export from the accepted filled ODB. Selection uses actual
BTerm/BPin boxes, die bounds and the actual SRAM footprint, not a list of cell
locations. It retains **30 existing full-height rectangles per supply** and
removes only the external-terminal designation from the **20 macro-cut PG
fragments**. All physical PG special wires/vias remain; supply BTerms/nets and
all instance supply connections remain. No legalization, origin capture,
placement, routing or metal synthesis is performed in this correction.
It fails closed on unexpected supply names/layers/census, die excursions or
partial terminal geometry not explained by the actual SRAM cut.

Native placement and fresh VPWR/VGND grids pass. The complete native DEF is
**byte-identical outside the `PINS` section**, including all components,
masters/coordinates/orientations, nets, signal/clock wires, every special-wire
shape/via and all blockages. Non-pin DEF SHA256:
`9bfb58a2997045f85520df055b5424f571b0164905e43ae13e87db59750c881c`.
Native Magic/KLayout streamout and Magic LEF are regenerated, never edited.
Native Magic/KLayout XOR is **zero**. An independent recursive KLayout Region
comparison of old/new GDS proves **every polygon mask layer unchanged**;
only existing Metal4 pin-purpose `(50,2)` markers are removed, never added.
Text is not claimed to be mask geometry. The full precheck then validates
new GDS/LEF correspondence, power-pin edge reach and all other applicable
checks. The powered netlist and canonical manifest are byte-unchanged.

**Actual pinned submission precheck exits 0: all 10 applicable checks pass.**
The CMOS5L DRC deck takes **399.32 s**, with **zero report items**; pin-label
purpose overlap and zero-area reports also contain zero items. No PDK deck,
precheck code, pin rule, geometry guard, unsupported-rule warning or power
check is modified. Non-applicable other-technology checks and the pinned
tool's unsupported CMOS5L Magic LEF-read check are not falsely counted as run.
This real submission result is distinct from the 15-pass/52-skip software
unit suite and from integrated timing/antenna/LVS signoff.

Authoritative passing reports and receipts:

- `target/physical-audit/current-host-bl-20261215/reports/results.xml`;
- the same directory's `results.md` and `drc_sg13cmos5l.xml`;
- BL `result/commands.json`, `def-invariance.json`, `gds-invariance.json`,
  `external-terminal-selection.tcl-list`, `submission-inputs.json`;
- native export states and XOR under BL `runs/`.

The target-only prototype is `export-pins.tcl`; original raw/routed/filled
states, failing initial precheck and its inputs are retained. This is a
physically valid external-terminal abstraction, not deletion of PG metal or
hand-rewriting a failing LEF. It is **not promoted** into the default PDN or
production factory: the candidate still fails integrated timing/antenna
qualification, and a retained generic terminal-export capability would also
need its own unit/lifecycle tests. The existing tested row-reservation and
native supply-initialization capabilities remain the stable production edits.

### Remaining native signoff diagnostics

BM runs the actual pinned native downstream steps on BL's regenerated export
while the unchanged main full flow is occupied by Magic DRC. These are
explicit separate diagnostics, not a resumed full-flow success, and a failing
native checker is recorded rather than suppressed. BM exits **1**, due to
`Checker.SetupViolations` raising `DeferredStepError` for the slow corner.

Completed native results:

- **KLayout.DRC + Checker.KLayoutDRC pass**, actual CMOS5L deck and zero errors.
- **Magic.SpiceExtraction + Checker.IllegalOverlap pass**.
- **Netgen.LVS + Checker.LVS pass**: zero unmatched devices/nets/pins,
  zero device/net/property differences; **“Circuits match uniquely.”** Both
  compared top-level circuits initially contain **84,633 instances / 24,680
  nets**. The pinned native extraction/LVS defaults treat library cells and
  SRAM as blackboxes, explicitly listed in the report; this qualifies
  hierarchical block connectivity, **not transistor-level cell/SRAM internals**.
  No blackbox or exclusion is added by this work.
- **Checker.SetupViolations fails**, as required by the extracted slow-corner
  failure. **Checker.HoldViolations passes** all corners.
- The pinned native `MaxSlewViolations`/`MaxCapViolations` classes **default**
  their subclass corner selectors to `[""]`; explicit configuration takes
  precedence. BM used those defaults: the checkers warn about the real failing
  corners but return success for their empty selectors. That native return is
  **not** an all-corner electrical pass: actual metrics remain **5 slew / 1
  cap**, including the SRAM failures tabulated above. No vendor code or corner
  selector was patched in BM. The later BV generator correction explicitly
  sets both selectors to `["*"]`; it does not change this historical outcome
  or close the hardware electrical failures.
- The native manufacturability report prints antenna **Failed**, LVS **Passed**,
  DRC **Passed**, and explicitly warns that Magic DRC is not reported for
  this diagnostic branch. Its exit0 is not an integrated signoff verdict.

Authoritative receipt: BM `result/native-signoff-commands.json`; native
command files, DRC reports, extraction, `lvs.netgen.{rpt,json}` and final
checker logs are under BM `runs/`. The original full flow still includes
Magic DRC and all downstream native checks; its final outcome is recorded
separately, never inferred from the diagnostic report.

### Final full-flow result: hard Magic DRC and setup failures, no signoff pass

BK's unchanged production-factory continuation finishes all requested native
stages at **2026-12-15 12:48:07 UTC**, exits **1**, and raises:

```text
FlowError: One or more deferred errors were encountered:
4 Magic DRC errors found.
Setup violations found in the following corners:
* nom_slow_1p08V_125C
```

This is an actual completed failure, not a timeout, interrupted signoff or
inferred pass. No `result/final-state.json` is published by the driver. The
complete native flow runs Magic DRC, KLayout DRC, both DRC checkers, extraction,
LVS/checker, all timing checkers and manufacturability reporting despite the
deferred failures. Native KLayout DRC and hierarchical LVS pass in the main
branch too; no branch's successful substeps erase the final flow failure.

Magic DRC takes **29 min 41.821 s**, on the genuine routed/filled GDS. It
reports **four markers**, not the historical unfilled 1,550 `NW.b` report:

| Rule | Marker rectangle (µm) |
| --- | --- |
| `M2.f` | `(207.740,70.635)–(207.940,80.640)` |
| `M2.f` | `(297.500,81.160)–(297.700,155.005)` |
| `M3.f` | `(60.480,80.120)–(70.940,80.320)` |
| `M2.e` | `(297.500,81.160)–(297.520,146.005)` |

The native descriptions are Metal2/Metal3 wide/runlength spacing rules.
Authoritative files are BK
`runs/BK_NATIVE_SUPPLIES/21-magic-drc/reports/drc.magic.{rpt,lyrdb}` and
`views/tt_um_protocol_emulator.drc.mag`. SRAM's actual fixed footprint is
**`(60.480,80.640)–(297.280,145.000)` µm**. A diagnostic ordinary-wire DEF
trace identifies **`clknet_leaf_17_clk_regs`** Metal2 at x=**297.600 µm**,
y=**42.420–162.960 µm**, beside the two right-edge markers; the Metal3
**`brick.data_sram.rdata[0]`** segment is
**`(57.120,80.220)–(71.040,80.220)` µm**, at the bottom marker. This trace
identifies local routed candidates, not a waiver or a proved replacement
rule. The first `M2.f` interaction is not yet fully traced to both shapes.

Do not blindly attribute all four to PDN: a same-layer special-wire census
finds **no Metal2 PG shape within 1.5 µm of the Metal2 markers**. The nearby
Metal3 ground stripe is y=**76.780–78.780 µm**, below the Metal3 marker.
Receipts: BK `result/magic-markers-pg.log` and
`magic-marker-local-signal-segments.json`. The minimum next physical work is
to trace the macro/master and ordinary-wire sides of these exact interactions
and correct any confirmed macro-boundary wide-metal signal-access/clearance
model **before rerouting**, while preserving SRAM PG pin landings. Arbitrary
post-route shape edits, PG changes without this evidence, suppressing Magic or
assuming KLayout0 overrides Magic4 are not accepted. The lower-PDN and terminal
export prototypes remain target-only; **there is no final DRC-qualified PDN
promotion**.

Other explicit native limitations/skips remain visible: the long-wire checker
has no threshold and is skipped; five top input pins lack antenna gate data;
IR analysis has no supplied `VSRC_LOC_FILES`; native max-slew/cap checker empty
selectors warn rather than fail. No EQY run or post-GRT timing-optimization
pass is claimed where the inherited configuration disables them. The passing
submission precheck and hierarchical LVS are not replacements for these gates.

The remaining required changes are therefore **slow-corner carry/zero-cone
mapping/buffer optimization, SRAM electrical repair, six-net antenna repair,
and resolution of four macro-boundary Magic spacing markers**. Any new
placement/route must repeat the unchanged ownership, actual-site capacity,
first-origin 500/100 µm, native legality, both PG and all final checks. No
clock/hold/setup margin, region limit, macro/die geometry, source hierarchy or
unsupported-rule guard was relaxed. No RTL edit or origin rewrite was made.

All BG–BM containers are exited; final inspections report **no OOM kills**.
The 137 exits in the earlier BI setup and BH cuts-only diagnostic are retained
explicit intentional stops, not accepted results. The successful final BL
export/precheck container exits **0**; main BK, initial BK precheck and BM
setup-failing diagnostics exit **1**. Only the unrelated BuildKit container
remains running. Nothing is staged or committed; the parent owns the commit.

Final collection and scoped whitespace validation:

```sh
python3 -B target/physical-audit/current-host-bk-20261215/collect-final.py
git --no-pager diff --check -- scripts/librelane/staged
```

### Fresh source/tool/PDK/config and submission fingerprints

BK `evidence/` contains fresh 1,717-file PDK hashes, canonical RTL comparison,
source/config/runtime manifests, unchanged same-first-origin fingerprints,
container inspection, final reports and both actual precheck result sets.
The PDK manifest is byte-equal to the prior BF inventory; its SHA256 is
`b52c50162ea43474eab72015f964537507280c8e5edaaa3964c001d07d27341a`.
The PDK is `ihp-sg13cmos5l` commit
`e73adb4045731ddec21634146d536380057f6a26`.

Tool image remains exactly
`ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`,
local ID `sha256:fc0f5fdcd3b020adf110d2fa650c1239edec41e37acf535b4e9dcde89ab08f83`.
Actual versions: LibreLane **3.1.0.dev8**, OpenROAD **26Q4**, Yosys **0.70**,
Magic **8.3.706**, native KLayout **0.30.13**, image Python **3.13.13**.
The isolated pinned precheck uses Python **3.11.14**, Python KLayout API
**0.30.14**, the native KLayout CLI, and cached yowasp Yosys **0.63** for its
Verilog syntax check. Support/precheck source and adjacent CMOS5L assets are
byte-verified against commit **53ac72e47ea11d042505263ca35e0a7683d12a86**;
no network or new tool pin is needed.

`tool-launcher-chain.json` records the actual ELFs, not just intermediate
Nix C launchers:

| Actual ELF | SHA256 |
| --- | --- |
| OpenROAD `.openroad-wrapped` | `5ffd51bffc66d4f12b78f92ffeef47ba2685e2d0ae0120d9012645f9d3165435` |
| Yosys | `58334195035f36a46ed09275a901e7f0f3cece56e05a70b8a22de6fdb222b575` |
| KLayout `.klayout-wrapped` | `e0b845a354c0811fd915fbb0df780c945f18af3508bf38f10494d0c4030c0fae` |

| Source/config | SHA256 |
| --- | --- |
| Root `plan.json`, unchanged | `254f192510ba91427db1a3bf194bc750a7e1c807850caf59440ffb4666af4981` |
| Root `physical_config.py` | `8ebde5a20ae036e166ea556d19673bd085043e947f1cc70973b27416e38f84d3` |
| Root `physical.tcl` | `e0208cf69a3c847dde2319df9a6f6acae2022d514bf62e19477f668342c2fe4e` |
| Root `eco_reservation.tcl` | `66a0f92b22dee68d93b4ce348feddbe59336eeb652f42bc25d9294800aaa61d4` |
| BK generated `standalone/config.json` | `b11e448e32334d135018ffe930c17c1aa8b232fa5e2d37bc93cc659ecd0002bb` |
| BK resolved runtime config | `30721aef8ca8da5d84e5680966f0267aeeb6fed868e0150766e545f12602eb7c` |
| Target-only BH `pdn-experimental.tcl` | `e4f285c1a589407a83d3590c96c38bbf32fd0bb879468382c46d859d73af7f79` |

Passing BL submitted inputs, after native regeneration:

| Artifact | Bytes | SHA256 |
| --- | ---: | --- |
| GDS | 22,398,948 | `d2566d12a127d6d67ea3ab4920d7c69e59f46f37294946f267ddf7be67efbc9c` |
| LEF | 18,077 | `70d01c142f32175a7e7ca93a40230491f2c7df0fe3db1aee30dce320b9a8d4b7` |
| Powered Verilog | 9,944,816 | `b60f5567a75a344136f85e1edb047142653bb5e180e114fab8140124c236598e` |
| Canonical `info.yaml` | 3,179 | `61dccbe7bf37cfdbd24e760e08c451fe1d5e3ab27421cfb3f99f045fe3581118` |

BK's initial failed-precheck GDS/LEF are separately fingerprinted in
`evidence/final-submission-artifact-comparison.json`; BL's passing inputs are
in `evidence/external-terminal-artifact-comparison.json`. Native checker and
submission-precheck receipts must be read with their corresponding exact
artifacts, not combined into a fictitious full-flow pass.

## Prior BA–BF evidence — passive CTS-load cause fixed; functional displacement remains

**No routed signoff or final Tiny Tapeout submission precheck pass exists.**
Two focused corrections were exercised, without changing RTL, pins, the
1724.16 × 710.64 µm die, 10.4 ns clock, 500/100 µm raw-origin bounds, 85%
regional guard, paired-nibble U, SRAM placement/views/supplies or native power,
timing, routing/`DRT-0349`, antenna and signoff checks. No origins were reset.
All physical containers are stopped; BA–BF report no OOM kills. Nothing was
staged or committed; the parent owns the commit.

### Measured cause and the two corrections

BA compares accepted AP pre-CTS, accepted AT CTS, AV's first raw post-repair
ODB and its rejected post-native ODB. `_564_` is the functional
`host_count[1]` flop at `(425.760,336.420)` µm, unchanged through raw repair;
AT negotiation moves it 117.180 µm vertically. All 16 AV violators already
exist in accepted pre-CTS placement: 11 tie clones, two hierarchy-owned
instruction-memory buffers, one instruction-memory NAND and the two earlier
link buffers `fanout617`/`max_length652`. They are not newly inserted hold
cells, and their shared ownership is electrically/architecturally correct.

The original repair adds 1,269 shared-region cells, 20,713.1904 µm². Its worst
sampled complete-row 200 µm-wide window, `(410,532.98)–(610,627.48)` µm,
rises from **82.7614% at accepted CTS to 99.2733% raw demand**, despite
67.1475% region-average utilization. Demand counts overlapping raw cells;
it is not legal occupancy and does not subtract master-specific PDN pin
blockages. Initial non-row-aligned windows overcounted boundary demand;
the corrected complete-row census, not the earlier >100% estimate, is used.

- Census/code: `target/physical-audit/current-host-ba-20261215/{analyze.py,result/analysis.json}`.
- Complete original-cell pin/net census, with all 17 requested cells found:
  `target/physical-audit/current-host-bf-20261215/result/av-focus-complete/`.
  Earlier BA/BE focus dumps retain failed escaped-name lookups; they are
  superseded by this exact-native-name census, not silently treated as complete.

| Correction | Actual execution and result |
| --- | --- |
| BB: genuine pre-floorplan row rebudget | Restart from AJ stage 13 `state_in.json`, not an old fenced ODB. Shared x0 410→350 µm; eFPGA/SRAM x1 400→340 µm. U rectangles/channels, 10 µm gap, SRAM/halo and guards stay fixed. Fresh floorplan/PDN/GPL/post-GPL/DPL pass. CTS rejects `clkload15`: x/y **563.535/30.240 µm**. |
| BC: passive clock-load electrical ownership | Independent raw trace: `clkload15` at **`(1296.495,0)` µm**, clock source shared, real sinks **eTPU/tiny2**. The old mixed-subnet→shared rule forced an unrelated long jump. The retained TT-only fix selects a reachable real endpoint/shared candidate using actual rows/sites, verifies the disconnected output, clock input and buffer/inverter function in every loaded Liberty corner, and records separate `load_proofs`. CTS passes; the full downstream request then fails functional post-CTS displacement. |

BB and BC have **identical 21,529 raw CTS origins**, sorted-origin SHA256
`7a44b77456953e2b3b01be29c2dff220f338a1ed0b2a41af29a7de95f82ecc79`.
Only valid ownership changes: `clkload15` shared→eTPU; final `(1318.080,45.360)`
µm. No coordinate setters, origin rewrites or extra legalization budget were
introduced. Native CTS sometimes creates buffers/loads outside the die; the
recorded coordinates establish that fact, but its internal placement cause
is not source-verified. For example AT's buffer driving `_564_` starts at
`(436.859,-3.780)` µm and legalizes to `(436.800,30.240)` µm, far from its
functional sink. Such long branches remain an insertion/layout concern,
not proof that shared RTL can be reassigned to another region.

### Exact remaining blocker, accepted audits and next required capability

BC uses the new ownership code and BB's accepted stage-21 pre-CTS state,
requests the full downstream flow with **no `to=` stop**, and inserts
**2,751 hold buffers**. Shared demand is 142,854.9696 / 251,622.8064 µm² =
**56.7735%**; eFPGA is 61.2828%. The worst sampled shared window still reaches
**95.9668% raw demand**. More aggregate area does not guarantee local legal
headroom or bounded native movement.

Negotiation moves functional `_569_` (`cfg_valid[0]`) from
**`(370.080,457.380)` to `(370.080,347.760)` µm**, **109.620 µm vertically**.
The independent full rejected-ODB census finds **12 violations**, all
functional flip-flops: 10 shared and two eFPGA; maximum x/y
**331.016/170.100 µm**. Native negotiation also reports one remaining
placement violation (`DPL-0701`); no placement/power acceptance is inferred
for that rejected output. `_603_` moves y 521.640→351.540 µm. In this candidate
`_564_` moves only 30.240 µm vertically, so fixing that single cell would have
missed the remaining failure. Raw/rejected ODBs are preserved under BC stage
03. There is no accepted repaired state, route, timing closure or final GDS.

The two corrections are exhausted. The smallest justified next physical work
is a **spatially enforced pre-CTS/ECO insertion budget in the western shared
and adjacent eFPGA rows**, or a native insertion/legalization implementation
that actually preserves the existing 100 µm functional-cell bound. A further
uniform area increase or helper-owner relabel cannot qualify these functional
cells. Local whitespace reservation must account for actual row/site and PDN
pin accessibility, and be established before raw insertion capture; feasibility
is not proven by region averages. No RTL change is yet justified by this
census; any such change requires parent coordination. No fix is claimed for
the pinned native legalizer's internal behavior.

BE's independent checker does not call production assignment/audits. It
passes BB post-GPL and DPL and BC CTS, rechecks every real helper/load endpoint,
three Liberty corners, original origins, outlines, whole-row capacity,
placement, supplies, both fresh grids, allowed PG layers and all **56** SRAM
extensions. Load selection additionally uses an independent real-site
exhaustive nearest-owner census. BC CTS maxima are **357.120/98.280 µm**.
Commands/results: `target/physical-audit/current-host-be-20261215/result/commands.json`.
Rejected BB CTS and BC repair are explicitly excluded from accepted audits.
Full rejection census: the same directory's `bc-rejected-census.log`.

The geometry rebudget is **not promoted** into `plan.json`. The retained
clock-load fix is also validated with the unchanged production geometry in
BF: actual current-wrapper floorplan→PDN and accepted AP placement→CTS both
pass, followed by an independent CTS audit, maximum **424.320/98.280 µm**.
All 21,537 raw origins equal AT's original-geometry origins, SHA256
`c9c8405d75f4a15afae318dfd43b01c3f99bea52db3000fb96850cb5d37cbae0`.
BF is a prefix integration, not a new full-flow completion.

### Real rule checking, tests and precheck disposition

BD runs native `KLayout.StreamOut`, the **actual pinned CMOS5L DRC deck**, its
report converter and `Checker.KLayoutDRC` on accepted AP detailed placement
with the lower-metal PG prototype. The checker correctly fails:
**1,550 `NW.b` errors**, the 0.62 µm same-net NWell spacing/notch rule.
All reported metal-width/spacing and via-rule categories are zero. This is an
unfilled, unrouted placed layout; neither that zero PG-rule subset nor fresh
power connectivity is full DRC/signoff. No options were weakened: the
recorded invocation retains PDK defaults `no_recommended=true`, `run_mode=deep`
and four threads. The experimental lower-metal PDN remains target-only.

Exact commands: `target/physical-audit/current-host-bd-20261215/runs/PDN_RULE_CHECK_DRC/COMMANDS`.
Full category report: the same directory's `reports/drc.klayout.json`.
The diagnostic partial GDS is **not** submitted to precheck as a final design.
No legitimate route/signoff-qualified final GDS/LEF/powered-netlist set exists,
so final TT submission precheck cannot run. The pinned isolated Python 3.11
precheck environment remains available; its setup receipt is retained in BF
`evidence/precheck-environment.json`. No final-precheck pass is claimed.

Final validation, exact argv/exits/logs in BF `validation-commands.json`:

- Scoped Python compile, Ruff format/check, strict mypy and scoped diff check:
  all exit 0.
- Staged unit discovery: **144 run, 13 optional skips**, no failures/errors.
- `test/test_physical_config.py`: **62 pass**.
- BE native opt-in regressions: **13 run, 11 pass, two skips**. Only Docker
  transport is replaced inside the same capped pinned image. The two skipped
  legacy bridge replays require a four-bridge-era saved state/macro hierarchy;
  current one-SRAM host-wrapper states are incompatible, not interchangeable.
- Current-wrapper saved-state integrations: **2/2 BD**, **2/2 BE** for the
  candidate, and **2/2 BF** for final stable code/original geometry.
- Early BD test invocations used a wrong working directory/read-only temp
  mount and failed infrastructure setup. Their logs are preserved; corrected
  native and final host executions above pass. No failing output was deleted.

Recorded preparation/launch commands (immutable existing run paths):

```sh
python3 -B target/physical-audit/current-host-bb-20261215/bootstrap.py
python3 -B target/physical-audit/current-host-bc-20261215/prepare-candidate.py
python3 -B target/physical-audit/current-host-bc-20261215/launch.py
python3 -B target/physical-audit/current-host-bd-20261215/launch.py
python3 -B target/physical-audit/current-host-be-20261215/prepare.py
python3 -B target/physical-audit/current-host-be-20261215/launch.py
python3 -B target/physical-audit/current-host-bf-20261215/prepare.py
python3 -B target/physical-audit/current-host-bf-20261215/launch.py
python3 -B target/physical-audit/current-host-bf-20261215/validate-final.py
python3 -B target/physical-audit/current-host-bf-20261215/collect-final.py
```

Launchers return detached IDs, not physical success. Actual container exits:
BA 0, BB 1 (CTS), BC 1 (repair), BD 1 (real DRC checker), BE 0, BF 0.
All use `--cpus 4 --memory 12g --memory-swap 12g`, network disabled, frozen
source/PDK read-only and only audit output directories writable. Jobs are
polled separately without overarching Docker timeouts; physical jobs do not
run in separate overlapping resource allocations. Extra short diagnostics
inside a live container share its resource cap.

### Final fingerprints

Full canonical/source, config, PDK, runtime, Docker resource/state, raw-origin
and submission receipts are in
`target/physical-audit/current-host-bf-20261215/evidence/`.

- Final `physical.tcl`: `e0208cf69a3c847dde2319df9a6f6acae2022d514bf62e19477f668342c2fe4e`.
- Unchanged physical Python: `cdd4c7aee58769ae8de9c45725f252bcb1e7c0ee5c7df6a8f373f65fd6eea34d`.
- Unchanged production plan: `254f192510ba91427db1a3bf194bc750a7e1c807850caf59440ffb4666af4981`.
- New helper fixture: `7ae7038d27620f7d034ed456d5b20e1d00629f56867074d5bcfd520ba322928c`.
- BC generated/resolved config: `e7648d177c362ae924960ac7036f884c1fd03f9595345af29dba851c842d44c4` /
  `f1d95b0548d0b77600941fc56f3fcdefd568e536cf2066ed8751a1af28b1373b`.
- BF final-stable generated config: `36113c40e553fef3bb2faac049d0ae30e45ec4ab50c6ac6253327e88dc700914`.
- Image digest: `sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`;
  local ID `sha256:fc0f5fdcd3b020adf110d2fa650c1239edec41e37acf535b4e9dcde89ab08f83`.
- PDK commit `e73adb4045731ddec21634146d536380057f6a26`; actual 1,717-file
  manifest `b52c50162ea43474eab72015f964537507280c8e5edaaa3964c001d07d27341a`.
- LibreLane 3.1.0.dev8, OpenROAD 26Q4, Yosys 0.70, KLayout 0.30.13;
  actual fresh wrapper/runtime hashes are in the receipts. The immutable image
  and previously inventoried OpenROAD/Yosys ELF fingerprints are unchanged.
- Canonical `br_brick.sv`, TT wrapper and TT config remain respectively
  `1b81c89fe875a73c1c4cd6635b3d075bf2be14a6df57ee0e00289f7014edf088`,
  `c2e0432413a035a71711ba25d3b1890cd65a00f2d2c2df2ae1dca1f54789d881`,
  `7d75b82021768e1a3e6c279b0277a33e87d1476edaba269995d8b23af302256f`.

## Prior AT–AZ strict host-wrapper evidence — helper cause fixed; lower-grid post-CTS blocked

**No routed signoff or real Tiny Tapeout submission precheck pass exists.**
The original helper displacement cause is corrected by verified electrical
ownership, not location changes. The original-grid AJ run accepts strict
post-GPL placement, CTS, post-CTS/post-GRT repair and nested diode insertion;
six independent audits pass. That grid uses reserved TopMetal1 power geometry
and is not a submission-compatible result. The separate lower-metal prototype
accepts fresh PDN, global placement, post-GPL repair, detailed placement and
strict CTS. Its full requested continuation AT fails the original-input
post-CTS displacement guard. Additional native algorithm and physical
protection trials also fail. **All physical containers are stopped; no OOM
kill is reported for these new trials.**

At the AZ boundary, production Python had the same AST as AT's frozen Python,
with only comments differing; its then-current `physical.tcl` was byte-identical. See
`target/physical-audit/current-host-az-20261215/evidence/final-production-AT-equivalence.json`.
Failed post-CTS diamond/incremental/protection experiments are retained under
`target/`, not promoted into production. No RTL, architecture, central STATUS,
canonical TT config, Rust or OCaml was changed. There is no commit or staging.

### Actual cause of the original helper displacement

`fanout204` and `wire208` are hierarchy-unowned native post-GPL resizer buffers,
not functional shared-fetch logic. Their insertion coordinates are near their
actual eTPU endpoints; the old blanket shared assignment forced them hundreds
of micrometres away. The absence of a functional hierarchy prefix was not proof
of shared-fetch ownership.

AJ stage 31 retains these exact raw proofs in `legalization-inputs.tcl-list`:

| Helper | Raw origin µm | Real source | Real sinks | Eligible regions | Selected |
| --- | --- | --- | --- | --- | --- |
| `fanout204` | `(1313.244,228.588)` | eTPU | eTPU, SRAM | eTPU, shared, SRAM | eTPU |
| `wire208` | `(1469.039,291.663)` | eTPU | eTPU | eTPU | eTPU |

Every loaded Liberty corner proves transparent non-tristate A→X buffering.
Single-driver connectivity determines candidates, explicit functional hierarchy
remains authoritative, and selection requires an actual complete row/aligned
site reachable within **500/100 µm**. Assignment changes group membership only.
All helpers consume the unchanged **85%** regional row budget and still require
native placement, outlines, supplies and fresh checks of both grids. The
independent checker neither calls production assignment nor production audits.

AJ's six accepted-view audits cover stages 31, 33, 34, 36, 40 and the nested
stage-42 diode-insertion child. Selected independently measured maxima are
`386.880/64.634`, `435.456/96.831`, `340.076/73.654` and
`294.240/52.920 µm`. Exact commands/results are in
`current-host-aj-20261215/runs/diagnostic/independent5-results.json` below the
audit root. AJ was deliberately stopped during detailed routing; intermediate
route violation counts are not a routing pass. Its positive nominal mid-PnR
slacks are not final or all-corner timing closure.

### Lower-metal power integration — target-only prototype

Pinned support-tools `tech.py:219–222` reserves TopMetal1 for the chip-level
grid; pinned precheck `tech_data.py` excludes the corresponding drawing/via
layers from project use. Actual original-grid ODB power geometry includes
TopMetal1/TopVia1. This is a source/ODB compatibility finding, **not a measured
final-GDS precheck failure**. Live power shapes were not stripped.

The target-only `pdn-experimental.tcl` uses M1 followpins, M2/M4 vertical straps
and M3 horizontal straps, with adjacent-layer native vias and native M4 power
pins. Overrides are `PDN_HORIZONTAL_LAYER=Metal3`, `PDN_HOFFSET=8` and the
explicit prototype `PDN_CFG`; all other constraints and SRAM views/placement
are preserved. SRAM's full M3 obstruction prevents a simple layer-name swap.
The prototype reserves its existing 10 µm halo during native mesh construction,
then extends each actual M4 supply port outside the macro to a same-supply M3
landing using a native mesh via: **56 actual port extensions**, no substituted
macro or supply.

AO's fresh native PDN has zero aggregate/VPWR/VGND violations and connected
both-net PSM checks. AP's production post-GPL negotiation plus incremental
finishing resolves AO's three blocked-power-pin cells. Independent AP post-GPL
and detailed-placement audits pass; maximum displacement is
**396.480/49.878 µm**. The separate AS and AT CTS audits also pass. Independent
lower-grid checks enumerate all 56 port extensions, reject nonvia special-wire
intersections with actual macro LEF obstructions, restrict PG routing/vias to
M1–M4 and check exact SRAM placement/supplies. These checks are **not via-spacing,
full DRC, routed timing, LVS or submission qualification**. The prototype is
not integrated into the production generator; its inherited default PDN still
has the reserved-layer blocker.

Independent logs/commands:

- `current-host-at-20261215/runs/diagnostic/independent-results.json`: three exits
  0, covering AP post-GPL, AP detailed placement and AS raw-CTS legalization.
- `current-host-au-20261215/runs/diagnostic/independent-results.json`: AT's actual
  accepted CTS, exit 0, including native placement and fresh VPWR/VGND checks.
- `current-host-at-20261215/runs/diagnostic/pdn-independent.tcl`: separate
  extension/OBS/layer and dummy-load ownership checker, no production calls.

### CTS origin evidence and the successful focused change

Native CTS places `clkload2` at its driving clock buffer's coordinate
**`(408.409,713.130) µm`**, above the die. The independent endpoint trace finds
source shared and real sinks **eFPGA/shared**, so shared ownership is valid;
it was not reassigned to an unrelated spare region. Negotiation places it at
a vertical displacement of **100.770 µm**, and the independent guard rejects it.

AQ's fractional native-search experiment never executes placement: pinned
OpenROAD requires integer arguments. AR's tighter integer search `{499 96}`
still produces exactly the same overrun; no search-budget policy is promoted.
AS native diamond on the **identical raw CTS input** passes, maximum
**424.320/98.280 µm**, with legal placement, outlines/capacity and both fresh
power checks. AT reruns actual CTS from accepted pre-CTS state using production
native diamond and passes those same gates. Its independent load audit records
`clkload2` at **`(424.320,672.840) µm`**; its raw origin is unchanged.

All **21,537** CTS raw origins in AP/AQ/AR/AS/AT have the same sorted-origin
SHA256 `c9c8405d75f4a15afae318dfd43b01c3f99bea52db3000fb96850cb5d37cbae0`.
The actual AP→AT input state is byte-identical (SHA256
`10f5526fdeddcac9a8cb6c1f21540d36bfa1754eacf28a821d4809da7cfd3538`).
These receipts establish algorithm comparison without origin rebasing.

### Current hard blocker and rejected integration attempts

AT requests the **full downstream flow, with no `to=` stop**. Post-CTS timing
repair inserts 2,736 hold buffers; all regional capacity checks pass (shared
about 67.15%). Native negotiation then moves existing functional wrapper cell
`_564_` **117.180 µm vertically**, beyond 100 µm, so production stops before
accepting repaired output. Native search-limit reporting is not an independent
displacement guarantee.

| Trial | Actual operation on the same post-CTS repair input | Result |
| --- | --- | --- |
| AT | Full requested continuation; production negotiation after repair | `_564_`: x/y `4.320/117.180 µm`; strict rejection |
| AU | Ordinary native diamond after the same repair | `_598__750`: y `170.100 µm`; strict rejection |
| AV | Incremental native diamond; saved raw/post-native ODBs | Same first rejection; independent census finds **16** violations, including functional instruction-memory cells |
| AW | Temporarily FIRM all **21,518** unchanged accepted standard cells; legalize remaining cells | Native `DPL-0017`, nibble-6 `_1193_`; no accepted output |
| AX | Release insertion-local neighbours derived from changed-cell outlines; **9,678 protected / 11,840 released**, incremental diamond | Native `DPL-0017`, nibble-6 `_0952_` |
| AY | Same local ECO protection, native negotiation, original limits | Six illegal cells remain; `_567_`: x/y `3.360/109.620 µm`; strict rejection |

AW–AY protect only unchanged accepted cells with matching master, location,
orientation and placement status. They never set coordinates or alter capacity,
fences, supplies or acceptance limits. AX/AY restore temporary statuses in
`finally`; these are **failed diagnostic policies, not production integration**.
Their native options, wrapper deltas and databases remain under their own audit
roots. AV's wrapper adds only `write_db` observations to production behavior.

All **24,292** post-repair first-origin dictionaries across AT/AU/AV/AW/AX/AY
are identical: sorted-origin SHA256
`ac1c63fa108e29802818922439631ffb423b518cb10718b7712456d3ab9d905e`.
The independent AV census is
`current-host-ay-20261215/result/av-displacement-census.log`. It measures
`_598__750` at `(418.080,427.140) → (418.080,597.240) µm`;
maximum x/y is **357.356/170.100 µm**. This corrects an earlier inferred movement
direction; only these saved-ODB coordinates are authoritative. The exact native
internal cause of these larger relocations is not source-verified: the pinned
build reports an unknown Git commit, so no unverified source revision or binary
patch is substituted. Both native algorithms' failures are measured evidence.

Other retained failed trials include AK's wrong `from_=` launcher (stopped
when it restarted synthesis), AN's mismatched restart boundary (the strict
missing-PDN-metric guard correctly rejected it), and the earlier lower-grid PDN
experiments under AL. AO/AP continue from explicitly identified accepted states;
they are not clean full-flow executions from synthesis. No interrupted run,
inherited zero counter, intermediate DRT violation count or diagnostic `to=`
completion is reported as full acceptance.

### Final scoped validation and actual precheck status

Final commands, exits, tool hashes and logs are in
`current-host-az-20261215/validation-commands.json`:

- `python3 -m py_compile` on physical generator and both related Python tests:
  exit 0.
- `python3 -B -m unittest discover -s scripts/librelane/staged -p '*test*.py'`:
  **144 run, 13 optional integrations skipped**, no failures/errors.
- `python3 -B -m unittest discover -s test -p test_physical_config.py`:
  **62 pass**.
- Ruff format/check, strict mypy and scoped `git diff --check`: all exit 0.
- Final opt-in native regressions in detached pinned container:
  **13 run, 11 pass, 2 skipped**, no failures/errors. Only Docker transport is
  replaced with direct execution inside that same capped image; native tools
  and assertions are unchanged. The skipped legacy saved-bridge floorplan/repair
  replays require unavailable state variables, not current-wrapper fixtures.
  See `current-host-az-20261215/result/native-02/{results.json,tests.log,native-commands.json}`.
  Its first attempt failed because fixture `target/tmp` was read-only; the
  corrected retry adds only that writable generated-data mount. Both attempts
  and their launch receipts are retained. Earlier comment-lint and diagnostic
  launcher failures are likewise not overwritten.

The dedicated pinned precheck Python 3.11.14 environment remains prepared in
`current-host-ai-20261215/precheck/`, with resolved requirements and setup hashes.
Its upstream unit tests report **15 passed / 52 skipped**, not a submission
precheck. **Real submission precheck was not executed: no final routed GDS,
matching final LEF and powered netlist exist.** No partial, old or fabricated
GDS is substituted. Routing, antenna closure, all-corner final timing, final
power/DRC/LVS/`DRT-0349` and TT precheck remain unqualified.

### Exact commands and provenance

All audit paths in this section are relative to `target/physical-audit/`.
Commands were run from `/home/neo/dev/protocol_emulator`:

```sh
python3 -B target/physical-audit/current-host-at-20261215/prepare.py
python3 target/physical-audit/current-host-at-20261215/launch.py
# Separately polled; no Docker-wide timeout:
docker inspect physical-current-host-at-20261215
python3 target/physical-audit/current-host-ar-20261215/launch.py
python3 target/physical-audit/current-host-as-20261215/launch.py
python3 -B target/physical-audit/current-host-au-20261215/prepare.py
python3 target/physical-audit/current-host-au-20261215/launch.py
python3 -B target/physical-audit/current-host-av-20261215/prepare.py
python3 target/physical-audit/current-host-av-20261215/launch.py
python3 target/physical-audit/current-host-aw-20261215/launch.py
python3 target/physical-audit/current-host-ax-20261215/launch.py
python3 target/physical-audit/current-host-ay-20261215/launch.py
python3 target/physical-audit/current-host-az-20261215/validate-final.py
python3 target/physical-audit/current-host-az-20261215/launch-native-02.py
python3 -B target/physical-audit/current-host-az-20261215/collect-final.py
```

Each `launch*.json` retains the exact expanded `docker run -d` argv; `flow.py`
or `diagnose.py` retains the actual LibreLane `frm=`/`to=` and config overrides.
New jobs use at most **4 CPUs / 12 GiB**, no swap above that limit, no network,
read-only root/source and narrow writable `target/` output/cache mounts. Tool
inventory was inspected from the actual cached image, not assumed after reboot.
The final evidence directory retains Docker state/resource/image receipts,
canonical source comparisons, complete runtime/PDK manifests, continuation and
same-first-origin comparisons, independent-audit receipts and explicit missing
submission status. No broad cleanup or deletion was performed.

Pinned image:
`ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`,
local image ID
`sha256:fc0f5fdcd3b020adf110d2fa650c1239edec41e37acf535b4e9dcde89ab08f83`.
Actual tools: LibreLane **3.1.0.dev8**, image Python **3.13.13**, Yosys **0.70**,
OpenROAD **26Q4**, KLayout **0.30.13**, Magic **8.3.706**, Netgen **1.5.331**.
Support-tools remains `53ac72e47ea11d042505263ca35e0a7683d12a86`; PDK remains
`e73adb4045731ddec21634146d536380057f6a26` / `ihp-sg13cmos5l`.

| Input | SHA256 |
| --- | --- |
| Final `physical.tcl` | `eff97bf49503cf1f1a85e80d5d479ae80a83661d1f64b1af32b544df980b493d` |
| Final `physical_config.py` | `cdd4c7aee58769ae8de9c45725f252bcb1e7c0ee5c7df6a8f373f65fd6eea34d` |
| Unchanged `plan.json` | `254f192510ba91427db1a3bf194bc750a7e1c807850caf59440ffb4666af4981` |
| Unchanged `br_brick.sv` | `1b81c89fe875a73c1c4cd6635b3d075bf2be14a6df57ee0e00289f7014edf088` |
| Unchanged TT wrapper | `c2e0432413a035a71711ba25d3b1890cd65a00f2d2c2df2ae1dca1f54789d881` |
| Unchanged canonical TT config | `7d75b82021768e1a3e6c279b0277a33e87d1476edaba269995d8b23af302256f` |
| AT generated physical config | `d8bf564700fc303baf1f5d6f07d1da70eaaba5c2296832550376d0551e64d501` |
| AT resolved runtime config | `457072a28c74664de8c541563e73ca52e19c81828925c5c9b2602f9b08b18304` |
| Target-only lower-grid Tcl | `e4f285c1a589407a83d3590c96c38bbf32fd0bb879468382c46d859d73af7f79` |
| PDK manifest, **1,717 files**, recollected and equal to AT | `b52c50162ea43474eab72015f964537507280c8e5edaaa3964c001d07d27341a` |
| Actual OpenROAD ELF | `5ffd51bffc66d4f12b78f92ffeef47ba2685e2d0ae0120d9012645f9d3165435` |
| Actual Yosys ELF | `58334195035f36a46ed09275a901e7f0f3cece56e05a70b8a22de6fdb222b575` |

The fixed **1724.16 × 710.64 µm** die, **10.4 ns** clock, uncertainty/margins,
eight nibbles in four U-paired bytes/shared fetch, one unchanged SRAM at
**(60.48,80.64) µm / N**, supplies, halo, regional capacity, original-input
limits and all power/timing/DRC guards remain unchanged. These results do not
justify a waiver, origin reset, looser displacement cap or RTL change.

## Historical aa–ad checkpoint — superseded only at the measured boundaries

The following aa–ad section records its then-current code and policies. Its
references to “final code” and unchanged ordinary helper ownership are
historical, not descriptions of the current implementation above.

### Fresh staged-U host wrapper aa–ad — strict legalization rejected

**Final code was run through the real production flow. Synthesis, fixed-die
staged floorplan, fresh PDN generation, actual TT harness application and global
placement complete. Final strict run ad fails stage 31's independent
original-input displacement guard. No strict legalized placement, CTS, routed
signoff GDS or Tiny Tapeout precheck pass is claimed.** The earlier ab run
reaches global routing, but predates that displacement audit and is not strict
placement/CTS acceptance. All jobs are stopped; none was OOM-killed.

These are new executions after reboot removed the old generated artifacts,
PDK and tool images. Historical sections below remain historical records, not
newly inspected or reused databases. Fresh roots are
`target/physical-audit/current-host-{aa,ab,ac,ad}-20261215/`; **ad** is the
final-code receipt. No RTL, canonical TT config, central docs, Rust or OCaml
was edited by this work.

### Integrated physical flow and unchanged contract

`physical_config.py standalone --tt-config <pinned-helper-json>` now applies
the real host-enabled `tt_um_protocol_emulator` and 17-source manifest to the
staged physical factory. It uses pinned support-tools'
`tt_block_8x4_pgvdd.def`, not invented pins, and preserves `RT_MAX_LAYER=Metal4`.
The wrapper's exact dotted SRAM selector and both anchored supply hooks are
retained. The old PDN-time CPU-only fence is removed from this derived config:
the staged factory owns all eight fences while the unchanged PDK grid builds
power. KLayout DRC and XOR are enabled, not bypassed.

Ownership strips only literal `brick/`; paired nibbles and shared fetch retain
their original policy. Mapped wrapper glue uses shared capacity; mapped brick
glue and the required live host SRAM client use SRAM capacity. Unknown child
hierarchies, missing host logic, excess hardware and extra/wrong macros fail.
Ordinary data-helper ownership is **not changed**. No target-only helper policy,
location correction, binary patch or rejected diagnostic is promoted.

A real adapter bug was found and fixed: the bare-brick generator's `AREA 0`
strategy initially leaked into aa. Wrapped generation now keeps production's
**DELAY 4** default unless the canonical wrapper explicitly supplies a strategy.
Aa's placement failure is therefore not evidence about production mapping.

Every stock diamond invocation now snapshots actual origins and independently
checks every resulting location, exact instance census and unchanged
**500/100 µm** displacement limits. Stock legalizer success alone was not
sufficient. Successful legalization boundaries additionally run fresh
`check_power_grid -net VPWR` and `-net VGND` before accepting output; inherited
PDN-generation zeros alone do not qualify newly placed power pins. Ad stops at
displacement before these new post-legalization power calls; their failure
propagation is unit-tested, and separate real read-only power audits are below.

Preserved: **1724.16 × 710.64 µm** die, **10.4 ns** period, **0.25 ns**
uncertainty, existing setup/hold margins, **85%** regional row-capacity limit,
U-shaped four paired-byte CPUs/eight nibbles/shared fetch, full four-LUT eFPGA,
eTPU, exactly one unchanged SRAM at **(60.48,80.64) µm / N**, **10 µm** halo,
20 µm horizontal PDN pitch and both SRAM power supplies. No timing exception,
DRC/`DRT-0349` bypass, power waiver, displacement rebasing or pre-legalizer
location move is used. Detailed routing was not reached, so this run does not
establish whether `DRT-0349` would recur.

### Actual run boundaries

All four launchers request the **full flow**, without a `to=` early stop.
An existing output is never reused for a changed source snapshot.

| Run | Mapping / guards | Actual last completed boundary | Failing gate |
| --- | --- | --- | --- |
| aa | Rejected accidental AREA 0 inheritance | Global placement | Stage 31 `DPL-0017`, `_700_` |
| ab | Correct DELAY 4; predates independent displacement audit | Stage 38 global routing, after stock detailed placement, CTS and post-CTS repair | Stage 40 post-GRT repair, `DPL-0017`, `clkload5` |
| ac | DELAY 4 plus independent raw-origin displacement | Stage 30 mid-PnR STA, after global placement | Stage 31 `fanout204`, x **577.884 µm** > **500 µm**, y **1.992 µm** |
| **ad** | **Final code**, including fresh post-legalization power calls | **Stage 30**, after synthesis/floorplan/PDN/harness/global placement | **Same stage 31 displacement failure** |

Fresh ad synthesis: **20,410 instances**, **316,647.9918 µm²** reported
synthesis cell area, **zero unmapped cells / zero synthesis check errors**,
and both production Yosys checkers pass. Synthesis area is not macro-inclusive
physical occupancy. All 17 canonical RTL sources are frozen and fingerprinted;
the exact single SRAM and host hierarchy pass the staged inventory.

Ad PDN generation reports actual **0 aggregate / 0 VPWR / 0 VGND** violations;
both grids report `PSM-0040` connected. The **20 `PDN-0110` missed-via warnings**
at the SRAM edge remain in the log; they were not suppressed or declared
resolved. Harness application warns that POWER/GROUND BTerms are ignored by
the template application. These warnings remain evidence, not a clean-warning
claim. Later global-placement state inherits the PDN counters and is **not** a
fresh legalized power result.

All eight ad pre-legalization capacity checks pass, including all inserted
helpers; this does not qualify their placement:

| Region | Cell area µm² | Available row area µm² | Utilization |
| --- | ---: | ---: | ---: |
| tiny0 | 20,851.085 | 49,669.200 | 0.4198 |
| tiny1 | 19,824.134 | 74,305.123 | 0.2668 |
| tiny2 | 19,824.134 | 74,305.123 | 0.2668 |
| tiny3 | 19,838.650 | 49,669.200 | 0.3994 |
| shared | 118,654.502 | 212,840.006 | 0.5575 |
| eFPGA | 42,048.720 | 101,987.424 | 0.4123 |
| SRAM | 16,189.891 | 85,632.422 | 0.1891 |
| eTPU | 66,011.501 | 240,651.130 | 0.2743 |

### Captured blocker and independent power checks

Ac's separate diagnostic replays stage 31 without altering its input, capturing
`diagnostic/raw.odb` immediately before stock diamond and
`diagnostic/legalized-rejected.odb` immediately after. The independent census
finds **21,114 standard cells**, **449 outside their assigned region** before
legalization, and **two** whose unchanged shared fence cannot be entered within
500 µm horizontally:

| New helper | Minimum x shift to fit its shared fence | Actual diamond x/y displacement |
| --- | ---: | ---: |
| `fanout204` | **575.164 µm** | **577.884 / 1.992 µm** |
| `wire208` | **732.879 µm** | **737.519 / 4.383 µm** |

Both names are absent from the stage-27 input netlist and inserted during
post-GPL repair. `fanout204`'s source is eTPU
`brick.accelerator.port.req_write`; its real downstream regions are **eTPU and
SRAM**, so the preserved cross-region policy keeps it shared. The complete
post-diamond census finds exactly **two** violations, max x **737.519 µm**,
max y **45.36 µm**. Merely increasing placement iterations cannot make those
raw origins satisfy the current fence and displacement contract. Further
advancement needs a valid insertion/ownership solution, not a moved origin or
relaxed guard. No RTL change is requested or made here.

Ab's independent stage-40 capture reproduces `DPL-0017 clkload5`; its raw census
has **25,189 standard cells / 471 outside / 22 minimum-displacement-impossible**
origins. This does not repair or qualify ab's earlier placement. Aa's
conservative and endpoint helper-policy experiments also fail stock diamond;
they stay target-only and are not the final production-default blocker.

Fresh read-only power checks use the real production OpenROAD:

- **Ab stage-36 post-CTS repair ODB:** **exit 0**, exactly one SRAM, **48,637
  PG terminals / 0 bad supplies**, exact VDD!/VDDARRAY!/VSS! connections, and
  fresh `PSM-0040` connected on **both** VPWR and VGND. This qualifies only the
  measured supplies/grid connectivity on that intermediate database, not its
  unaudited displacement, timing, routing or signoff.
- **Ac stage-27 unlegalized global-placement ODB:** **exit 1**, logical
  connections **40,821 / 0 bad**, but fresh PSM fails with unconnected/shorted
  shapes and `PSM-0069`. This is an unlegalized intermediate, not an accepted
  physical-power result; inherited zero counters do not replace this finding.
- **Ac rejected post-diamond raw capture:** **exit 1** on an unconnected newly
  added cell supply (`_591__740/VDD`), before the failed stock step could finish
  its supply reconnection. It is neither accepted nor repaired to claim a pass.

Logs/argv/scripts are in ac's `diagnostic/power-{ab-postcts,ac-rejected-dpl}*`,
`power-audit*`, `displacement-census*`, and ab's `diagnostic/`. An initial ac
combined census tried to load a second ODB into a populated OpenROAD process
and exited 1; the separate `displacement-census.tcl` corrects that audit-driver
error and exits 0. Neither failed audit is silently replaced. Final code run
ad independently reproduces ac's displacement failure.

**No timing closure is claimed.** Mid-PnR STA and inherited state metrics are
not final multi-corner timing acceptance. Detailed routing, extraction,
DRC/LVS/XOR/antenna/final STA and TT submission/precheck remain unqualified.

### Detached commands, resources and final states

Source and PDK mounts are read-only; generated sources, run/output/log/cache
paths are below the root `target/`. Jobs use UID:GID **1001:1002**, network
**none**, **512 pids**, explicit core/thread limits, persistent logs and separate
writable run/result/work mounts. No internal or overarching Docker timeout is
used; launches and polls are separate.

Aa launches at **4 CPUs / 12 GiB**. Ab launches at **4 CPUs / 12 GiB**, then is
explicitly reduced to **2 CPUs / 6 GiB** before ac starts; its update receipt is
`ab/resource-update-inspect.json`. Ac and ad each use **2 CPUs / 6 GiB**;
concurrent diagnostic jobs keep aggregate limits at or below **4 CPUs / 12 GiB**.
Memory-swap equals memory. Complete exact Docker argv/mounts/env/image are in
each `launch.json`; `container-final-inspects.json` includes all diagnostic
containers as well. No physical container remains running.

| Run | UTC interval on 2026-12-15 | Exit / OOM | Container ID prefix |
| --- | --- | --- | --- |
| aa | `06:45:18.488613474`–`06:46:29.644468090` | 1 / false | `b7e82cfa15a3` |
| ab | `06:54:33.655569927`–`06:59:31.494388380` | 1 / false | `4bc884dcd1db` |
| ac | `06:58:25.276478542`–`07:00:31.000304440` | 1 / false | `080d4e0dd5a6` |
| ad | `07:05:43.657051867`–`07:07:18.334548580` | 1 / false | `5a7b1a2db019` |

Actual final-code commands from the project root (completed immutable roots;
**do not rerun launchers into the same directories**):

```sh
python3 -B target/physical-audit/current-host-ad-20261215/prepare.py
python3 -B target/physical-audit/current-host-ad-20261215/launch.py
docker inspect physical-current-host-ad-20261215 --format '{{json .State}}'
python3 -B target/physical-audit/current-host-ad-20261215/validate-final.py
PYTHONPATH=/home/neo/dev/protocol_emulator PYTHONDONTWRITEBYTECODE=1 python3 -B target/physical-audit/current-host-ad-20261215/finish-evidence.py
```

Aa/ab/ac use their analogous saved preparation/launch scripts. Ac/ab diagnostic
capture launches are `diagnostic/launch.py`; all census/power Docker commands
are retained verbatim in their `*-launch.json` receipts. Evidence collection's
initial missing host `PYTHONPATH` failure is retained in
`ad/finish-evidence.log`; the corrected command above succeeds in
`finish-evidence-final.log`. `generation-command.json` retains the exact
`python3 -B -m scripts.librelane.staged.physical_config standalone` invocation,
including the immutable helper JSON, PDK and output paths.

Real TT precheck would run the pinned support-tools `precheck/precheck.py`
with `--gds <qualified-submission>.gds --tech ihp-sg13cmos5l` in its pinned
precheck environment. **It was not run:** none of aa–ad generated any GDS or
GDS.gz, and `target/tt-build/tt_submission` does not exist. No dummy GDS,
partial check or legacy unstaged build is substituted. `scripts/tt_precheck.sh`
remains the unchanged compatibility entry point to the Rust-owned workflow;
its legacy build does not install the staged factory.

### Fresh source, PDK, configuration and tool fingerprints

Support-tools remains **`53ac72e47ea11d042505263ca35e0a7683d12a86`**; enabled
PDK family `ihp-sg13` remains **`e73adb4045731ddec21634146d536380057f6a26`**.
The restored full enabled **ihp-sg13cmos5l** PDK has **1,717 files**, all hashed
in ad's `pdk-files-sha256.json`. Each generated physical manifest separately
verifies **714 source/PDK input records + 5 generated records**. All four
immutable manifests verify; ad's **29 source/harness preparation records**
also match live bytes with **zero mismatches**. Earlier aa/ab/ac snapshots
intentionally differ only in the recorded later physical-code changes; they
are not described as final-source runs.

Runtime: LibreLane **3.1.0.dev8**, Python **3.13.13**, Yosys **0.70 /
`28ba3cb926fe376fa05ebfc1b921747d011d4557`**, OpenROAD **26Q4**. Restored OCI
reference is
`ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa`,
local ID **`sha256:fc0f5fdcd3b020adf110d2fa650c1239edec41e37acf535b4e9dcde89ab08f83`**.
This outer image differs from historical `c575...`; the actual Yosys and
OpenROAD **ELF** hashes match historical production evidence below. Visible
Nix launcher hashes are different files, not substitute tool fingerprints.
Installed LibreLane Python/Tcl and executable-wrapper hashes are retained
per-run in `result/runtime-sha256.json`; aa's `tool-inventory.log`,
`tool-elf.log` and `openroad.build_env_info` retain actual tool provenance.

| Source / final ad artifact | SHA-256 |
| --- | --- |
| `systemverilog/rtl/br_brick.sv`, unchanged | `1b81c89fe875a73c1c4cd6635b3d075bf2be14a6df57ee0e00289f7014edf088` |
| `systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv`, unchanged | `c2e0432413a035a71711ba25d3b1890cd65a00f2d2c2df2ae1dca1f54789d881` |
| Canonical `tiny_tapeout/src/config.json`, unchanged | `7d75b82021768e1a3e6c279b0277a33e87d1476edaba269995d8b23af302256f` |
| Final `physical_config.py` | `9fd3773edc91e5307698944eff545630516e70d7fe3119395931b8b2200a2a96` |
| Final `physical.tcl` | `e31c7ec4893a34ee487ffa605d7d1c1b49f2f5d2d6ba5ee25680280b52a996e3` |
| Unchanged `plan.json` | `254f192510ba91427db1a3bf194bc750a7e1c807850caf59440ffb4666af4981` |
| ad generated config | `c2ff95880798d062245a53eea3345afebaa6410728aaa50607ee7d7172e79b24` |
| ad resolved config | `0de1cc2dd5fc2890e367e2102d9a41271ac6f5f61512ca33bcf7c681b9a6ab63` |
| ad generated physical manifest | `ffe7c0bd24ce3feecd59fdb6cdab546afa210f7328f7695a079fa206d846ca94` |
| ad preparation source manifest | `c1b664608ce69e06e01cbac06fabfb3b1e48c77dccbf29167295e27f76c8e966` |
| ad full enabled PDK manifest | `028f8082dac61f3366bb5bf9b967e7468d91a36bd122a17ca709d8200b51de5f` |
| Actual Yosys ELF | `58334195035f36a46ed09275a901e7f0f3cece56e05a70b8a22de6fdb222b575` |
| Actual OpenROAD hidden `.openroad-wrapped` ELF | `5ffd51bffc66d4f12b78f92ffeef47ba2685e2d0ae0120d9012645f9d3165435` |
| ad runtime manifest | `6137cf9b00e2c1fee5c16d0bee8ae0eb4cfbe63401db99bd6c965c045d85ab36` |
| Combined aa–ad `final-evidence.json` | `9c2b36fe8dad3f60793bc5580e895bb85158d2e4cf6c2c998c64940c2f645c6d` |

The combined receipt hashes **1,943 evidence files**; independent final
verification reports **zero mismatches** in `receipt-verification-final.json`.
`qualification-summary.json`, `stage-summary.json` and
`snapshot-verification-final.json` record the boundaries above without
promoting inherited timing/power metrics to fresh acceptance.

Final host validation: **138 staged tests (125 pass / 13 optional EDA
integrations skipped)**, **62 wrapper physical-contract tests**, `py_compile`,
Ruff format/check (`--no-cache`), strict mypy (`--explicit-package-bases`) and
scoped `git diff --check` all exit **0**. Exact argv/environment/executable
fingerprints/logs are in ad's `validation-commands.json` and
`validation-01.log`–`validation-07.log`. Optional foreground/timeout-based EDA
integrations were not enabled in violation of the detached execution policy;
the real detached runs above are the physical execution evidence. Final editor
diagnostics report no warnings/errors for the three changed Python modules.
No Git staging, deletion, branch or commit is performed.

## Final-review host-enabled wrapper — accepted production synthesis y and linked views z

**Fresh production synthesis and both enabled Yosys checkers pass for the
final-review generate-host/reset-gated RTL fingerprints below. Three-corner
linked library/port/logical-global-power audits pass. No STA or physical stage
is qualified.** v/x below apply only to their earlier recorded source, not
this final revision; accepted m CTS and helper diagnostics describe still
older RTL and remain separate diagnostic/physical evidence.

### Exact final-source revision and immutable inputs

New immutable evidence roots:

- **`target/physical-audit/current-host-y-20261215/`** — freshly materialized
  sources/PDK/config, production synthesis/checkers, host checks and receipt.
- **`target/physical-audit/current-host-z-20261215/`** — three-corner linked-only
  audit using **y's new netlist**, not v's netlist or any old flow state.

The source revision includes `br_brick`'s generate-time host mux and
`HOST_WIDTHS_VALID` fatal guard, plus TT `imem_we` gated by global `rst_n`.
No source logic was edited by this physical rerun. The manifest's **17 RTL
sources** were read fresh through their canonical aliases; y retains **32
source/config/rule/test records** (including both changed canonical RTL paths)
and **1,717 PDK files**, **1,749 verified records** in total. PDK pin remains
**`e73adb4045731ddec21634146d536380057f6a26`**. The only RTL differences from
v are the two files below; `y/source-revision-diff.patch` retains their exact
frozen v→y diff. Source identity is the recorded bytes, not Git HEAD alone.

| Canonical source (manifest alias) | Final-review SHA-256 |
| --- | --- |
| `systemverilog/rtl/br_brick.sv` (`tiny_tapeout/src/br_brick.sv`) | `1b81c89fe875a73c1c4cd6635b3d075bf2be14a6df57ee0e00289f7014edf088` |
| `systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv` (`tiny_tapeout/src/tt_um_protocol_emulator.sv`) | `c2e0432413a035a71711ba25d3b1890cd65a00f2d2c2df2ae1dca1f54789d881` |
| Current `tiny_tapeout/info.yaml`, read only | `61dccbe7bf37cfdbd24e760e08c451fe1d5e3ab27421cfb3f99f045fe3581118` |
| Canonical `tiny_tapeout/src/config.json`, unchanged | `7d75b82021768e1a3e6c279b0277a33e87d1476edaba269995d8b23af302256f` |
| y derived config, unchanged from v | `f77a39fd44502ebd6601c9592f8c40417510bb9073c8a32716f127356ce57d75` |
| y `input-manifest.json` | `dc52e19eaa8d0f9bfddb755c8f66782dc06acc4ce6f2b8e4cafec558c2ae1609` |

`src/config.json` still resolves to `tiny_tapeout/src/config.json`.
The canonical, derived **and resolved** configs match v; all PDK bytes and
production tool fingerprints match. **98** retained LibreLane Python runtime
files compare identical to v, including the synthesis metric and checkers.
Both `ERROR_ON_UNMAPPED_CELLS` and `ERROR_ON_SYNTH_CHECKS` stay **true**;
`ERROR_ON_PDN_VIOLATIONS` and all other production power guards are unchanged.
No diagnostic binary or checker patch is used.

The **10.4 ns** clock, **0.25 ns** uncertainty, **0.05 ns** setup margin,
**0.1/0.05 ns** PL/GRT hold margins, **500/100 µm original-input displacement**,
**85%** capacity policy, fanout **8**, **1724.16 × 710.64 µm** fixed die,
SRAM **(60.48, 80.64) µm / N** origin, **10 µm** halo, all views/supplies and
PDN geometry are unchanged. No helper relocation, displacement rebasing,
timing exception, pre-DPL freeze or physical optimization was performed.

### Accepted production synthesis and linked-only results

Production Classic executes only stages **01–08**, stopping at
**`Checker.YosysSynthChecks`**, with both actual production checkers passing.
Subsequent Classic “80/80 / Flow complete” progress represents **skipped
stages**, not physical completion. `y/result/synthesis-acceptance.json` records:

| Production metric | Final-review y |
| --- | ---: |
| Instances | **20,410** |
| Reported synthesis cell area | **316,647.9918 µm²** |
| `design__instance_unmapped__count` | **0** |
| `synthesis__check_error__count` | **0** |
| Lint errors / timing constructs / warnings / inferred latches | **0 / 0 / 0 / 0** |

SRAM area remains unknown in the synthesis statistic: the reported area is
**not macro-inclusive physical occupancy**. The independent flat census
checks expected logical wrapper ports and exactly one
**`brick.data_sram.u_macro`**. Synthesis acceptance is not formal equivalence
or timing qualification. y only prepares the linked-driver Tcl; unlike the
old v audit, it does not execute a no-Liberty OpenROAD link.

z loads exact LEF/Liberty views and y's newly synthesized netlist with the
installed production global-connections implementation, canonical literal
supply hooks and public `pe_regions::members`. All three configured corners
pass independently with **exit 0 / 0 warnings**:

- `nom_fast_1p32V_m40C` — unchanged configured SRAM **m55C** file.
- `nom_slow_1p08V_125C`.
- `nom_typ_1p20V_25C`.

Each checks **49 used Liberty master definitions**, the exact single SRAM,
**43 SRAM signal-bit pins + 3 exact bus headers**, **11,239 CPU cells /
187,449.29280000448 µm²**, and **40,821 PG terminals / 0 bad**.
VDD! and VDDARRAY! connect to VPWR; VSS! connects to VGND. The literal
wrapper-prefixed CPU and exact dotted macro selectors remain unchanged.
Nine Liberty hashes and exact synthesis receipt/netlist references are in
`z/input-manifest.json`; measurements and commands are in
`z/result/corner-results.json`, with per-corner `tool.log` and
`linked-inventory.tcl-list` files.

**These are linked-view and logical global-power audits only.** No floorplan,
rows, macro placement, PDN grid/physical connectivity/PSM, standard-cell
placement, STA, CTS, routing or signoff was run. Full staged-U ownership,
helper lifecycle, capacity and fresh physical-power integration for this
wrapper remains absent. Its legacy CPU fence is not a substitute; stop
physical advancement until that contract is integrated and qualified.

### Actual launches, production pins and final verification

Both jobs ran **detached/offline**, user **1001:1002**, with read-only sourced
snapshots and separate writable `target/` run/evidence/temp mounts. y uses
**4 CPUs / 8 GiB**, swap **8 GiB**, pids **512**; z uses **2 CPUs / 4 GiB**,
swap **4 GiB**, pids **256**. There is **no internal or overarching job
timeout**; final states were polled separately. Complete Docker argv is in
each `launch.json`; `launch-result.json` and `final-inspect.json` retain launch
and final exit/resource/mount evidence. Both launch directly, without the old
v mountpoint recovery or w audit-fixture failure.

| Run | Final UTC interval, 2026-12-15 | Exit / OOM | Container ID |
| --- | --- | --- | --- |
| y | `01:21:52.314573932`–`01:22:14.594725226` | **0 / false** | `eaba6e864b432e38556c3982b527bcd94f1652b4befc444d81faef4b5960621d` |
| z | `01:22:28.416097749`–`01:22:33.448255811` | **0 / false** | `14b8387fc59de66b6999d62b3f1d70d1f8dc46c2b61d8b82e314616938f28f19` |

Executed commands (completed immutable roots, **do not rerun these launchers
against the same directories**):

```sh
python3 -B target/physical-audit/current-host-y-20261215/prepare-current.py > target/physical-audit/current-host-y-20261215/preparation.log 2>&1
python3 -B target/physical-audit/current-host-y-20261215/launch.py
python3 -B target/physical-audit/current-host-y-20261215/validate-current.py
docker inspect physical-current-host-y-20261215
python3 -B target/physical-audit/current-host-z-20261215/launch.py
docker inspect physical-current-host-z-20261215
python3 -B target/physical-audit/current-host-y-20261215/finish-evidence.py
```

Production image remains
**`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`**;
LibreLane **3.1.0.dev8**, Python **3.13.13**, Yosys **0.70 /
`28ba3cb926fe376fa05ebfc1b921747d011d4557`**, OpenROAD **26Q4**, OpenSTA
**3.1.0**, Verilator **5.054**. Exact installed runtime and actual Yosys/OpenROAD
ELFs are retained in y; no diagnostic tool pin is promoted.

| Artifact | SHA-256 |
| --- | --- |
| Production Yosys ELF | `58334195035f36a46ed09275a901e7f0f3cece56e05a70b8a22de6fdb222b575` |
| Production OpenROAD ELF | `5ffd51bffc66d4f12b78f92ffeef47ba2685e2d0ae0120d9012645f9d3165435` |
| y accepted netlist | `a412cf14d2816beb5dc166cb2074b3013dba04e43767c7c3128aad305dd7a67f` |
| y `result/synthesis-acceptance.json` | `27d7be5c5b53355cca9d95ad5c4b765a5a37a591ee2b519064db9d468943c781` |
| y `result/resolved-config.json` | `36b8be64818fbf0f922af25665fe17adf203e5cf17c5195e1da3179348a99b12` |
| y `result/tool-manifest.json` | `465105810cd552b84280ebba220a917a4d16d8be416145d74f39138d39beec3d` |
| y `result/run.log` | `79ba55ddcb7cc6f01e9fd1aaf3fb679e6d9f34765fb8c3a4be757296e012999e` |
| y synthesis `reports/stat.json` | `815029785a6a7e456725f5f88c9cc2c21204d76374c73238eeafcc2e5fba32d0` |
| z `input-manifest.json` | `48d9940fa18d234edfddd7600800671caddfb2cbd7de53b9bcce6bf99c4b9e2f` |
| z `result/corner-results.json` | `59d3b16006b29807158310fc8c09633eef1c496260c9de74fd61b92ffb70b38b` |
| y combined `final-evidence.json` | `fd8caadd4dc39167c1b3a6bd4b58b0fb06ef92c7e6e810cc307ef3f3feccdce8` |

The combined receipt hashes **511** exact evidence/runtime/run/binary files.
`y/snapshot-verification-final.json` verifies all **1,749** new inputs, derived
config, y/z payloads and live source with **zero mismatches**; it also verifies
v's frozen inputs and combined receipt remain untouched.
`y/qualification-summary.json` records accepted scope, exact source revisions,
container results, unchanged guards and outstanding physical blocker.

Scoped host checks were rerun: `py_compile`, Ruff format/check (`--no-cache`),
strict mypy, **62 wrapper tests**, **129 staged tests (116 pass / 13 optional
integrations skipped)** and scoped `git diff --check` all exit **0**. Exact
argv/environment/executable fingerprints/logs are retained in
`y/validation-commands.json`; host Python **3.14.10**, Ruff **0.17.5**, mypy
**2.4.0**. Optional `STAGED_*` integrations are unset; caches/temp stay under
y's `work/`. Documentation-only final review is retained separately in
`y/final-owned-review.json`, without rewriting completed run evidence.

This rerun edits only these owned staged docs outside `target/`. No RTL,
physical config, manifest/info, root docs/global STATUS, staging or commits
were changed. The coordinator's separately reported functional/Veryl gates
are not substituted for these newly executed production checks.

## Current host-enabled wrapper — accepted production synthesis v and linked views x

**Historical pre-final-review source only: v synthesis and x three-corner
linked audits do not qualify the later generate-host/reset-gated RTL.** The
acceptance below applies only to its recorded source hashes. No final-tree
acceptance is inferred from v/x. No STA, floorplan, physical PDN, placement,
CTS, route or signoff stage was qualified. Full staged-U/ownership/helper/capacity integration for this wrapper
is still absent; its legacy CPU fence is not a substitute. Accepted m CTS and
all helper diagnostics below remain results for an older frozen RTL revision,
not qualification of this host-enabled wrapper.

### Coherent root correction, not a checker workaround

The u rejection below counted a **defined retained `$paramod` module** as an
unmapped cell under `SYNTH_HIERARCHY_MODE: "keep"`. The canonical alias
`src/config.json` resolves to `tiny_tapeout/src/config.json`. It now uses the
pinned runtime's supported **`deferred_flatten`**, optimizing hierarchically
before flattening. Both `ERROR_ON_UNMAPPED_CELLS` and `ERROR_ON_SYNTH_CHECKS`
are explicitly **true**, preserving their enabled defaults. No production
metric, checker or tool source is patched: `v/production-runtime-comparison.json`
compares **98 Python runtime files** from u and v with identical SHA-256s.

This is not a one-key change. The corresponding physical contract now uses:

- Source hierarchy **`brick/data_sram/u_macro`**, but exact post-flatten
  instance **`brick.data_sram.u_macro`**, with exactly one unchanged SRAM master.
- Literal anchored global hooks
  **`^brick[.]data_sram[.]u_macro$ VPWR VGND VDD! VSS!`** and
  **`^brick[.]data_sram[.]u_macro$ VPWR VGND VDDARRAY! VSS!`**.
- Literal wrapper-prefixed CPU selection **`^brick[.]cpu[.]`** in
  `tiny_tapeout/src/pdn_region_helpers.tcl`. The production
  `pdn_regions.tcl` entrypoint validates inventory before sourcing the default
  PDN grid, then creates the CPU fence. Missing/extra/wrong-path/wrong-master/
  soft macros, empty CPU selection, missing rows and CPU-region overflow
  **fail closed**, rather than silently omitting the fence. The existing
  **0.6** utilization, **2.0** aspect, site snapping and **95%** fit policy
  are retained. These are legacy CPU hooks, not full staged-U hooks.

The only canonical behavioral-key differences from u are hierarchy mode,
explicit enabled checker defaults, macro instance spelling and the two exact
supply selectors. All macro view bytes, **(60.48, 80.64) µm / N** placement
contract, **236.8 × 64.36 µm** LEF size, **10 µm** halo, **1724.16 × 710.64 µm**
fixed die, **500/100 µm original-input displacement**, **10.4 ns** period,
**0.25 ns** uncertainty, **0.05 ns** setup margin, **0.1/0.05 ns** PL/GRT hold
margins, **85%** capacity policy, fanout **8**, PDN geometry and all power guards
are unchanged. No helper moved, no displacement baseline changed, no new
pre-DPL input was frozen, and no old snapshot was modified. Existing disabled
KLayout switches remain disabled checks, not signoff passes.

### New sourced input and actual production synthesis

Evidence roots (all relative to `target/physical-audit/`):

- **`current-host-v-20261215/`**: fresh production synthesis, first linked
  inventory/global-power audit, host validation and final combined receipt.
- **`current-host-w-20261215/`**: rejected extra-audit fixture; retained intact.
- **`current-host-x-20261215/`**: corrected three-corner linked-only view audit.

v newly materializes the current manifest's **17 host-enabled RTL sources**,
**30 source/config/rule/test records** and **1,717 PDK files**: **1,747** verified
inputs, PDK pin **`e73adb4045731ddec21634146d536380057f6a26`**. It does not
reuse an old netlist or flow state. RTL bytes are identical to u; v differs in
the coherent physical contract above. The final verifier rechecks both u/v
frozen snapshots and derived configs, all v/w/x payloads, and then-live v source
records with **zero snapshot/payload/live-v mismatches at that time**. The later
final-review RTL differs as recorded in y above. Git HEAD alone is not
the source identity of this concurrent working tree.

Installed production Classic is deliberately stopped at
**`Checker.YosysSynthChecks`**. Only stages **01–08** execute; the later
“80/80 / Flow complete” display means subsequent stages were **skipped**, not
physical completion. `v/result/synthesis-acceptance.json` records the scope and
actual production checker results:

| Production metric | v result |
| --- | ---: |
| Leaf instances | **20,483** |
| Reported synthesis cell area | **317,862.4302 µm²** |
| `design__instance_unmapped__count` | **0** |
| `synthesis__check_error__count` | **0** |
| Lint errors / timing constructs / warnings / inferred latches | **0 / 0 / 0 / 0** |

The SRAM area remains unknown in this synthesis statistic; this is **not
macro-inclusive physical occupancy**. The independent flat census finds the
exact single dotted SRAM and expected wrapper ports, but does not replace the
production checkers. Acceptance is **synthesis only**, not formal equivalence
or timing closure.

Exact generated command/config/extra JSON, netlists (including the intermediate
hierarchical netlist), states, logs and reports are retained under
`v/work/runs/current-host-v-20261215/06-yosys-synthesis/`, followed by
`07-checker-yosysunmappedcells/` and `08-checker-yosyssynthchecks/`.
`v/result/runtime-package/librelane/`, `openroad-elf`, `yosys-elf`,
`resolved-config.json` and `tool-manifest.json` retain actual runtime evidence.

### Linked-only macro/view/global-power validation

The v linked audit loads the accepted netlist/LEFs and actual installed
`set_global_connections.tcl`, canonical supply selectors and public
`pe_regions::members`. It finds exactly **`brick.data_sram.u_macro`**, selects
**11,315 CPU cells / 188,690.34240000419 µm²**, and checks **40,967 PG
terminals**, **0 bad**. VDD! and VDDARRAY! connect to VPWR; VSS! to VGND.
Because that first audit deliberately did **not** load Liberty, its **48
`ORD-2011` missing-Liberty warnings are retained**, not hidden or interpreted
as timing acceptance.

w loads the fast-corner libraries with no warnings, and passes inventory and
logical PG checks, then **fails its custom port assertion**: OpenSTA returns
three bus-header objects in addition to expanded bit pins. This is a rejected
audit-fixture error, not a demonstrated target pin mismatch. A new x payload
corrects the expectation by requiring **both exact bus-header and expanded
bit-pin sets**, not by skipping unknown pins or weakening production checks.

x reuses only v's accepted synthesized netlist and read-only source/PDK
snapshot; it independently links all three configured views:

| Configured corner | SRAM file temperature | Result |
| --- | --- | --- |
| `nom_fast_1p32V_m40C` | **m55C**, unchanged configured SRAM view | Exit **0**, **0 warnings** |
| `nom_slow_1p08V_125C` | **125C** | Exit **0**, **0 warnings** |
| `nom_typ_1p20V_25C` | **25C** | Exit **0**, **0 warnings** |

Each audit verifies **48 used Liberty master definitions**, **43 SRAM signal
bit pins + 3 exact bus headers**, the same exact single macro and CPU selection,
and **40,967 PG terminals / 0 bad**. Nine Liberty hashes and the exact v
receipt/netlist references are in `x/input-manifest.json`; commands and
measurements are in `x/result/corner-results.json`, with per-corner tool logs
and linked inventories. **These are logical linked-view/supply checks only:**
no floorplan, rows, macro placement, PDN grid, physical connectivity/PSM,
placement, STA or ODB freeze was performed.

### Exact launches and immutable production tools

All three jobs use immutable production image
**`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`**.
v is **detached/offline 4 CPUs / 8 GiB**, swap **8 GiB**, pids **512**;
w/x are **detached/offline 2 CPUs / 4 GiB**, swap **4 GiB**, pids **256**.
All use user **1001:1002**, read-only sourced inputs, separate writable
`target/` evidence/temp mounts, and **no timeout inside the container**.
Final states are polled separately; complete argv/mounts are in each
`launch.json`. These completed commands are evidence, **not commands to rerun
against the same immutable directories**:

```sh
python3 -B target/physical-audit/current-host-v-20261215/prepare-current.py
python3 -B target/physical-audit/current-host-v-20261215/launch.py
docker start physical-current-host-v-20261215
python3 -B target/physical-audit/current-host-w-20261215/launch.py
python3 -B target/physical-audit/current-host-x-20261215/launch.py
docker inspect physical-current-host-v-20261215
docker inspect physical-current-host-w-20261215
docker inspect physical-current-host-x-20261215
```

v's initial Docker launch failed **before any process ran**: CLI exit **125**,
created-state exit **128**, because the read-only snapshot lacked the empty
nested `tiny_tapeout/src/runs` mountpoint. Only that empty directory was added;
then the same never-started container was started detached. No sourced or
payload bytes changed. `launch-failure-inspect-{0,1}.log`,
`mountpoint-recovery-command.json`, `mountpoint-recovery.log` and
`started-inspect.json` preserve the infrastructure failure and recovery.

| Run | Final UTC interval, 2026-12-15 | Exit / OOM | Container ID |
| --- | --- | --- | --- |
| v | `00:04:28.044905534`–`00:04:59.315535815` | **0 / false** | `d543bd5bd5b728ad4ed1172c68de0c44434445b8e9d79ed2e97a2ff3b91b1ef3` |
| w | `00:07:59.587624326`–`00:08:02.46316135` | **1 / false** | `44535da2955728202ad5fc4a5a1aab654c2a6b4fe1ed0bb6ae3825ef44d94021` |
| x | `00:08:47.906428817`–`00:08:52.948572551` | **0 / false** | `916713d619a2f93c59a0eaa8dce192042d9ac119f528299c4e4f1cb1490a54b6` |

Actual production versions: LibreLane **3.1.0.dev8**, Python **3.13.13**,
Yosys **0.70 / `28ba3cb926fe376fa05ebfc1b921747d011d4557`**,
OpenROAD **26Q4**, OpenSTA **3.1.0**, Verilator **5.054**. This is the
installed production OpenROAD binary, **not** the older diagnostic patch.

Selected **SHA-256** (all other inputs/commands/reports in manifests/receipt):

| Input / artifact | SHA-256 |
| --- | --- |
| Host-enabled `br_brick.sv` | `358e8a69acea916fbc2d307a15d3a0cc1695a59788175aa57ebdc001db9c424c` |
| Host-enabled TT wrapper | `403dbad96dcb006bc9df7b6959a3d42a992be8e2281984c4ab89d2d20cc19e9c` |
| Canonical config | `7d75b82021768e1a3e6c279b0277a33e87d1476edaba269995d8b23af302256f` |
| `pdn_regions.tcl` | `0bc3d5c016a29ddf7f64b1596246e6a59f5554797b696fe34bccf084f7db0d02` |
| `pdn_region_helpers.tcl` | `41485e53f4f0193bfcc60d5374a3a2753010c39121b711afe04c96cd03bb405f` |
| `tb_tt_wrapper_regions.tcl` | `722e961830b80e3ffaf2c0cb39f0f8fddc30f879aff834d5f6c116355aec66bb` |
| `test/test_physical_config.py` | `e8f30bb477a0c33eefd50caae00f83e227f9b56598cbc83e5a10410f9e11e6ff` |
| v derived config | `f77a39fd44502ebd6601c9592f8c40417510bb9073c8a32716f127356ce57d75` |
| v `input-manifest.json` | `1966d62d6f33dee133b2144d35abe68c70fb63393ad2e0494461b47508217c36` |
| v accepted netlist | `3850e471c870412c66d9b29f9f866c158db921961a4bb8df74ab79e4fc1d0580` |
| v synthesis acceptance | `86351487426b2f1d33c7df01e362ae50b5b9915fc5a6c99d52dcbc4f420392a3` |
| v `result/resolved-config.json` | `36b8be64818fbf0f922af25665fe17adf203e5cf17c5195e1da3179348a99b12` |
| v `result/tool-manifest.json` | `ee93b5875545b756cf35212e249b03674e5b39452a7382d212cfd8f383a4bb3e` |
| Production Yosys ELF | `58334195035f36a46ed09275a901e7f0f3cece56e05a70b8a22de6fdb222b575` |
| Production OpenROAD ELF | `5ffd51bffc66d4f12b78f92ffeef47ba2685e2d0ae0120d9012645f9d3165435` |
| v `result/run.log` | `525a9a3023a7ca60f8b917e89d78229f04abdb38508f81c15bd4cd5bc95141c9` |
| v synthesis `reports/stat.json` | `7fc6df641a41505c228dd9dd8e27c58b04362d1241caf06c369c1b6bde405cab` |
| x `input-manifest.json` | `b39c49c489efa702c24d9c77c04c231bc5fb946258c02000242ac54fe2fc9dee` |
| x `result/corner-results.json` | `fdc769f45a750c6a00e221b204b3b42e6810f50c5c957bf1577d6f1e9fc8de18` |
| v combined `final-evidence.json` | `40983341bc2db22e424b2402276d729547a66ccc8f4e2f6152279f837b4effc2` |

The combined receipt hashes **543** evidence/runtime/run/binary files,
including v's accepted synthesis and both rejected w / passing x audits.
`v/qualification-summary.json` records exact stage boundaries, retained
nonpasses and blockers. `v/snapshot-verification-final.json` checks frozen/live
source identity; the input manifests separately enumerate all source/PDK bytes.

### Regressions and remaining physical blocker

`test/test_physical_config.py` now distinguishes source versus flattened paths,
requires supported deferred flatten and both enabled Boolean checkers, locks
single-macro views/supplies/geometry, rejects broadened hooks, and exercises the
public region entrypoints through
`scripts/librelane/staged/tb_tt_wrapper_regions.tcl`. The Tcl fixture fakes
OpenDB beneath those entrypoints; it is not placement/power evidence.

Host Python **3.14.10**, Ruff **0.17.5**, mypy **2.4.0**. Exact argv,
environment, executable hashes, UTC intervals and logs are retained by:

```sh
python3 -B target/physical-audit/current-host-v-20261215/validate-current.py
python3 -B target/physical-audit/current-host-v-20261215/finish-evidence.py
```

All seven validation commands exit **0**: `py_compile`, Ruff format/check
(`--no-cache`), strict mypy, **62 wrapper tests**, **129 staged tests
(116 pass / 13 optional integrations skipped)**, and scoped `git diff --check`.
All `STAGED_*` optional-integration variables were removed; caches and temp
stay under v's `work/`. Final documentation-only review is separately retained
in `v/final-owned-review.json`, without rewriting the completed run receipt.

**Stop here before physical advancement.** The full staged-U region,
connectivity ownership, helper lifecycle, capacity and fresh physical power
gates are not integrated for this host-enabled wrapper. The corrected legacy
CPU fence and logical supply connections cannot qualify floorplan or physical
PDN connectivity. No STA/floorplan/placement/CTS/route/signoff ran. Old m CTS,
helper-origin diagnostics and the setup/slew investigation below remain
**old-source evidence**, not current timing or production-placement acceptance.
No RTL, manifest/info, global docs/STATUS, staging or commits were changed by
this correction.

## Current host-enabled wrapper — fresh production preflight t/u

**Historical rejection, superseded for synthesis by v above.** At t/u,
current-source schema and lint passed, but the synthesis checker rejected u;
no current-source synthesis, STA or physical stage was then accepted. Accepted
m CTS and all helper diagnostics below describe an older frozen RTL revision,
not this host-enabled wrapper. No old netlist/state was used for t or u.

### New sourced target and unchanged boundaries

Evidence roots:

- **`target/physical-audit/current-host-t-20261215/`** — first schema attempt.
- **`target/physical-audit/current-host-u-20261215/`** — fresh retry after the
  type-only config correction; also holds the final investigation/check logs.

Each run materializes the **17 current RTL sources** listed by the corrected
`tiny_tapeout/info.yaml`, including wrapper `.SRAM_HOST(1'b1)`, and sources the
canonical `tiny_tapeout/src/config.json` through its resolved aliases. Each
`input-manifest.json` records **26 source/config/test inputs + 1,717 PDK files**,
resolved source paths, sizes and SHA-256. Each process verified all **1,743**
files before loading its config. `u/snapshot-verification-final.json` rechecks
both snapshots and derived configs with **zero mismatches**. At the end of
t/u's investigation, live inputs still matched u; t differed only in the
corrected config and regression test. No concurrent source changes were
imported during execution. v's later config/hook/test differences are recorded
separately above.

The PDK pin remains **`e73adb4045731ddec21634146d536380057f6a26`**. The target
retains one `brick/data_sram/u_macro`, all three Liberty views, fixed
**(60.48, 80.64) µm / N** origin, both VPWR supply bands and VGND. The
**1724.16 × 710.64 µm** fixed die, **10 µm** macro halo, **500/100 µm** original-
input displacement, **10.4 ns** clock, **0.25 ns** uncertainty, **0.05 ns**
setup margin, **0.1/0.05 ns** PL/GRT hold margins, **85%** capacity policy,
fanout **8**, PDN geometry and fail-on-power guards are unchanged. There is
no new pre-DPL input, helper relocation, displacement baseline or timing
exception. Existing disabled KLayout switches are not signoff passes.

The bare-brick staged factory is **not** a substitute for the host-enabled
wrapper: its default parameter and unprefixed ownership/PDN contract differ.
These runs use the installed production **Classic only through a requested
`OpenROAD.STAPrePNR` hard stop**, before any floorplan/PDN/placement. They do
not replace the guarded staged placement factory or qualify the legacy
wrapper's advisory `pdn_regions.tcl` as complete U-flow hooks. The runs stop
earlier than that hard stop because of the failures below.

### Completed execution, correction and actual blocker

| Run | Final UTC interval, 2026-12-14 | Result |
| --- | --- | --- |
| t | `23:39:19.503302205`–`23:39:22.042253679` | Exit **1**, not OOM; strict v2 schema rejects eleven integer Boolean values; no synthesis |
| u | `23:41:16.18212732`–`23:41:32.098920128` | Exit **1**, not OOM; schema/lint pass, netlist emitted, `Checker.YosysUnmappedCells` rejects **1** |

The root correction in `tiny_tapeout/src/config.json` changes only JSON types,
not enabled/disabled behavior: `RUN_LINTER`, `LINTER_INCLUDE_PDK_MODELS`,
`RUN_CTS`, `PDN_MULTILAYER`, `GRT_ALLOW_CONGESTION` and
`MAGIC_WRITE_LEF_PINONLY` become `true`; `RUN_KLAYOUT_XOR`, `RUN_KLAYOUT_DRC`,
`DESIGN_REPAIR_BUFFER_OUTPUT_PORTS`, `PDN_CORE_RING` and `MAGIC_DEF_LABELS`
become `false`. The dedicated regression rejects integers, strings, null and
inverted Boolean states for all eleven flags. u proves production schema
loading proceeds after this correction; all RTL bytes are identical to t.

u's four lint stages complete with **0 errors, 0 timing constructs, 0 warnings
and 0 inferred latches**. Yosys reports **20,627 leaf instances**,
**319,056.3054 µm²** cell area, **0 synthesis-check errors**, but **1 unmapped
instance**. The SRAM's area is reported as unknown by this synthesis statistic;
that cell-area number is **not macro-inclusive physical occupancy**.

`u/hierarchy-checker-rootcause.json` isolates the rejection:

- `06-yosys-synthesis/reports/stat.json:design.num_cells_by_type` includes
  **`$paramod\br_brick\SRAM_HOST=1'1: 1`** as a retained submodule under
  canonical `SYNTH_HIERARCHY_MODE: "keep"`. This module is **defined** in the
  generated JSON/Verilog, not an unknown leaf.
- The actual installed production `runtime-package/librelane/steps/pyosys.py`,
  **lines 697–710**, sums every `$`-prefixed type except `$assert` into
  `design__instance_unmapped__count`; it does not exclude defined hierarchy.
  `steps/checker.py:141–155` rejects this count with
  **`ERROR_ON_UNMAPPED_CELLS=True`**.
- Read-only recursive `result/netlist-leaf-census.json` independently finds
  **20,627 leaves, 0 unknown leaves and exactly one
  `brick/data_sram/u_macro`**. This diagnosis **does not override the production
  metric, disable the checker or accept synthesis**.

**Blocker at u, resolved for synthesis by v above:** retained parameterized
hierarchy versus the pinned production metric implementation. At that point,
compatibility needed coherent correction before a new run. The staged target's
`deferred_flatten` was a possible direction,
not a validated one-key fix: dotted macro paths, wrapper-prefixed CPU/U
ownership and PDN selection must agree first. No tool patch, hierarchy-policy
change or checker bypass was applied to t/u. STA, floorplan, PDN, placement, CTS,
routing and signoff **did not run**; no power/placement/timing acceptance is
inferred from missing metrics.

### Exact launch, source and tool evidence

Both jobs use immutable image
**`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`**,
**detached/offline 4 CPUs / 8 GiB**, memory-swap **8 GiB**, pids **512**, user
**1001:1002**, read-only source snapshots and separate writable `target/`
run/temp/evidence mounts. There is **no timeout inside either container**;
final states were polled separately. Full Docker argv is retained in each
`launch.json`, not reconstructed from this prose. These are completed,
unique-name launches, **not commands to rerun against the same directories**:

```sh
python3 -B target/physical-audit/current-host-t-20261215/launch.py
python3 -B target/physical-audit/current-host-u-20261215/launch.py
docker inspect physical-current-host-t-20261215
docker inspect physical-current-host-u-20261215
```

Container IDs: t **`f8bea77304dc8fef144f1f0c9bf62674aada2c585dcfb70a537d2a9f4ecca685`**;
u **`165e02117ebe5ff32017fbbe1c9484c11c166d3a28635448eb4fd0a59cb9f7de`**.
`final-inspect.json` retains resources, mounts, exact times and exit/OOM state.

Production versions: LibreLane **3.1.0.dev8**, Python **3.13.13**, Yosys
**0.70 / `28ba3cb926fe376fa05ebfc1b921747d011d4557`**, OpenROAD **26Q4**,
OpenSTA **3.1.0**, Verilator **5.054**. OpenROAD/STA versions were captured,
**not executed as physical/STA stages**. u retains the runtime package,
launchers and actual wrapped Yosys/OpenROAD ELF binaries; the latter are not
the older diagnostic build. `06-yosys-synthesis/COMMANDS`, its config/extra
JSON, logs, state and reports retain the exact synthesis command and inputs.

Selected **SHA-256** (all remaining hashes are in the manifests/receipt):

| Input / artifact | SHA-256 |
| --- | --- |
| Current manifest `tiny_tapeout/info.yaml` | `61dccbe7bf37cfdbd24e760e08c451fe1d5e3ab27421cfb3f99f045fe3581118` |
| Host-enabled `br_brick.sv` | `358e8a69acea916fbc2d307a15d3a0cc1695a59788175aa57ebdc001db9c424c` |
| Host-enabled wrapper | `403dbad96dcb006bc9df7b6959a3d42a992be8e2281984c4ab89d2d20cc19e9c` |
| Corrected canonical config | `81e516170125317fcc24f789cddc6d2c49233b10ebb3d85f0f7e156e2f955798` |
| t derived config | `9edbefa283aba6ff03e383b6a32d8c3f51302f349c1aa16579900f7b40690c2a` |
| u derived config | `ae2fcadfef1c5373157f385d5bef16596eb1d0793bf0a8d35afad23205ea3540` |
| u `input-manifest.json` | `b8e4e533086ba75f972599b304b91d8c9b80597d25657f96702c52ca41d2e73d` |
| u `result/resolved-config.json` | `00f30f629cbec5f75d8b32f6f02e092f9e7c2d93006f6997b921eb64da2a450d` |
| u `result/tool-manifest.json` | `23178d9e75c55ca3c69fc38b9cf58c3af2548d08b445547b1645c2b7c58eb174` |
| Production Yosys ELF | `58334195035f36a46ed09275a901e7f0f3cece56e05a70b8a22de6fdb222b575` |
| Production OpenROAD ELF | `5ffd51bffc66d4f12b78f92ffeef47ba2685e2d0ae0120d9012645f9d3165435` |
| u `result/run.log` | `15eb9ad98bc47133411b4696997a6a9773b0c4ad1d0c5c906febe1928489c12c` |
| u synthesis `reports/stat.json` | `c8b9e9a0abfe79d58cdb14829bcf99f1e53c9132c788becfc6611ad89b27b99d` |
| u generated `.nl.v` (rejected checkpoint) | `f4d5ae4425a07b5f2f9f4cfc71ade717c9349f059655e56bc0fd681d9145909b` |
| u `final-evidence.json` | `7cfb5f3fb3cab349863af98d9ebc843acf8cc4de5f9eeb5158f7f199317676f1` |

`final-evidence.json` hashes **504** retained evidence/runtime/run/binary/old-
report files. The separate input manifests enumerate all source/PDK bytes;
Git HEAD alone is not the source identity of a concurrent working tree.

### Separate read-only investigation of old setup/slew failure

The reports here remain **old diagnostic/rejected**, not production acceptance
or current-host RTL qualification. No old ODB was optimized, refrozen or edited.
`u/old-report-excerpts.txt` retains source line numbers and full report hash;
`old-timing-investigation.json`, `old-chain-inspection.{tcl,tsv}` and
`old-net-connectivity.{tcl,log}` retain the calculations and static dictionary
queries against `helper-rootcause-m-s/replay-v1/`.

- Worst slow setup path, `tool.log:177687–177874`:
  `cpu.u_core._1075_/Q → zero_hi_out`, arrival **8.981323 ns**, required
  **8.070000 ns**, slack **−0.911323 ns**. A **24-cell** `sg13cmos5l_buf_1`
  chain (`rebuffer4431…4409`, then `rebuffer4377`) consumes **2.493269 ns**
  from the first A to last X. All 24 are absent at accepted CTS and already
  exist after **setup** repair in `physical_tiny0`; **23** share creation
  origin **(797.418, 436.582) µm**. This points to repeated setup rebuffering /
  coincident origins for a future optimizer investigation, **not a proven
  complete algorithmic cause or permission to delete/move frozen buffers**.
- Second path, `177877–178026`, from `efpga_memory._380_` to
  `accelerator.port._1314_`, has **−0.285548 ns** slack. `hold6661/6662` add
  **0.631999 / 0.636693 ns** cell delay; they appear during hold repair, not
  setup. Other slow logic and fanout also contribute.
- `A_MEN/A_REN` share `data_sram.ce`, driven by
  `sram_arbiter._459_/Y`, **`sg13cmos5l_nor2_1`**, at
  **(308.64, 196.56) µm**, with **two SRAM + four standard-cell sinks**.
  `A_DIN[4]` is driven by `sram_arbiter._327_/Y`,
  **`sg13cmos5l_a21oi_1`**, at **(327.84, 204.12) µm**, with one macro sink.
  Their topology/master/location are unchanged through setup → hold → DPL;
  both drivers predate repair. Reported slew is **0.82 / 0.82 / 0.68 ns**
  against rounded **0.60 ns** limits (`180072–180078`).
- `old-sram-liberty-pin-evidence.json` verifies the slow Liberty SHA against
  **old m's** manifest, not merely today's live PDK. Its exact transition
  limit is **0.5952 ns**; MEN/REN capacitances total **0.00681491 pF** before
  the four other sinks/interconnect; each DIN bit inherits **0.00358485 pF**
  from the bus. These characterize loads, **not a completed sizing/repair**.
  Small-driver/macro-load electrical repair needs fresh pre-freeze study.

Old all-scene progression remains: setup WS **−0.681231979 ns** after setup,
**−0.681231091 ns** after hold, **−0.911323487 ns** after diagnostic DPL;
setup TNS **−0.681231979 / −0.912552726 / −1.631995030 ns**. Final hold WS
**+0.101192224 ns** does not excuse the setup failure and **3 slew violations**.
No timing/power/displacement guard is relaxed and no diagnostic tool is promoted.

### Final scoped host validation

`u/validation-commands.json` records exact argv, environment, executable hashes,
UTC intervals, logs and exit codes. Host Python **3.14.10**, Ruff **0.17.5**,
mypy **2.4.0**. All seven checks exit **0**:

```sh
python3 -m py_compile test/test_physical_config.py
ruff format --check --no-cache test/test_physical_config.py
ruff check --no-cache test/test_physical_config.py
mypy --strict --cache-dir /home/neo/dev/protocol_emulator/target/physical-audit/current-host-u-20261215/work/mypy test/test_physical_config.py
python3 -B -m unittest discover -v -s test -p test_physical_config.py
python3 -B -m unittest discover -v -s scripts/librelane/staged -p '*test*.py'
git --no-pager diff --check -- tiny_tapeout/src/config.json test/test_physical_config.py scripts/librelane/staged
```

Wrapper **52 pass**, including installed-PDK consistency; staged **129 run:
116 pass / 13 optional integrations skipped**. All `STAGED_*` integration
variables are removed; caches and temporary files stay under u's `work/`.
The check driver is `u/validate-current.py`; analysis is
`u/finish-evidence.py`. These are evidence-specific scripts, not a reusable
production physical launcher. No RTL, manifest/info, shared docs/global STATUS,
staging or commit was changed by this physical work.

## Shuttle wrapper contract correction — static checks only

**Historical static-only correction, before t/u above: no physical run,
accepted stage or pre-DPL input accompanied that correction.** The canonical
`src/config.json` resolves through `src -> tiny_tapeout/src` to
`tiny_tapeout/src/config.json`. It still required four obsolete
`brick/fabric/g_bridge[*].bridge/sram/u_macro` instances although the current
source contains exactly one `brick/data_sram/u_macro`. The old **34 tests
passed** that stale contract; they did not cross-check the source hierarchy.

The wrapper now instantiates `br_brick #(.SRAM_HOST(1'b1)) brick`, and the brick
adds a serial host client to its existing single data SRAM. **This host-enabled
RTL is a new revision, not qualified by accepted m CTS or any retained helper
diagnostic.** Those results characterize their older frozen RTL only. This
correction does not elaborate, synthesize or physically qualify the new RTL.

### Corrected contract and preserved constraints

The wrapper config now matches `plan.json:physical_target` with the `brick/`
prefix. It declares one `RM_IHPSG13_1P_64x16_c2`, **64 × 16 bits (128 bytes)**,
not four SRAMs / 256 words:

| Static property | Contract |
| --- | --- |
| Fixed die | **(0, 0)–(1724.16, 710.64) µm**, absolute sizing |
| Single instance | `brick/data_sram/u_macro` |
| Fixed origin / orientation | **(60.48, 80.64) µm / N** |
| Macro outline / halo | **236.8 × 64.36 µm / 10 µm** on both axes |
| Halo-padded bbox | **(50.48, 70.64)–(307.28, 155.00) µm** |
| Static containment | Inside SRAM region **(30, 40)–(400, 340) µm** and the **24 µm** reserved perimeter |
| Supplies | Both `VDD!` and `VDDARRAY!`→VPWR; `VSS!`→VGND; exact slash/dotted single-instance hooks |
| PDN grid | Horizontal **20 µm** pitch / **10 µm** offset / **2 µm** width; vertical **50 µm** pitch / **2.1 µm** width; multilayer on and fail-on-PDN-violations enabled |
| Timing / repair | **10.4 ns** clock, **0.25 ns** uncertainty, **0.05 ns** setup, **0.1 / 0.05 ns** PL/GRT hold margins, fanout **8**, post-GRT repair enabled |
| Displacement | Explicit **500 µm x / 100 µm y** limits; no displacement baseline changed |

GDS, LEF, port-only Verilog and all three Liberty asset paths are unchanged.
The `nom_fast_1p32V_m40C` corner correctly retains the SRAM's
`fast_1p32V_m55C.lib` file; it is not silently renamed to m40C. The port contract
retains the six-bit address, 16-bit data, all eight signal ports and mandatory
`A_DLY=1`. Legacy placement density remains **85%**. No staged capacity,
ownership, timing, outline, displacement or power gate was modified.

The unchanged wrapper `pdn_regions.tcl` builds the default grid and an advisory
CPU fence selected by `^brick/cpu/`; it is **not** the staged U-flow factory or
its complete regional/capacity hooks. The new static containment tests do not
install those hooks. These settings are **not** evidence of actual macro
placement, supply connectivity, capacity, timing closure, legal harness pins,
precheck or signoff. Existing disabled legacy KLayout DRC/XOR switches were not
changed and are not signoff passes.

### Validation and exact evidence

Evidence: **`target/physical-audit/shuttle-single-macro-20261214/`**.

- `config-before.json`, `test-before.py`, `baseline-tests.log`: retained stale
  baseline and its **34 passing** tests.
- `first-tests.log`: retained initial **51-test / one-failure** attempt. Its
  mutation fixture renamed a comment rather than the `brick` instance. The
  correction strips comments before mutation; the source guard was not relaxed.
- `observed-input-manifest.json` and `observed-inputs/`: exact content copies,
  resolved alias paths and SHA-256 for **54** observed source/config/PDN/port/
  PDK-view/test/rule inputs, all reverified unchanged across validation. This is
  a static-audit snapshot, **not** a new physical input freeze.
- `validation-commands.json`: exact argv, working directory, UTC intervals,
  exit codes, cache/temp overrides and executable paths/hashes. Python
  **3.14.10**, Ruff **0.17.5**, mypy **2.4.0**.
- `compile-confirmation.log`, `format-confirmation.log`,
  `lint-confirmation.log`, `mypy-confirmation.log`: all exit **0**.
- `shuttle-tests.log`: **51 pass**, including the installed-PDK file, LEF size/
  pin and Verilog port check. Mutation regressions reject obsolete/extra/renamed
  instances, changed views/corners/supplies, geometry and timing/power guard
  changes. Hierarchy tests are static source checks, not elaboration.
- `staged-tests.log`: **129 run: 116 pass, 13 optional integrations skipped**.
  All `STAGED_*` integration environment variables were removed. Temporary
  directories and caches stay under `target/`; no Docker/Podman job launched.

Exact validation argv from repository root, with environment overrides retained
in `validation-commands.json`:

```sh
python3 -m py_compile test/test_physical_config.py
ruff format --check --no-cache test/test_physical_config.py
ruff check --no-cache test/test_physical_config.py
mypy --strict --cache-dir /home/neo/dev/protocol_emulator/target/physical-audit/shuttle-single-macro-20261214/mypy-confirmation test/test_physical_config.py
python3 -B -m unittest discover -v -s test -p test_physical_config.py
python3 -B -m unittest discover -v -s scripts/librelane/staged -p '*test*.py'
```

Observed canonical wrapper config SHA-256:
`fa1e99d86991d1afc0b34ff47092236c15da44c0fd4be9317f3f71a164a594f4`.
The manifest retains all current RTL hashes, independent of the Git HEAD in a
concurrently edited working tree. No manifest/info/shared RTL/global STATUS
was edited, and nothing was staged or committed for this correction.

**Unresolved:** qualify the host-enabled wrapper and its harness contract on
fresh, separately recorded inputs before claiming any physical result. The
older m/helper blockers below remain unresolved; the diagnostic tool is not
production OpenROAD and no rejected stage is promoted by these tests.

## Latest physical diagnostic: helper correction clears displacement, not timing

**Accepted stage remains m CTS. No repaired placement or timing closure is accepted.**
The retained r census separates two causes of the q4 displacement rejection:

- `rebuffer4469/4470` are new ordinary setup buffers whose complete functional
  sources and destinations are eTPU-local. `rebuffer4469` traverses old shared
  `fanout579/580`, but that does not make its functional endpoints shared and
  does not authorize changing those old buffers' owners or locations.
- `hold6752/6802` serve functional eTPU **inverters**, driven from SRAM-side
  response registers. Pinned `RepairHold.cc:646–651` selects the driver/load
  midpoint without consulting the receiver fence. `Resizer.cc:6002–6045`
  core-clamps creation; placement-estimated mode does not legalize the new
  origin. Assigning the downstream owner afterward cannot make that original
  midpoint reachable within the unchanged 500 µm guard.

The evidence root is **`target/physical-audit/helper-rootcause-m-s/`**. The
preceding census is retained separately at
`target/physical-audit/helper-insertion-m-r/census-summary.txt`. Its manually
named receiver-insertion candidate is **diagnostic/rejected**, not the general
correction here: it passed geometry/power but had setup WS **−0.9113234869130792
ns**, setup TNS **−1.6319950297534227 ns**, and **3 slew violations**. It must not
be promoted as an accepted repair.

### Validated conservative diagnostic correction, not production OpenROAD

[`helper_diagnostic/`](helper_diagnostic/README.md) contains an explicitly
opt-in experiment; production `physical.tcl`, tool defaults and configuration
are unchanged:

1. A new-only ordinary-buffer policy requires complete upstream/downstream
   electrical traversal and transparent A→X behavior in all three Liberty
   views. Only matching single-region non-shared source/destination proofs
   authorize local ownership. Accepted-CTS ordinary buffers and explicit
   hierarchy owners remain unchanged; ambiguous topology fails before edits.
2. The OpenROAD patch chooses a feasible **creation origin before journaled
   hold insertion**, not a post-freeze relocation. It handles direct placed
   non-buffer functional loads, including inverters, in one exclusive
   rectangular group on one single-driver signal net without BTerms. Loads
   must already fit their fence; the new master must fit the core/fence
   intersection. Unsupported topology/geometry retains the original midpoint.
   Existing timing/slew rollback, parasitic handling and resizing are intact.
3. The replay starts from accepted m CTS, keeps the original setup/hold calls,
   checks old locations, and records proofs before freezing diagnostic raw
   pre-DPL origins. The subsequent legalizer is **patched default negotiation,
   not production diamond**. Every cell is compared against that same raw ODB
   with **500 µm x / 100 µm y**, followed by placement/ownership/outline/**85%**
   capacity, fresh supply/PSM and all-scene STA/electrical gates.

The **1724.16 × 710.64 µm** die, SDC, **10.4 ns** clock, **0.25 ns** uncertainty,
**0.1 ns** hold margin, SRAM supplies and all power guards remain unchanged.
There is no manual helper insertion/relocation, displacement rebase or hidden
violation. This experiment uses the retained m RTL snapshot, not concurrent
live RTL.

### Reproduction and validation evidence

The corrected real baseline fixture uses public `repair_timing -hold` and the
pinned upstream Nangate45 `repair_hold1.def`. In
`fixture-baseline-exclusive-v2/tool.log`, q4 inserts the direct receiver helper
at **(42.4775, 42.6675) µm**, outside its exclusive rectangle
**(43.3, 40.0)–(47.0, 43.0) µm**: exit **1**, not OOM, as expected for the defect.
The earlier `fixture-baseline-exclusive/` used the wrong DEF/LEF DBU conversion
and is preserved as a **fixture setup failure**, not valid defect evidence.
All four baseline fallback cases (`absent`, `inclusive`, `multibox`, `outside`)
exit **0**, not OOM, with the same original midpoint. Synthetic Nangate tests
are not IHP physical/timing acceptance.

The patched binary passes **all five** fixture cases: the exclusive case
creates the helper at **(43.3, 41.6) µm**, with its whole bbox inside the fence;
the four unsupported cases retain **(42.4775, 42.6675) µm**. No original fixture
cell moves. `fixture-patched-*/{launch.tcl-list,final-inspect.json,tool.log}`
retain exact launches, exit **0**, not OOM, and reports.

- `build-v3/ownership-tests.log`: **58 assertions pass** through the public
  production assignment/repair APIs with fake OpenDB/Liberty boundaries.
- `staged-tests.log`: **129 tests run: 116 pass, 13 optional integrations skipped**.
- `build-v3/syntax-check.log`: all six Tcl scripts are complete;
  `build-v3/format-check.log`: changed C++/header ranges pass clang-format
  **23.1.5** with the pinned upstream style. `sh -n` passes the build recipe.
  These checks are not physical evidence.
- `snapshot-verification-before.json`: all **1,544** frozen source/PDK/input
  files reverified unchanged. `input-manifest.json` and
  `source-tool-manifest.json` retain exact input/source/config/report hashes.
- First full build: exit **1**, not OOM; six raw-enum-on-left comparisons were
  incompatible with OpenDB wrapper operators. The correction uses `getValue()`.
  `build.log` and `build-failed-inspect.json` preserve this failure. `build-v2/`
  was intentionally cancelled before compilation to fix an overlong assignment
  and preserve exact formatted source/build correspondence; it is not a pass.
- The corrected, formatted build under `build-v3/` completed **exit 0, not
  OOM**, **22:23:38.299891319–22:53:18.020759275 UTC**. Container
  `physical-openroad-hold-origin-m-s-v3`, ID
  `e6aa28933f3769e831e92075670b10f8f0dad9119227c5a92896cfc5157deda1`.
  `final-inspect.json`, `build-result.json` and `build-path-info.json` retain
  its final state, derivation, NAR hash and **2,826,239,176-byte** closure.
  Frozen build inputs are under `owned-v3/`; `owned-v4/` fixes only the launcher
  host-store mapping and README. The initial launcher preflight rejected a
  doubled `/nix` host path before starting any container. The patch, fixtures,
  policy and replay payload are byte-identical between these two snapshots.

Validation uses the pinned external OpenROAD **Clang 21.1.8 / C++20** recipe,
not the repository SystemC/C++23 build. No alternate GCC build, clang-tidy run
or complete upstream OpenROAD test suite is claimed.

All builds use the immutable local image
`sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3`.
`build-v3/launch.json` records detached **4 CPUs / 12 GiB** execution with no
container timeout. Fixtures use detached/offline **2 CPUs / 4 GiB**; the
completed physical replay uses detached/offline **4 CPUs / 8 GiB**. Container
states are polled separately. Source is OpenROAD commit
`c4d317e4fa2398b9880920a1411c20258a2175a9`, archive SHA-256
`c2d1c64398f56987967eba44e8df2a8b4bff5404f9dbf9cde878d217ee5d5b80`.
The inherited PDN and q4 negotiation patches are retained, not replaced.
`dependency-comparison.json` verifies the same source, dependencies, CMake
flags, stdenv, postPatch and inherited patch prefix as q4 for the first
recipe. `build-v3/dependency-comparison.json` additionally verifies those
same fields and inherited patch prefix against that first recipe; only the new
diagnostic patch changes. Corrected patch SHA-256:
`1d4c60ed83ab7def3f4d27808a77fa3e474965e8d9eb691acedf486b4ac49a04`;
patched `RepairHold.cc`:
`4d8b5bfdfc2a7968f9fbfdc6edf8d9dac01099c7b02f4d20ae93b24b294e04d1`;
patched header:
`e5582ea73aafe16f2fa12673ccaa683823158eeee4dd411399935cfeb7751b32`.
`build-v3/input-manifest.json` retains all **17** corrected build/owned inputs.
The actual tool is
`/nix/store/0j7l7ap7rgv89vq362kk9aqqwy26138w-openroad-hold-fence-diagnostic-26Q4`;
its wrapped ELF SHA-256 is
`0f556b910edfe1a5d5ca3057031f42150cb747ad753e1f77f3dfd7814960d866`.
Its reported upstream version `26Q4` does **not** make it production OpenROAD.
`tool-and-replay-inputs.json` hashes that ELF, wrapper/build environment and all
eight final frozen owned files.

Commands from repository root (exact container argv are retained beside logs):

```sh
tclsh scripts/librelane/staged/helper_diagnostic/check-policy.tcl \
  target/physical-audit/legalize-m-n/step24/plan.tcl
python3 -B -m unittest discover -s scripts/librelane/staged -p '*test*.py'
tclsh scripts/librelane/staged/helper_diagnostic/launch-fixture.tcl \
  /nix/store/0j7l7ap7rgv89vq362kk9aqqwy26138w-openroad-hold-fence-diagnostic-26Q4 \
  exclusive fixture-patched-exclusive
# Same fixture command was run separately for absent, inclusive, multibox, outside.
tclsh scripts/librelane/staged/helper_diagnostic/launch-replay.tcl \
  /nix/store/0j7l7ap7rgv89vq362kk9aqqwy26138w-openroad-hold-fence-diagnostic-26Q4 \
  replay-v1
```

These exact run names already exist and must not be reused. Create new result
directories for another run. `build-v3/launch.json` is the exact build command;
all physical/fixture launches retain their complete Tcl argv lists. Docker
inspection was performed separately, never with a timeout inside a container.

### Replayed diagnostic: geometry and fresh power pass; timing rejects

Only **after the root-cause census, successful build and five real fixtures**
did `replay-v1/` freeze a new diagnostic pre-DPL ODB. It starts from accepted
m CTS ODB/state SHA-256
`cb1c5ec0174a6e88d87c19dad2f3473516417ceacbaf492db629f4393a451d2c` /
`4265aa0c4feb806b8c496b8391c5c30623803d3a0c48a56fa9e2cfbcdb65b266`.
Container `physical-hold-origin-replay-v1`, ID
`63cd1cd159f1e80e6f6ab654782ed3cca3f30f88d1c991ee9ffe8984cddc843e`,
ran **22:55:24.916056701–22:57:43.083527438 UTC**, exit **1**, not OOM.
The failure is the explicit unchanged STA gate, not a placement or power pass
being promoted to a repaired LibreLane state.

| Check | Fresh diagnostic result |
| --- | --- |
| New ordinary setup-buffer proofs | **117** analyzed: **99 local / 18 shared**; sources, destinations, complete traversed nets and three-view Liberty proofs retained. `rebuffer4469/4470` prove eTPU→eTPU. |
| Pre-existing cells during hold insertion | All **19,063** cells present after setup remain present at exactly the same location at pre-DPL. No manual relocation. Old `fanout579/580` remain shared. |
| Original raw-input displacement | **21,588** instances preserved; **11,374** moved by DPL, maximum **306.021 µm x / 52.92 µm y**, **0 violations** of **500 / 100 µm**. No snapped-origin rebase. |
| Geometry | `check_placement` and all eight production ownership/outline/capacity checks pass. Die, rows, blockages, masters, nets, owners and fixed objects preserved relative to the frozen raw input. |
| Shared capacity | **145,988.438 / 212,840.006 µm²**, printed utilization **0.6859**, below unchanged **85%**. |
| Fresh candidate supplies / PSM | **43,177** supply ITerms correct; one SRAM, `VDD!` and `VDDARRAY!`→VPWR, `VSS!`→VGND. Both grids connected. Signal topology and geometry unchanged by reconnection. Separate accepted-CTS check also passes **37,905** supply pins. |
| Fresh all-scene setup | WS **−0.9113234869130792 ns**, TNS **−1.6319950297534227 ns**: **reject**. |
| Fresh all-scene hold | WS **+0.10119222413094237 ns**, TNS **0 ns**. |
| Fresh electrical | **3 slew violations**, **0 capacitance / 0 fanout violations**: **reject**. SRAM `A_MEN`, `A_REN`, `A_DIN[4]` fail slew (reported **0.82 / 0.82 / 0.68 ns** vs **0.60 ns** limits). |

Creation debug records the two eTPU midpoint proposals
**(809.540, 287.335) / (811.220, 275.995) µm** being changed to
**(1310.000, 287.335) / (1310.000, 275.995) µm** *before insertion*. This is
not moving the old frozen q4 helpers and rebasing their displacement. Fresh
hold repair still inserts **2,525** cells. The generalized patch also handles
other eligible direct loads; it has no named receiver list.

| Helper | New raw owner | New creation x (µm) | Diagnostic placed x (µm) | Absolute x move (µm) |
| --- | --- | ---: | ---: | ---: |
| `rebuffer4469` | eTPU | 1368.000 | 1368.000 | 0.000 |
| `rebuffer4470` | eTPU | 1368.000 | 1368.000 | 0.000 |
| `hold6752` | eTPU | 1310.000 | 1310.880 | 0.880 |
| `hold6802` | eTPU | 1310.000 | 1317.120 | 7.120 |

The ordinary buffers' creation locations are unchanged; only their newly
proven owners change. Old ordinary buffers may undergo normal bounded DPL
movement, but are not manually relocated or reassigned during insertion.
The raw ODB SHA-256 is
`da8291a9c8c304d5450d95fb88dc4b285f10663fb73d39cdf7b7aec26f2a770c`;
post-DPL ODB:
`5e8d93b26075e35aa84224559c647ff4ef9c1b6aa7aa2236c13e245f4ca5b87d`;
powered rejected candidate:
`b2ab68fbdb1f0e0b46248aedc8e98d5d0300c9d7e185d3ae9d1effdcc8f1cae7`.

Exact evidence under `replay-v1/` includes:

- `setup-ordinary-proofs.tcl-list`, `repaired-ordinary-proofs.tcl-list`,
  `setup-origin-state.tcl-list`, `raw-origin-state.tcl-list`, insertion debug
  in **`tool.log`**, and `diagnostic-pre-dpl.{odb,sdc}`.
- `production-dpl-invocation.tcl-list` records **diamond** with `{ 500 100 }`;
  `diagnostic-dpl-invocation.tcl-list` records the actual **default negotiation**
  call with `{500 100}`. They are deliberately not called equivalent. Production
  diamond has **not** been rerun/qualified on this new diagnostic input.
- `raw-origin-displacement.tcl-list`, `placement-passed.tcl-list`,
  `placed-candidate-power-passed.tcl-list`, `power-geometry-preserved.tcl-list`,
  `final-timing.tcl-list`, full-clock-expanded scene/path/electrical reports in
  `tool.log`, and `measurements-v2.tcl-list` from read-only `measure-replay.tcl`.
- `final-inspect.json` retains the rejection. The powered ODB is a rejected
  diagnostic artifact, **not an accepted step24 state**. Parasitics are
  placement-estimated, not routed timing.

**Remaining blockers:** production-diamond qualification, negative setup and
three SRAM slew violations; then routing, antenna, IR/EM, DRC/LVS and signoff.
The patch deliberately does not solve transparent downstream chains or general
multi-rectangle ownership. Timing/electrical failures are numerically identical
to the earlier manually named r diagnostic, but this run independently obtains
them with generalized insertion logic, preserved raw-origin guards and a fresh
power audit. Neither result is production acceptance. No timing exception,
capacity relaxation, die expansion or power waiver is justified.

## Previous diagnostic: geometric recovery is not placement acceptance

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
occupancy and blockage constraints. This comparison motivated the timing-repair insertion and
ownership investigation above **before creating a new frozen pre-DPL input**. Moving these frozen
helpers or rebasing their displacement reference would hide this failure. The q comparison alone
proved no new helper classification.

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

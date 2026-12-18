# Diagnostic staged brick RTL

These are **separate diagnostic structural copies**, not replacements for production RTL:

- `br_stage.sv` derives from `systemverilog/rtl/br_brick.sv` (`br_brick`). The actual `pe_cpu32`
  instance `cpu`, actual `pe_cache_hier` instance `cache`, their wiring, brick-link
  ports, parameters and default cache sizes are preserved.
- `br_stage_grid.sv` derives from `systemverilog/rtl/br_etpu_grid.sv` (`br_etpu_grid`). Its
  `C1_ETPU`, `C1_PORT`, `C2_ETPU`, `C2_PORT` tables, client order, shared response
  data, snoops and all present-component connections are preserved. The only
  structural additions are mask-controlled generate branches, absent tieoffs and
  explicit `_unused_inputs` reductions in absent branches.
- `tb_br_stage.sv` runs instructions on the actual CPU. No forced internal nets,
  substitute CPU, bypassed cache, fake responding memory or SRAM-size reduction.

## Host-enabled Tiny Tapeout U flow

**All `target/` evidence cited in this file was removed on 2026-12-16** (see
[RESULTS.md](RESULTS.md)). The results below are a record only; no cited ODB, report or
target-only driver can be replayed, and a new candidate must be hardened from scratch.

**Latest CQ result: all wrapper-output setup failures closed; one CPU
zero-flag setup failure remains. Not integrated signoff.** Fresh same-ODB
RCX and actual-native-netlist three-corner STA measure slow setup
**−0.326675584718 ns / one endpoint**, versus CO's −0.513560 ns / five.
Native **antenna0 / DRC0** pass. Every corner retains **slew0 / capacitance0 /
fanout0 / hold violations0**, with zero partially unannotated drivers.
Fast/typical setup pass. The exact qualified ODB is
`target/physical-audit/current-host-cn-20261216/runs/cq-dly1-v2/local.odb`,
SHA256 `52fce690efcdd2c83cb12166ca9bc8dff89c7f2c45046ea0c555ce09b0686047`.

CQ uses actual local load isolation, a retained-trunk output split and legal
incident-route resizing, not a global reroute. Production and independent
complete-history original-origin/ownership/capacity/row/placement audits and
VPWR/VGND connectivity pass. Maximum original-origin displacement is
**34.56/37.8 µm**, peak regional utilization **62.610173%**. The fixed
**1724.16 × 710.64 µm die, 10.4 ns clock, eight-nibble U, one SRAM,
500/100 µm bounds and 85% capacity guard are unchanged**.

The remaining measured path runs from nibble0 `memwb_reg[0]`, through
nibble2 operand selection/group generate and shared carry, then nibble7's
ALU result/zero and core zero-flag `_1204_/D`. `cy[7]` arrives at 8.005195 ns;
zero-flag D arrives at 11.534521 ns versus 11.207846 ns required. A later
function-equivalent pin-map trial fails bounded native pin access before DRC;
no modified ODB or timing gain is accepted. It does not establish that every
native repair is impossible. Exact receipts, rejected trials and the current
blocker are in CQ in [RESULTS.md](RESULTS.md) and
`target/physical-audit/current-host-cn-20261216/result/cq-closure.json`.
**Filled foundry DRC/LVS and fresh precheck are not established.**

**CR production mapping passes:** pinned native `Yosys.JsonHeader`,
`Yosys.Synthesis` and both synthesis checkers run on a lean frozen 17-source
closure, exactly matching the parent's new snapshot. All eight nibbles retain
two **carry-independent** zero candidates and a **single native mux2_1** late
selector. Each candidate and selected output passes all **4,096 binary cases**
using actual PDK Liberty functions; nibble7's selected truth table exactly
matches CQ's retained zero function. This is mapping evidence, **not a measured
timing gain or physical fit claim**. The old proof below does not cover the two
changed RTL hashes; the new parent's wrapper-proof release is not yet bound.

CR's Boolean-only nibble7 cut identifies **51 new cells / 515.2896 µm²**, with
17 matching old-node aliases, while retaining every old cell and the 28 shared
cone consumers. Added loads require real branch isolation; no tap is yet
physically qualified. `cq_zero_tail/A` remains the preferred retained M2 leaf,
**not yet cut/routed**. Native mapping artifacts, exact manifests and the next
physical gate are in
`target/physical-audit/current-host-cr-20261216/MAPPING_HANDOFF.md` and CR in
[RESULTS.md](RESULTS.md). CQ remains the best measured physical candidate.
No full physical flow or unlinted experimental planner is promoted.

**CO proves default-mode canonical-source equivalence** with pinned Yosys:
**8,731 points proven / zero unproven**, explicitly cutting the unchanged SRAM
at its boundary with identical unconstrained read data and proving all SRAM
input pins alongside wrapper outputs. The intentionally inverted-output
negative control fails on precisely eight bits. Exact frozen/live hashes,
scope and logs are bound by
`target/physical-audit/current-host-cn-20261216/result/co-default-equivalence-qualified.json`.
This covers the frozen default wrapper, not cascade-enabled configurations or
later source changes. The carry-isolation ECO has its own full-history audit
and fresh actual-netlist RCX/STA. The four-helper descendant also passes both
physical audits and fresh fully annotated extraction: a contained ordinary M1
segment fixes RCX connectivity at a rectangle-only helper-pin extension without
changing the physical metal union. Its earlier partial-annotation result remains
rejected; no old measurement is substituted. A target-only parallel zero-precompute
identity passes warning-clean Icarus/Verilator, all 4,096 input combinations
and native Yosys SAT, but is not a canonical RTL change or mapped timing gain.
A later fixed-RC pin-swap sweep is disqualified as evidence of gain: rejected
swaps did not restore timing until the original SPEF was reloaded. No diagnostic
slack replaces fresh routed extraction. No unlinted planner is promoted.

**CM local detour candidate5 passes full-chip antenna0, native DRC0 and
VPWR/VGND connectivity**, using append-only M1/M2/M3 connections to actual
existing diffusion on all 14 offending nets. Collision-aware native geometry,
exact foundry vias, cut reuse, wide-PG spacing and marker-driven via-landing
repair replace the illegal direct M2 spans. All 25,052 cell entries, 24,939
nonselected ordinary nets, functional pin connections, PG entries and every DEF
section outside ordinary NETS are unchanged. The accepted local ODB/DEF are
`target/physical-audit/current-host-cm-20261216/runs/detour-candidate-5/accepted-local.{odb,def}`.
A fresh independent origin/ownership/capacity/row/placement/PG audit also passes;
original-origin displacement remains 30.24/37.8 µm within unchanged 500/100 µm
bounds. The consolidated receipt is `result/detour-closure.json` under the CM
root. That CM receipt closes the native antenna/local-DRC mechanism, **not
extracted timing, filled foundry DRC/LVS, production equivalence or a new
precheck**; CN subsequently measures and repairs extraction/electrical issues
on its direct descendant, as described above. Five bounded
native checks were used, sequentially at **6 GiB / 1 CPU**, without full reroute.

The sizing branch remains separate: native buffer upsizes and SRAM-output
isolation pass their physical/PG audit, but 25 incident nets still need routing.
Neither its old timing nor the original candidate4's extracted metrics are
measurements of the accepted detour candidate. No production hook is promoted.
See CM and CL in [RESULTS.md](RESULTS.md) for exact native reports, preserved
failed trials, source manifests and remaining closure gates.

The physical runs use frozen sources and retain every original guard. Four
canonical RTL files changed after the routed snapshot; CO's explicit default
sequential-equivalence proof covers their exact new frozen hashes. It does
not replace the routed source manifest or qualify a later revision silently.
No default physical capability is promoted without a passing combined
route/signoff/precheck result.

### Historical BL–CK evidence

**Spatial ECO reservation resolves the helper/functional displacement blocker;
the routed, filled candidate now passes the real pinned Tiny Tapeout precheck
(10/10 applicable checks), including the actual CMOS5L DRC deck.** This is
**not integrated signoff**: the unchanged full native flow exits 1 with
**four Magic DRC errors** and extracted slow-corner setup **−3.3134 ns /
67 violations**. Six antenna violations and SRAM slew/capacitance failures
also remain. Native CMOS5L KLayout DRC and hierarchical/block-level LVS pass;
this does not waive Magic, timing, electrical or antenna failures. The initial actual precheck
fails 20 power-pin LEF edge checks; a target-only native terminal-export
prototype corrects which physically continuous PG stripes are external pins.
All internal PG metal, placement, signal/clock routing and connectivity are
unchanged, independently checked before regenerating GDS/LEF and rerunning the
full precheck. No LEF text or checker is patched.

The subsequent PG-aware macro-clearance candidate removes all four Magic
markers in a **filled/tapped diagnostic**; full native Magic and CMOS5L KLayout
DRC both report zero. That input has unfinished antenna repair and is not an
accepted route/signoff result, so no experimental PDN/configuration is promoted.
Fresh all-corner electrical checkers now reject measured violations instead of
silently using native empty corner selectors. Repeated native legalization
exposes a pinned algorithm-state bug: after the first diamond finishing pass,
a later explicit false diamond argument still selects diamond search. The
incremental-only policy fails to solve that state issue. A target-only
fresh-process-per-antenna-batch prototype preserves the complete original
history across process boundaries. Both full attempts finish all six internal
routes and all five diode batches without the legalizer failure, but exhaust
the unchanged repair budget with **5 and 7 antenna violations**. Neither has an
accepted outer route or new submission precheck. A separate supported native
global-guide attempt inserts **six real jumpers**, reaches global antenna0,
then ends actual detailed routing at **DRC0 / five Metal3 antenna violations**.
The detailed reports show diode diffusion protection only becomes available
at Metal4 on those gates; merely adding more diodes does not ensure earlier
Metal3 protection. Native Metal3 jumpers require Metal5, above the unchanged
Metal4 signal ceiling. This motivates actual lower-metal diffusion connectivity
or reduced exposed Metal3 area, not wider rules/layers or reset origins.

These attempts start from separately audited extracted-RC native ECO
candidates. Diagnostic fresh route0 extraction improves slow setup from
−3.3134 ns to −1.5271 ns; a second, stricter internal optimization target reaches
−0.7557 ns / 10 violations, but still has three SRAM slew and two
output-capacitance failures. Fresh extraction of the final jumper view measures
**−0.696809 ns / four setup violations**, one SRAM slew (`A_DIN[7]`
0.599175 ns > 0.595200 ns), zero capacitance violations in all corners and no
negative hold slack; clock leaf37 still exceeds fanout8. Its independent
full-history/row/ownership/capacity/native/PG audit passes, not its antenna or
timing gate. The four setup failures include three harness I/O paths as well
as the carry/zero path. Neither provisional optimizer slack nor diagnostic
extracted timing/DRC0 is integrated signoff. No new process-lifetime, ECO,
jumper or PDN capability is promoted. BL's passing precheck artifacts remain
intact; fresh fill/signoff/precheck for these newer candidates is blocked by
the real detailed-antenna gate.

CK's explicit `lower_metal.tcl` prototype now proves actual **Metal3 diffusion
protection on all five original offenders**, with unchanged cells, origins and
non-selected global guides. Full fresh DRT is **DRC0 / six different antenna
violations**, including one on Metal2; there is still no accepted outer route.
Its independent history/ownership/capacity/row/PG audit passes. Actual fresh
three-corner extraction gives slow setup **−0.801379 ns / five violations**,
SRAM DIN7 slew **0.598861 > 0.595200 ns**, SRAM DOUT11 capacitance
**0.068925 > 0.064000 pF**, and unchanged clock-leaf fanout9 > 8. These are
unfilled diagnostic results, not integrated closure or a new precheck pass.
A separate native sizing probe performs six upsizes/nine pin swaps, upsizes the
SRAM driver and splits the clock leaf to eight/two actual loads without deleting
its diode. Independent history/ownership/placement/PG checks pass; it remains
unrouted and requires new extracted timing/hold validation. No default sizing
policy is changed. All CK native containers have exited.
See the lower-metal API section below and CK in [RESULTS.md](RESULTS.md).

The retained opt-in reservation capability passes native lifecycle and strict
production-factory CTS/post-CTS replay. The 2,751 hold buffers consume
whitespace established before CTS, not extra displacement allowance. The worst
sampled shared raw-demand window falls to 67.9605%; both native post-CTS passes
keep the same first origins and 500/100 µm guards. Four full detailed routes
finish at zero native DRC; independent routed and filled-view audits pass on
24,722 routed cells plus 59,911 actual filler/decap cells. Native routing DRC0
does not waive the seven unsupported `DRT-0349` enclosure warnings.

The 60 µm westward rebudget, lower-metal PDN and continuous-terminal export
remain target-only; the default plan/grid is unchanged. Earlier unreserved
continuations still fail functional post-CTS displacement. The historical
unfilled/unrouted 1,550-`NW.b` report is not substituted for fresh final DRC.
See [RESULTS.md](RESULTS.md) for exact commands, accepted boundaries, failed
attempts, final native signoff status, fingerprints and remaining blockers.

`physical_config.py standalone --tt-config <json>` integrates the current
`tt_um_protocol_emulator` with the same U geometry and physical factory used
below. The JSON must be the output of the pinned tt-support-tools
`librelane_user_config` for `ihp-sg13cmos5l`, `8x4`, the current manifest's
17 sources, and its unmodified `tt_block_8x4_pgvdd.def`. The generator verifies
the exact top, die and complete canonical source sequence and fingerprints the
harness template. The generated configuration retains `RT_MAX_LAYER=Metal4`,
the 10.4 ns clock, both synthesis checkers, fixed SRAM/views/supplies, all
placement/timing/power limits and signoff checks. It does not inherit the
standalone characterization `AREA 0` strategy: the current wrapper keeps the
production `DELAY 4` default. Explicit canonical wrapper strategy overrides are
preserved.

The generator only supports the single-SRAM soft-fence floorplan. Since
`tiny_tapeout/src/config.json` places the nibbles, instruction memory, eFPGA
and eTPU as hardened blocks, `--tt-config` now stops with an error that names
them. The production floorplan is built by the Tiny Tapeout flow from
`config.json` directly.

Fresh generated configs explicitly select every corner for native
`MAX_SLEW_VIOLATION_CORNERS` and `MAX_CAP_VIOLATION_CORNERS`, after merging
external harness settings. The pinned checkers otherwise default to empty
selectors even with all-corner timing enabled. This makes measured electrical
failures fatal; it is not electrical repair. Historical configs remain
immutable and need a separate explicit all-corner check, not an inferred pass
from their native default checker returns.

```sh
python3 -B -m scripts.librelane.staged.physical_config standalone \
  --pdk-root target/pdk --output-root target/tt-physical-new \
  --tt-config target/tt-user-config.json
```

Generate the harness JSON through the pinned support-tools helper, not by
inventing pin locations. Materialize source aliases and the DEF in a new
read-only snapshot for actual runs; preserve old outputs. The fresh preparation
and detached launch commands, exact helper/tool/PDK pins and measured stage
boundaries are in [RESULTS.md](RESULTS.md). Use `physical_flow_class()`, not plain
Classic, to run the generated config. The root `scripts/tt_precheck.sh` remains
the compatibility entry point for the separate Rust-owned TT workflow; invoking
its legacy build does not automatically install these staged hooks.

The physical inventory strips only the literal `brick/` hierarchy boundary.
Paired nibble, shared fetch, eFPGA, SRAM and eTPU ownership remains unchanged.
Mapped wrapper glue (`_N_`) consumes shared capacity; mapped brick glue and the
required live `brick/g_sram_host/host_memory` consume SRAM-region capacity.
Unknown child hierarchies, excess hardware, wrong/missing macros and missing
host logic still fail closed. The Tiny Tapeout wrapper's PDN-time eFPGA and
eTPU fences are not combined with the staged fences. The generated default still
uses the inherited PDK grid. The target-only lower-metal PDN experiment is not a
production default.

Every legalization snapshots all actual cell origins immediately before stock
detailed placement and independently checks the resulting displacement against
the unchanged 500/100 µm limits. CTS uses native diamond. Ordinary diamond and
negotiation can move existing cells beyond the configured native search window,
so native success never replaces the independent raw-origin audit. Nested TT
detailed-route diode repair uses incremental negotiation first: repacking an
already legal design stranded an existing diode despite available regional
capacity. Other TT boundaries retain stock full negotiation. An incremental
diamond finishing pass remains at post-GPL, post-CTS, post-GRT and antenna
repair for cut-row/blocked-pin recovery. Both passes are
audited against the **same first raw origins**; the finishing pass never gets
a new displacement reference. Bare-brick targets retain diamond. Neither algorithm nor regrouping can rebase that snapshot
or waive a displacement failure. Append-only `legalization-inputs.tcl-list`
records retain original coordinates, assignments and electrical owner proofs.
Unexpected instance inventory changes also fail. This is separate from placement
legality, outlines, 85% regional row capacity and actual zero PDN counters.
Successful legalization boundaries also run fresh `check_power_grid` on VPWR and VGND before accepting
views; inherited PDN-generation counters cannot qualify new cell placement.
An unlegalized global placement is not a physical-power result. A completed
physical stage is not timing closure, routing/signoff or Tiny Tapeout precheck
acceptance.

For the TT wrapper, hierarchy-unowned data and clock buffers are not forced
into shared fetch or a remote sink fence. Every loaded Liberty view must prove
a non-inverting, non-tristate A→X buffer. Checked, single-driver connectivity determines real
source and sink regions. Local buffers are restricted to that endpoint region;
cross-region link buffers may also use shared infrastructure. The nearest
eligible fence must contain an actual complete row and aligned site reachable
within the existing x/y displacement budgets; a continuous rectangle alone is
not sufficient near a fence edge. No eligible owner is a hard failure, not
permission to borrow an unrelated region. Selection changes group membership
only. Explicit RTL hierarchy remains authoritative, and all helpers consume
regional capacity and pass the same
placement, supply/grid and timing checks as other cells. Clock and data proofs
are recorded separately. TT clock-only output-disconnected dummy loads now
use their driving subnet's real source/sink candidates and the same reachable
row/site selection, with separate `load_proofs`. Their buffer or inverter
function and non-tristate ports must match in every loaded Liberty corner;
the output must be disconnected and the input must be a clock. A mixed eTPU/
tiny2 subnet does not make its passive load shared-fetch logic. Assignment
never moves a load or rewrites its insertion origin. Hold delays retain their
checked downstream-region policy. Neither kind is exempt from displacement,
capacity, placement or power checks.

Native antenna repair is also an insertion boundary. The local flow subclass
wraps the pinned `RepairAntennas` composite's actual `DiodeInsertion` child and
intercepts native `repair_antennas` calls inside `DetailedRouting`. Only native
`ANTENNA_<number>` instances of `sg13cmos5l_antennanp`, with one connected input,
no logic output and checked passive Liberty views, can be added. Their real
source/sink connectivity determines eligible owners just like link buffers;
passive diodes are never treated as functional endpoints. They consume capacity.
Existing cells keep their **pre-native-insertion** displacement references;
new diodes use their first observed native output coordinates. Repeated detailed
routing repair extends that same reference with new diodes only, never resetting
old entries. `insertion-inputs.tcl-list`, `antenna-insertions.tcl-list` and
`route-inputs.tcl-list` retain the relevant native and accepted references, while
`observed_locations` distinguishes current proof coordinates from the acceptance
budget. Nonzero post-DRT insertion explicitly rips up old ordinary signal/clock
wires before re-legalizing: moving cells invalidates their existing routing,
not just the diode net. A zero-insertion native return must preserve the exact
instance census and coordinates; existing detailed wires are retained because
native DRT may skip rerouting that case. Power/ground routing is never removed. Checked regrouping and
legalization are followed by fresh global routing, the pinned native
`set_power_nets.tcl` initializer and normal supply reconnection, then
placement/outlines/VPWR/VGND checks. Derived `VDD_NET`/`GND_NET` aliases must not
be assumed to survive between tool processes or replaced with hardcoded nets.
Moving a diode can change antenna results;
the real downstream antenna check and all final signoff checks remain enabled.

### Explicit lower-metal guide prototype

`lower_metal.tcl` provides
`physical_lower::prepare <exact-net-list> <output> [detailed|global]`
for a **fresh native process** with the existing staged physical API. The default
`detailed` mode requires routed selected nets. Explicit `global` mode supports a
newly resized or split netlist: existing native global guides are required, and
**any retained ordinary wire anywhere in the database is rejected** before
mutation. Neither mode changes cell coordinates. This is an experimental API, not a default
flow option or a signoff bypass. It uses native selected-net global routing on
M2–M3 while retaining the final M4 ceiling, cells and power wiring. During this
selected-SIGNAL-only calculation both native layer ranges are capped at M3:
GRT otherwise uses the combined clock/data maximum for layer assignment.
Unselected clock guides must remain unchanged, and the M4 runtime configuration
is restored afterward. Existing
native diodes are checked, but a net is not assumed to contain a diode: driver
diffusion may be its only protection.

The helper prevalidates the entire exact signal-net selection, translates
OpenDB's escaped array brackets into STA lookup names and verifies that they
resolve back to exactly the requested objects. It refuses existing output
evidence and writes `.before` and `.raw` guide evidence. Nets requiring M4 pin
access (such as harness or SRAM pins) cannot satisfy its M3-only contract; do not
select them or bypass the layer audit. Lowering the
native GRT ceiling changes its GCell pitch in this PDK. The final guide therefore
uses the **original database's actual GCell grid**, subdividing M1 pin-access
hints into individual original GCells. M2 vertical and M3 horizontal guides are
split into single-GCell-width strips so rounding cannot place their native
centerlines between the pin-access cells. When remapping splits a native
corridor across multiple columns or rows, orthogonal M3/M2 guide connections
keep those strips connected. These are routing hints, not fabricated wires. Both raw and final guide audits require
an unchanged net census and unchanged non-selected guides; selected guides may
use only M1 pin access and M2/M3 routing. Router commands and the M4 runtime
ceiling are restored even when guide generation fails.

Reload the same frozen input in a separate process before consuming these
guides. The pinned detailed router refuses a partially routed database, so a
fresh full ordinary-wire route is still required; PG remains untouched. A
lower-metal guide is a hint, **not proof of lower-metal connectivity**. Actual
native antenna0, routing DRC0, original-origin/ownership/capacity/native legality,
fresh VPWR/VGND, and subsequent filled extracted signoff and submission precheck
remain mandatory. Never promote the guide-generation state or reuse inherited
parasitics after routing or resizing. See [RESULTS.md](RESULTS.md) for native
attempts and their exact acceptance boundaries.

### Opt-in pre-CTS/ECO row-site reservation

`eco_reservation.tcl` is a retained physical capability, not a grid waiver.
A new snapshot may explicitly set integer `physical_target.eco_row_reservation`
to `1`; omission or `0` leaves the default flow unreserved. It is qualified only
for the current TT wrapper, not bare-brick variants. The executed candidate uses
the target-only BB geometry rebudget; the unrebudgeted default plus reservation
has not been physically qualified.

The policy withholds every fourth complete actual row, phase 1, in shared and
eFPGA before real global placement. It cuts actual row sites for fenced DPL and
adds matching hard shadows for GPL density modeling. Blockages alone were
ignored by fenced DPL; cuts alone did not change GPL's raw placement. The tested
combined representation reserves 61 segments, 63,273.5712/21,065.184 µm² in
shared/eFPGA. Remaining real-site capacity must still meet the 85% guard. SRAM
pin-access halo sites, existing obstacles, PG wiring and all cell coordinates
are unchanged.

Reservations persist in the ODB. Immediately before native CTS insertion, the
hook proves all withheld sites empty, restores the exact original rows and
removes only its own tagged shadows. It proves no cell moved. Missing or corrupt
persistence, changed original rows/obstacles, occupied vacancies, implicit
adoption and recreation after release fail closed. No functional/helper cell is
fixed, repositioned or given a new origin by this capability. Normal CTS/hold
insertion and both native legalization passes retain the existing raw-origin,
ownership, outline, placement and fresh VPWR/VGND checks.

`physical_config.py` copies and fingerprints the module in each new immutable
configuration. Regenerate into a fresh `target/` output after this interface
change: older generated configurations do not contain this hook and must not be
mixed with the newer factory. `test_eco_reservation.py` covers configuration and
lifecycle failures; `tb_eco_reservation.tcl` exercises real OpenDB site creation,
persistence, negative release and exact restoration/placement/PG integration.
Executed native argv and receipts are linked from [RESULTS.md](RESULTS.md).

## Current single-brick U flow

**Revision boundary:** accepted m CTS below is for its frozen older bare-brick
RTL, not current host-enabled `tt_um_protocol_emulator`. y/z are earlier
synthesis/linked-only audits of the host-enabled revision. The new wrapper
integration above and fresh executions in [RESULTS.md](RESULTS.md) supersede
only the explicitly measured stages, not any remaining timing, routing, signoff
or precheck gate. The Tiny Tapeout wrapper's edge fences are not a staged-U
result.

The production `br_brick` target is separate from the historical diagnostic
copies below. `physical_config.py` uses one SRAM, four paired-nibble U fences,
shared CPU control, one four-LUT eFPGA, one eTPU and a reserved perimeter corridor.
The 20 µm horizontal PDN pitch lands on the SRAM's short upper `VDDARRAY!` pins;
50 µm missed them at the fixed origin. Both SRAM supplies remain connected to VPWR.

The current geometry expands shared to **`(410,30)–(740,680)` µm** and narrows
T0/T3 to **`(780,390)–(960,670)` / `(780,40)–(960,320)` µm**. T1/T2 and the
independent SRAM/eFPGA/eTPU footprints are unchanged. The U routing channels
remain **40/70/40 µm** wide; the fixed **1724.16 × 710.64 µm** die, **24 µm**
perimeter, **10 µm** west gap and SRAM origin/halo are preserved. See
[AREA.md](AREA.md#current-one-sram-rebalance--2026-12-14) for all rectangles and
actual whole-row budgets. This rebalance uses measured west tiny-pair slack,
not a higher capacity limit or lower timing margin.

Ownership follows checked connectivity for hierarchy-unowned clock branches,
clock-only dummy loads and the three supported hold-delay masters. A helper
moves only when every real downstream sink belongs to one region; cross-region
branches stay shared. For these bare-brick targets, ordinary data buffers are
traversed, never reassigned; the TT-specific data-link policy is described above.
Explicit RTL hierarchy remains authoritative. Multiple drivers, cycles, missing
real endpoints and malformed pins fail before group changes. All cells count.
The **85%** regional guard, **10.4 ns** clock, **0.25 ns** hold uncertainty,
**0.1 ns** hold-repair margin, SDC, RTL and power rules are unchanged.

Historical h and connectivity-aware l reached legal CTS in the old geometry.
l/l3 post-CTS repair still overflowed shared: **146,677.9104 µm²**, **94.7404%**.
The completed raw l3 census proves that most shared hold area serves genuine
instruction-memory self-feedback, not an omitted external minimum-delay budget.
No false path or instruction-memory exception is justified or added. The new
row-only check fits those retained cells at **68.9146%**, but is not placement
or timing proof.

Fresh run **m** then passed regenerated PDN, legal placement and CTS. All eight
post-repair capacity checks pass; shared is **146,774.074 µm² / 68.96%**, below
85%. Stock detailed placement instead fails `DPL-0017` on
`cpu.u_core.g_nib[4].u_nib._776_` in unchanged T2. There is **no accepted repaired
state or ODB**. The completed read-only **m2** audit verifies accepted-CTS
placement, all supply hookups and connected VPWR/VGND grids. Fresh
placement-estimated STA still has hold violations at all three corners and
**−4.77992 ns slow-corner setup WS** (**−2.70928 ns register-to-register**).
Neither capacity success nor legal CTS is timing closure. The retained raw
capture and q4 diagnostic legalizer comparison subsequently isolated four
helper displacement failures. The subsequent
[helper-origin/ownership diagnostic](helper_diagnostic/README.md) validates a
conservative creation-origin correction and new-only connectivity ownership
**before** freezing a new input. Diagnostic negotiation then passes geometry,
**306.021 / 52.92 µm** original-input displacement, **68.59%** shared occupancy
and fresh supply/PSM checks, but is **rejected** at **−0.911323487 ns setup WS**
and **3 SRAM slew violations**. Accepted CTS and production defaults remain
unchanged. Default negotiation is not production diamond; this new diagnostic
input has not qualified production diamond, routing or signoff.
[RESULTS.md](RESULTS.md#geometry-rebalance-m--fixed-die-and-unchanged-guards)
records the exact frozen inputs, final job states and accepted/rejected stages.

Generate only, from the repository root:

```sh
python3 -B -m scripts.librelane.staged.physical_config all --pdk-root target/pdk \
  --output-root target/physical-brick-rebalance-20261214
# After further input changes, preserve this output and select a NEW target directory.
```

The four variants are `standalone`, `low-end`, `high-end`, and `middle`. Configs,
Tcl wrappers, copied hooks and manifests are immutable: different existing output
is rejected, never overwritten. `--output-root` must stay below repository `target/`.
The default remains `target/physical-brick`. Neither generation nor tests launch P&R.

Use the custom factory inside the LibreLane runtime, **not plain Classic**:

```python
from scripts.librelane.staged import physical_config

flow = physical_config.physical_flow_class()(
    "target/physical-brick-rebalance-20261214/middle/config.json",
    pdk_root="/home/neo/dev/protocol_emulator/target/pdk",
)
flow.start(tag="new-unique-tag", to="OpenROAD.CTS")
```

Launch that process with detached `docker run -d`/Podman, persistent log redirection,
explicit installed tool paths, bounded CPU/memory and no container timeout. The
exact immutable-image command, frozen source receipt and persistent log for m
are `target/physical-audit/rebalance-m/{launch.json,preflight.json,run-m.log}`.
The source snapshot is read-only; separate run/evidence mounts are writable.
This experiment reuses h's frozen synthesized netlist from **pre-floorplan
step12**, then reruns floorplan and PDN rather than inheriting power metrics.
It characterizes that RTL snapshot, not concurrent or future RTL changes.

Preserve existing run tags and outputs. Historical manifests are stale against
new geometry/hooks; regenerate into a new output directory instead of launching
old configs against live source. A failed tag lookup is not proof that an
immutable image is unavailable: inspect `docker image ls --digests --no-trunc`.
The factory checks input hashes, gates fresh aggregate/VPWR/VGND counters immediately
after PDN, and preserves pre/post-placement and CTS ownership/outline/legalization
gates. No metrics are invented for runs stopped before PDN. This is characterization
of logical top ports, **not a legal Tiny Tapeout pin map or signoff**.

Historical [ownership and replay evidence](RESULTS.md#connectivity-aware-helper-ownership)
remains under `target/physical-audit/helper-ownership/`; the completed raw census
and timing reports are under `target/physical-audit/helper-raw-l3/`. The latter
ODB is pre-legalization and pre-supply-reconnection, not an accepted physical
result. m uses those retained measurements to select geometry; it does not
reuse that raw placement or treat l's inherited PDN counters as fresh evidence.

```sh
python3 -B -m unittest scripts.librelane.staged.test_physical_config
```

Rebalance checks pass: **53 targeted tests**, **158 static Tcl checks per cascade
variant**, and direct **158 × four** `tclsh` checks. Static fixtures exercise the
real inventory/capacity entry points with fake OpenDB objects; they are not
placement or power evidence. Compilation, Ruff format/check and strict mypy
pass for the two physical Python modules. Logs are
`target/physical-audit/rebalance-m/{validation-confirmation,tcl,staged-all-tests}.log`.
Tests retain exact-85%-accept/86%-reject, local/mixed helpers, dummy loads,
ambiguity/cycles/unconnected topology, full accounting and every safety gate.
No routed fit or signoff is claimed.

## Legacy Tiny Tapeout wrapper contract

`src/config.json` resolves to `tiny_tapeout/src/config.json`. Its former four
fabric SRAM placements were stale: production `br_brick` has one
`data_sram/u_macro`. The current wrapper uses supported **`deferred_flatten`**:
source hierarchy is **`brick/data_sram/u_macro`**, while the exact flattened
physical instance is **`brick.data_sram.u_macro`**. Both Yosys checker guards
remain explicitly enabled; the retained-`$paramod` rejection of historical u
is resolved without changing the metric, checker or production runtime.

The fixed origin **(60.48, 80.64) µm / N**, **10 µm** halo, fixed die,
three Liberty views and port-only blackbox match the staged single-macro
target. Both SRAM supply hooks use the exact literal anchored pattern
**`^brick[.]data_sram[.]u_macro$`**: VDD! and VDDARRAY! to VPWR, VSS! to VGND.
Timing, **500/100 µm original-input displacement**, capacity and power guards
are unchanged; legacy density remains **85%**, clock **10.4 ns**.

`pdn_regions.tcl` sources public `pdn_region_helpers.tcl` and validates the
exact single hard macro and the literal wrapper prefixes
**`^brick[.](fabric|efpga_memory)[.]`** and **`^brick[.]accelerator[.]`**. It
then sources `pdn_sram.tcl`, which builds the template's single-layer grid
(Metal4 straps, Metal1 rails, `PDN_MULTILAYER` false) and ties the SRAM's 56
Metal4 supply fingers to the nearest same-net rails with pdngen's own via
stack. Last, it fences the eFPGA to the plan's west rectangle and the eTPU to
its east rectangle, site-snapped. The CPU is not fenced: CTS and resizer helpers
lose group membership and cannot enter a fence. The fences steer global
placement only: a Classic `OpenROAD.PadRing` step inserted after
`OpenROAD.GlobalPlacement` runs `PAD_CFG` = `pe_drop_regions.tcl`, which
destroys both regions before detailed placement. Kept through legalization,
the eTPU fence pushed about 300 hold buffers outside its west edge and global
routing overflowed Metal3 there. The wrapper has no pads, so the step does
nothing else. Missing/extra/wrong-path/
wrong-master/soft macros, missing members, absent placement rows, a region
outside the core or above **85%** full, a multilayer configuration and a moved
SRAM fail closed. This is **not** full staged-U region/helper/capacity
integration.

The current wrapper enables `.SRAM_HOST(1'b1)`, adding a client, not a macro.
**This host-enabled RTL is a new revision not qualified by accepted m CTS or
its diagnostics.** Late final review additionally changed `br_brick` to a
generate-time host mux with parameter fatal guards and gated TT `imem_we` with
global `rst_n`. **Earlier v/x synthesis/linked acceptance does not qualify
these source changes.** Fresh y materializes the manifest's **17 RTL sources**
and all PDK/config inputs, not an old netlist/state, and runs production
Classic only through **`Checker.YosysSynthChecks`**.

Final-review canonical RTL identities (the manifest aliases resolve here):

| Source | SHA-256 |
| --- | --- |
| `systemverilog/rtl/br_brick.sv` | `1b81c89fe875a73c1c4cd6635b3d075bf2be14a6df57ee0e00289f7014edf088` |
| `systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv` | `c2e0432413a035a71711ba25d3b1890cd65a00f2d2c2df2ae1dca1f54789d881` |

Synthesis y is accepted for those fingerprints: **20,410 instances,
316,647.9918 µm² reported cell area, 0 unmapped cells, 0 synthesis-check errors**.
The SRAM area is unknown in that statistic; it is not macro-inclusive physical
occupancy. Both production checkers stay enabled; **98** retained runtime
Python files and actual tool fingerprints match v without patches. Canonical,
derived and resolved configs remain unchanged, including all guards/die/clock.
The later skipped-flow “80/80” display is not physical completion.

z links y's new accepted netlist with all three configured Liberty corners,
checking the exact single SRAM, **43 signal-bit pins + 3 exact bus headers**,
**49 used Liberty master definitions**, **11,239 CPU cells**, and **40,821 PG
terminals / 0 bad**, with **0 warnings** in each corner. These are logical
library/port/global-power audits, **not STA, physical PDN/PSM or placement**.
Both jobs run detached/offline, resource-limited and without a job timeout,
with separately polled final exit **0 / not OOM**. Exact inputs and reports are
under `target/physical-audit/current-host-{y,z}-20261215/`.

Earlier v's no-Liberty warnings and w's bus-header assertion failure remain
retained historical nonpasses; y/z do not reuse their netlists or flow states.
No floorplan, rows, macro placement, PDN grid, STA, CTS, routing or signoff was
run; no new pre-DPL input was frozen. Do not substitute bare-brick U hooks for
this wrapper or promote the old diagnostic tool to production.

```sh
python3 -B -m unittest discover -s test -p test_physical_config.py
```

All **62** wrapper contract tests pass, including source hierarchy,
immutable single-macro views/supplies/fixed geometry, supported hierarchy mode,
strict enabled checker flags, literal selectors and public fail-closed Tcl
region entrypoints. The fixture is
`tb_tt_wrapper_regions.tcl`; it fakes OpenDB beneath production procedures,
not a test-only production switch. Compilation, Ruff format/lint and strict
mypy pass. The staged suite remains **116 pass / 13 optional integrations
skipped**, rerun for the final tree under y. See
[the final-review production evidence](RESULTS.md#final-review-host-enabled-wrapper--accepted-production-synthesis-y-and-linked-views-z)
for exact launches, source/tool/config/report hashes and remaining staged-U
integration blocker. Earlier [v/x evidence](RESULTS.md#current-host-enabled-wrapper--accepted-production-synthesis-v-and-linked-views-x), the historical
[t/u preflight and old setup/slew investigation](RESULTS.md#current-host-enabled-wrapper--fresh-production-preflight-tu)
and [static correction evidence](RESULTS.md#shuttle-wrapper-contract-correction--static-checks-only)
remain separate; none establishes current physical acceptance.

## Legacy diagnostic physical workflow

The diagnostic build order is `cpu` → `bridge` → `etpu` → `full`. Generate configs, then
run each stage separately and inspect its receipt before advancing:

```sh
python3 -B scripts/librelane/staged/configure.py all
python3 -B scripts/librelane/staged/run.py --stage cpu --dry-run
python3 -B scripts/librelane/staged/run.py --stage cpu --confirm-ready
# After success, repeat with --stage bridge, then etpu, then full.
python3 -B scripts/librelane/staged/run.py --stage cpu --status
```

The runner stops at detailed placement, not routing or signoff. It enforces stage order,
resource limits, input hashes and explicit zero legalization/power-grid violation counts.
Config generation refuses differing outputs: archive old `target/brick-stages/` first when
inputs change. Prior-stage receipts must match the new inputs; never edit receipts to bypass this.
The current full plan is a non-compass capacity experiment, **not** the final rotated-macro layout.
See [measured results](RESULTS.md) and [area/SRAM findings](AREA.md).

Run the stdlib tests with `python3 -B -m unittest discover -s scripts/librelane/staged -p '*test*.py'`.
Set `STAGED_OPENROAD_IMAGE=ghcr.io/librelane/librelane:3.1.0.dev8` to also exercise real
OpenROAD and LibreLane fixtures; optional saved-state replays need their documented environment paths.

## Config integration contract

Top module: **`br_stage`**. Source its two diagnostic RTL files, not the testbench,
plus the same CPU/cache/eTPU/bridge dependencies used by the production brick.
Do not replace production source files or change existing physical configs.

The top has **all production `br_brick` ports with the same names, directions and
widths**, plus:

```systemverilog
input logic [3:0] etpu_start;
input logic [3:0] etpu_sel;
```

Two additional parameters are `logic [3:0] BRIDGE_MASK = 4'h0` and
`logic [3:0] ETPU_MASK = 4'h0`. Override both explicitly in stage configs:

| Stage | `BRIDGE_MASK` | `ETPU_MASK` | Present fabric |
| --- | --- | --- | --- |
| 0 | `4'h0` | `4'h0` | CPU + real cache hierarchy only |
| 1 | `4'h4` | `4'h0` | + West bridge 2 |
| 2 | `4'h4` | `4'h2` | + NW `etpu_dual` 1 (West on port **b**) |
| 3 | `4'hf` | `4'hf` | All four bridges and four dual-port eTPUs |

Bridge bits: N=0, E=1, W=2, S=3. eTPU bits: NE=0, NW=1, SE=2, SW=3.

Hierarchy paths, relative to the top (the conditional adds **`g_present`**):

```text
cpu                                      pe_cpu32
cpu.u_core                               protocol_emulator, SLICES=8
cache                                    pe_cache_hier
cache.g_l1[s].u_l1                        s=0..7, L1_LINES=1
cache.g_l2[k].u_l2                        k=0..3, L2_LINES=2
cache.u_l3                               L3_LINES=4
fabric.g_bridge[b].g_present.bridge       br_bridge, CPU_CACHE_LINES=2
fabric.g_bridge[b].g_present.bridge.sram  br_sram_macro, unchanged 64x16
fabric.g_etpu[k].g_present.tpu            etpu_dual, ACC_W=32
```

Only enabled bridge/eTPU leaf instances exist. Update macro placement/PDN matchers
in **new** configs to include `.g_present.`; production instance paths are not
interchangeable. RTL does not enforce coordinates. Intended P&R sequence is the
centered CPU/cache, then adjacent W, then NW, then the other three bridges/eTPUs.
Try placement/timing/congestion optimization if the full stage does not fit;
SRAM reduction is a last resort, not performed by these files.

### Job-control difference from production

Production `br_brick` derives controls from North/South eFPGA outputs:

```systemverilog
etpu_start = {ext_out[3][2], ext_out[3][0], ext_out[0][2], ext_out[0][0]};
etpu_sel   = {ext_out[3][3], ext_out[3][1], ext_out[0][3], ext_out[0][1]};
```

The diagnostic top deliberately removes those assignments and exposes controls
as inputs. Otherwise absent North would hold NW start low and allow synthesis
to erase the stage-2 eTPU. Pulse `etpu_start[1]` with `etpu_sel[1]=1` to run NW
from West. Start is rising-edge-triggered; a held start must not retrigger. A job
on an absent port blocks until reset; it cannot silently migrate to the other
bridge. Base/stream/count/result parameters retain the production defaults
`0/2/2/4`, shared by all eTPUs.

For full-stage equivalence, supply external controls equal to the production
expressions above. The external-control top is not unconditionally equivalent
to production under arbitrary, independently driven job inputs.

Keep CPU instruction writes, pins, active bridge `ext_in`/`cfg_*`, and active eTPU
control inputs live in physical integration; expose their functional outputs
rather than tying off or discarding them. CPU and 1/2/4 caches are instantiated
in every stage. This is **not** a promise of identical post-synthesis cache area:
normal constant propagation can prune unreachable fill/response logic when all
memory is absent. No `dont_touch` constraints or artificial memory responses are
introduced to inflate that baseline. Check the synthesized netlist before using
stage area differences as component-area measurements.

### Absent components

- Absent bridge: all three request-ready bits, all four response-valid bits,
  response data, `ext_out`, snoop valid/address/client are zero. This also drives
  the mapped eTPU ready/response/data to zero. A missing-memory transaction is
  **never accepted or completed**.
- Absent eTPU: both ports' request valid/write/address/data and busy/done are zero,
  even with its external start asserted. Bridge-to-port inputs still follow the
  original mapping; each has exactly one driver.

Absent branches explicitly reduce their unused inputs into constant-zero
`_unused_inputs` wires: bridge pins and all three request clients for an absent
bridge, and job controls plus both ports' ready/response nets for an absent eTPU.
Clock/reset are included for the empty grid. These document intentional non-use
without changing functional outputs or suppressing any lint warning category.

## Reproduce simulation and lint

Run the following from the repository root. Requires `python3`, `iverilog`,
`vvp`, and `verilator`. It writes only ignored build artifacts under
`target/br_stage`, not configs or production RTL.

The source list selects **`fpga/br_sram_macro.sv` instead of
`systemverilog/rtl/br_sram_macro.sv`** as the documented behavioural SRAM implementation.
It implements real synchronous storage; it is not a blackbox. No PDK install
is required for these checks. ASIC integration must use the production SRAM
wrapper and real macro timing/physical views, not the FPGA model.

```sh
python3 - <<'PY'
from pathlib import Path
import subprocess

out = Path('target/br_stage')
out.mkdir(parents=True, exist_ok=True)
rtl = ['systemverilog/rtl/pe_pkg.sv'] + [
    str(p) for p in sorted(Path('rtl').glob('*.sv'))
    if p.name not in ('pe_pkg.sv', 'br_sram_macro.sv')
] + ['fpga/br_sram_macro.sv']
diag = ['scripts/librelane/staged/br_stage_grid.sv',
        'scripts/librelane/staged/br_stage.sv']
bench = 'scripts/librelane/staged/tb_br_stage.sv'
for b, e in [(0, 0), (4, 0), (4, 2), (15, 15)]:
    stem = out / f'stage_{b:x}_{e:x}'
    with Path(f'{stem}.compile.log').open('w') as log:
        subprocess.run([
            'iverilog', '-g2012', '-s', 'tb_br_stage',
            f'-Ptb_br_stage.BRIDGE_MASK={b}',
            f'-Ptb_br_stage.ETPU_MASK={e}', '-o', f'{stem}.vvp',
            *rtl, *diag, bench,
        ], stdout=log, stderr=subprocess.STDOUT, check=True, timeout=30)
    run = subprocess.run(['vvp', '-n', f'{stem}.vvp'],
                         capture_output=True, text=True, timeout=30)
    Path(f'{stem}.sim.log').write_text(run.stdout + run.stderr)
    print(run.stdout, end='')
    run.check_returncode()
    # Intentional non-use is explicit in the RTL. All warning categories remain
    # enabled, and warnings remain fatal for every mask.
    with (out / f'lint_{b:x}_{e:x}.log').open('w') as log:
        subprocess.run([
            'verilator', '--lint-only', '--top-module', 'br_stage',
            '-Wall',
            f"-GBRIDGE_MASK=4'h{b:x}", f"-GETPU_MASK=4'h{e:x}",
            *rtl, *diag,
        ], stdout=log, stderr=subprocess.STDOUT, check=True, timeout=30)
    print(f'lint PASS masks={b:x}/{e:x}')
PY
```

### Checks and evidence

All four masks pass Icarus simulation:

- `0/0`: CPU executes LDI/OUT, then its cache miss to absent West stalls for
  150 cycles, with no bridge grant or invented CPU response.
- `4/0`: CPU performs two 32-bit West stores and a load (six accepted 16-bit
  requests), reads back 2, and live serial configuration routes West external
  input bits to its external outputs.
- `4/2`: NW runs on West/port b, becomes busy, writes four result halves, pulses
  done once, and CPU reads back 6. Held start does not retrigger. Restart on
  missing North/port a stays busy with request asserted and ready/response/data
  zero for 80 cycles.
- `f/f`: production `br_brick` runs alongside the diagnostic copy with matching
  job controls routed through configured eFPGAs. The real CPU initializes all
  four SRAMs. An initial NW/West job plus all eight eTPU/port combinations
  complete; each job writes four halves `6/0/0/0` to its expected bridge.
  Outputs (including CPU links), bridge request/handshake/snoop signals, valid
  CPU response data and SRAM interfaces match production for **684 cycles**.
  This is a directed simulation comparison, not formal equivalence.

Absent bridge/eTPU tieoffs are checked continuously, including asserted absent
start controls. Failures use `$fatal(1, ...)`; all waits have bounded timeouts.
Verilator `-Wall` passes without warnings for all four masks, with fatal warnings
enabled and no warning-category suppressions. Intentional unused partial-grid
inputs and port arrays are handled by explicit reductions in the absent branches.
No synthesis, floorplan, place-and-route, timing closure or fit claim is made.

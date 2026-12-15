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

## Current single-brick U flow

**Revision boundary:** accepted m CTS below is for its frozen older RTL, not
current host-enabled `tt_um_protocol_emulator`. Fresh production run **y**
passes synthesis and both enabled checkers for the final-review generate-host/
reset-gated source fingerprints below; **z** passes three-corner linked
library/port/logical-power audits of y's **new** netlist. v/x apply only to their
earlier source, not this final revision. **No current-source STA or physical
stage is qualified.** Full staged-U integration for this wrapper is still
absent; its legacy CPU fence is not a substitute. See
[the final-review production evidence](RESULTS.md#final-review-host-enabled-wrapper--accepted-production-synthesis-y-and-linked-views-z).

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
branches stay shared. Ordinary data buffers are traversed, never reassigned;
explicit RTL hierarchy remains authoritative. Multiple drivers, cycles, missing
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

`pdn_regions.tcl` sources public `pdn_region_helpers.tcl`, validates the exact
single hard macro and literal wrapper CPU prefix **`^brick[.]cpu[.]`** before
sourcing the default grid, then creates the legacy CPU fence. Missing/extra/
wrong-path/wrong-master/soft macros, missing CPU members, absent placement rows
and region overflow fail closed. The **0.6** utilization, **2.0** aspect, site
snapping and **95%** fit policy are retained. This is **not** full staged-U
region/helper/capacity integration, which remains required before floorplan
advancement.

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

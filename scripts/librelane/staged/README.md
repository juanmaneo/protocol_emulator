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

The current production `br_brick` target is separate from the historical diagnostic
copies below. `physical_config.py` uses one SRAM, four paired-nibble U fences,
shared CPU control, one four-LUT eFPGA, one eTPU and a reserved perimeter corridor.
The 20 µm horizontal PDN pitch lands on the SRAM's short upper `VDDARRAY!` pins;
50 µm missed them at the fixed origin. Both SRAM supplies remain connected to VPWR.
Run f passed PDN, then stopped before legalization because post-GPL repair filled
the shared strip to 91.15%, above the unchanged 85% limit. Run g's first expansion
passed legal placement, then exposed unclassified CTS inverter dummy loads and
further clock-helper growth. The current strip uses measured unused space only:
`(410,30)–(650,680)` µm, preserving a 10 µm west gap and all independent block
footprints, U channels, corridor and SRAM halo. Clock-only dummy loads are checked
and counted, not exempted. Detached run h **passed legal placement and CTS**:
shared measured 84.7461%, leaving only 393.09 µm² below the 85% guard. Run i's
post-CTS repair stopped on an unrecognized inserted IHP delay gate, before
capacity or legalization. The narrow fix checks connected, distinct signal
input/output nets on exactly the PDK's `holdN`/`dlygate4sd[123]_1` cells. In
baseline `d537452`, all unowned helpers were charged to shared. A real diagnostic replay found 2,571 delay cells and
**174,724.9056 µm²** of shared logic, rejected at **112.8561%** occupancy by the
unchanged production gate. Even the largest rectangular strip preserving the
other footprints and channels is short **35,183.0304 µm² at 85%**. That upper
bound removes the west gap and is not selected or routing-qualified; the current
10 µm west gap is retained. This bounds baseline all-shared accounting, not every
possible floorplan or connectivity-aware ownership.
Detached confirmation k exited **1**, not OOM, at the same capacity gate,
before detailed placement, with no accepted repair state or saved ODB. See
[current run evidence](RESULTS.md) for the exact h configuration and the raw,
**unaccepted** j repair database. The connectivity-aware replay described below
now also has accepted legal CTS, but no accepted post-CTS repair.

[Read-only hold diagnosis](RESULTS.md#hold-repair-root-cause-investigation-read-only)
finds internal timing demand, not external-interface hold repair: 2,263 fast
negative endpoints versus 84 typical. Blanket 0.25 ns hold uncertainty drives
most broad standard-cell demand, while true SRAM hold/skew remains even without
that term in an arithmetic sensitivity check. Charging every delay helper to
shared further concentrates area, but redistributing non-shared-serving delays
alone still exceeds the 85% shared allowance. Positive external min-path slacks
validate only the current generic budgets, not ULPI or board timing.

Current ownership follows checked connectivity for hierarchy-unowned clock
buffers, clock-only dummy loads and the three supported hold-delay masters.
A helper moves only when all real downstream sinks belong to one region;
cross-region branches stay shared. Dummy loads are excluded from real sinks
but follow their driving subnet. Ordinary data buffers are traversed, never
reassigned; explicit RTL hierarchy remains authoritative. Multiple drivers,
cycles, missing real sinks/sources and malformed pins fail before group changes.
All cells still count, and the geometry, PDN, SDC and 85% limit are unchanged.
On retained h, 178 clock helpers / 4,604.9472 µm² become local. On raw j, an
additional 1,430 hold helpers / 23,351.328 µm² become local, but shared still
fails at **94.7990%**, **15,170.83344 µm² above its 85% allowance**. This is
in-memory accounting of an unlegalized database, not repaired placement or
power evidence. See [ownership and replay evidence](RESULTS.md#connectivity-aware-helper-ownership).

Generate only, from the repository root:

```sh
python3 -B -m scripts.librelane.staged.physical_config all --pdk-root target/pdk \
  --output-root target/physical-brick-helper-20261214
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
    "target/physical-brick-helper-20261214/middle/config.json",
    pdk_root="/home/neo/dev/protocol_emulator/target/pdk",
)
flow.start(tag="new-unique-tag", to="OpenROAD.CTS")
```

Launch that process with detached `docker run -d`/Podman, persistent log redirection,
explicit installed tool paths, and no container timeout. The inspected local image
and exact confirmation command are recorded in
`target/physical-audit/shared-budget/launch-k.txt`; its entry point is
`continue-delay.py`, launch inspection is `launch-k-inspect.json`, and persistent
log is `middle-k.log` in that directory. This continuation checks all four fresh
manifests/schemas and that only `physical.tcl` changed from h before loading the
accepted pre-repair state. The [results](RESULTS.md#fresh-configuration-and-detached-confirmation-k)
record k's completed status: exit **1** at **12:18:06.962495487 UTC**, with no
accepted continuation state or ODB (`k-final-evidence.json` and
`k-final-inspect.json`).
Old h manifests are now stale against the modified
hook; do not use them to launch new work. Run h's historical accepted CTS
states/report hashes and exit remain in `h-final-evidence.json` /
`h-final-inspect.json`; `audit-h.log` records the separate read-only geometry and
SRAM supply audit. The raw repair capture and unchanged-gate rejection are
hashed in `delay-capacity-evidence.json`. Run g's exit and accepted placement
states remain in `target/physical-audit/shared-budget/g-final-evidence.json`.
Run f's final inspection and failure snapshot remain `attempt-f-final-inspect.json`
and `run-f-final-evidence.json` under `target/physical-audit/pdn-fix/`.
The recorded container name, output log and run tag already exist: preserve them,
and use new names/paths for any future launch. The 12:20:08 UTC snapshot found
all live manifest inputs equal to k's and only the physical hook different from
h's; the final 12:22:30 UTC recheck found the same, with all four current
manifests verified. This is not validation of future RTL edits. Run identities
and hashes are in `target/physical-audit/hold-diagnosis/source-snapshot.json`
and `source-snapshot-final.json`.
Do not use a failed tag lookup as proof that an immutable image is unavailable.
The factory checks input hashes, gates fresh aggregate/VPWR/VGND counters immediately
after PDN, and preserves pre/post-placement and CTS ownership/outline/legalization
gates. No metrics are invented for runs stopped before PDN. This is characterization
of logical top ports, **not a legal Tiny Tapeout pin map or signoff**.

The separate connectivity-aware replay used frozen h input views from accepted
**step 33 (pre-CTS)**. Container `physical-helper-replay-20261214-l2` ran detached
from the immutable image, without a timeout, and finished on 2026-12-14 at
**12:42:42.631951179 UTC**, exit **1**, not OOM-killed. Its exact argv, source
snapshot, persistent `replay-l2.log`, `final-l2-evidence.json` and
`final-l2-inspect.json` are under `target/physical-audit/helper-ownership/`;
outputs are under
`target/physical-brick-helper-20261214/middle/runs/u-middle-20261214-l/`.
CTS and the following typical-corner STA are accepted. Shared CTS area is
126,599.7600 µm² with 4,998.03696 µm² headroom; total legalization displacement
fell from 156,192.7 to 58,605.5 µm. Post-CTS repair inserted **2,647 hold buffers**
and failed at **94.7404% shared occupancy**, **15,080.11344 µm² above the unchanged
85% allowance**, before the underlying legalizer ran. Setup repair also left
`RSZ-0062` / a `zero_hi_out` violation. There is no step03 output state or ODB,
final STA, accepted repaired placement or post-repair power-connectivity proof.
PDN zeros are inherited from h, not a new PDN run. This measures the **frozen h
RTL snapshot**; final evidence records matching live inputs at its observation,
not validation of concurrent or future source changes. See the
[completed repair and next diagnostic experiment](RESULTS.md#completed-l-post-cts-repair-capacity-rejection).

```sh
python3 -B -m unittest scripts.librelane.staged.test_physical_config
```

Recorded pre-replay checks pass: **52 targeted tests**, **156 static Tcl checks per cascade
variant**, and full staged discovery **128 tests / 115 pass / 13 optional-tool
skips**. Static tests exercise the real inventory/capacity entry points with
fake OpenDB objects; they are not placement or power evidence. Compilation,
Ruff format/check and strict mypy pass for the two physical Python modules.
The logs are `{tests-final,full-tests,compile,format,lint,types,tcl}.log`
under `target/physical-audit/helper-ownership/`. The added OpenDB-boundary
fixtures test local/mixed clock branches, buffer/inverter dummy loads, hold
chains, authoritative hierarchy, forbidden transfers, accounting and malformed
topology. The final documentation-only reconciliation did not rerun these tests;
all 747 frozen hashes and four live manifests were reverified. The real OpenROAD capacity audit is
separate: its exit 0 means the expected **capacity rejection** was observed,
not that repair, placement, power or timing passed. No accepted post-CTS repair,
routed fit or signoff is claimed.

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

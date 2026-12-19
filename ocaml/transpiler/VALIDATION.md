# Models/HDL validation and remaining gates

Follow the [coding rules](../../coding_rules/README.md). Current checks cover Spade CPU
lowering at 2, 3 and 8 nibbles and complete production Veryl generation, including explicitly
annotated CDC. The production Spade brick now has an explicit functional SRAM binding
and full directed/seeded public-port co-simulation; physical closure remains separate.

The earlier investigation below dates from 2026-12-14 and is retained as historical evidence;
the later CPU and CDC sections supersede its narrower translation scope. FPGA implementation
and physical-flow signoff are outside this validation.

## Execution environment and reproduction

Docker retains `protocol-emulator-dev:latest` (image `c575cd541f3b`); the separate Podman
store has no containers after restart. Jobs run **detached**, without Docker timeouts, with the
repository mounted read-only at `/source` and source snapshots copied to private `/work`.
Tools include Veryl 0.23.0, Spade 0.21, Verilator 5.032 and Yosys 0.52.
The final public rerun uses `/work/build/canonical-public-root` with
`CARGO_TARGET_DIR=/work/build/canonical-public-target`, an independent copy of the same
sources. This avoided contention with the supplementary workspace test's Cargo lock;
that test builds its separately pinned Verilator 5.054. Both jobs were launched detached,
without Docker timeouts.

Copy only `veryl/src/`, `Veryl.toml`, `Veryl.lock` and required tests, not stale `.build`,
`sv/` or file-list metadata. For `sv-check`, also copy the existing functional SRAM models
under `target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog/`. Omitting these makes
`sv-check` stop at its prerequisite check, not at an RTL failure.

Commands run from `/work`, except where noted:

```sh
mkdir -p /work/build
dune build --root /work/ocaml --build-dir /work/build/dune ./transpiler
dune runtest --root /work/ocaml --build-dir /work/build/dune --force ./transpiler
/work/build/dune/default/transpiler/bin/main.exe veryl veryl/src systemverilog/rtl/*.sv
(cd veryl && veryl fmt && veryl fmt && veryl fmt --check && veryl build)
scripts/test_spade_alu.sh
scripts/test_veryl_checks.sh
cargo xtask test-veryl-brick
cargo xtask hdl-check
cargo xtask sv-check 1
cargo xtask sv-check 200
cargo test -p xtask
cargo check -p xtask
cargo clippy -p xtask --all-targets -- -D warnings
cargo fmt --check
```

The public shell scripts dispatch to `cargo xtask test-spade-alu` and
`cargo xtask test-veryl-checks`, respectively. The latter now reads `systemverilog/rtl/`,
not the obsolete `rtl/` path. Its new prefix regressions are part of the public command,
not unused testbenches.

## Prefix and grid root causes

### CPU/eTPU prefix scheduling

Separate partial assignments to different levels of one packed vector or unpacked array
made Verilator aggregate otherwise feed-forward dependencies. The eTPU reported
`ALWCOMBORDER`, `MULTIDRIVEN` and `UNOPTFLAT`; the CPU also had an aggregate dependency
through `cy[0]` and the zero-prefix network. Merely changing each level to a whole-vector
assignment, or changing the eTPU stages to an unpacked array, did not remove `UNOPTFLAT`.

`systemverilog/rtl/etpu.sv` and `protocol_emulator.sv` now compute all prefix levels in
one ordered `always_comb` process with blocking assignments and constant-bounded loops.
The CPU uses a separate `carry_seed`; only the final whole-core zero is needed, so that
result is the reduction of all nibble-zero outputs. The G/P equations and pass-through
copies retain four-state logic. Initialization covers every destination; every meaningful
stage bit is overwritten before it is read. CPU prefix stages are now one flat packed
vector: unpacked temporaries triggered Yosys's warning-fatal `Replacing memory ... with
list of registers`, and multidimensional packed indexing hit Icarus's variable-index
restriction. The flat layout avoids both without changing bit indices or equations.
No warning suppression or two-state coercion was added.

### Grid response routing

The original grid had separate continuous assignments to indexed slices of `pt_req_ready`,
`pt_rsp_valid` and `pt_rsp_data`. Veryl lowered these into separate `always_comb` writers,
causing six fatal `MULTIDRIVEN` diagnostics. `systemverilog/rtl/br_etpu_grid.sv` now routes
through flat temporaries with one combinational writer, then copies each complete bus to
its original packed shape. The original bridge/eTPU mapping constants remain the sole
topology definition; each of the eight eTPU ports receives a direct four-state copy.
Flat aggregate bridge buses feed the routing process; the original bridge-local wires
remain connected to their instances and to the CPU response path.

The first single-writer version passed Verilator but failed Icarus: variable indices into
multidimensional packed arrays are unsupported, and moving the bridge-local wires broke
existing bench references. The flat temporaries remove the indexing restriction, while
retaining the original local connections avoids changing that bench. No test-only hook
or alternate topology was added.

Generated `.veryl` files were regenerated, not hand-patched. Anonymous generate-label
changes in dependent generated files were also regenerated; the orphan
`pe_carry_hop.veryl` was preserved.

## Veryl lowering and regression coverage

### Veryl clock-domain review (2026-12-16)

This subsection records the initial conservative domain-inference gate. Its actual
CDC rejection status is superseded by [explicit CDC intent](#explicit-cdc-intent-2026-12-16)
below; the initial evidence is retained for comparison.

`emit_veryl.ml` uses `veryl_domains.ml` to infer independent domains rather
than emitting multiple unannotated clocks. Labels use Veryl 0.23 syntax
`'sv_domain_src_clk clock` / `'sv_domain_src_clk logic<WIDTH>`, with the same
annotation on four-state continuous-net bridges. Value/control constraints and
child interfaces propagate to a fixed point. Direct unconditional clock aliases
are tracked separately from data dependencies: a data crossing is **not** proof
that its clocks are identical. Conditional/zero-trip aliases cannot merge clocks.
Unannotated child ports retain their fixed implicit-domain constraint. Generated
labels avoid authored names, module/package names and labels.

The public `test_veryl_domains` suite covers eight accepted modules (independent
register pipelines, single-clock compatibility, alias chains, connected wire and
port bridges, hygienic labels and nested hierarchy) and 17 explicit rejection
cases. Rejections include data/control/reset crossings, two-flop synchronizers
without explicit intent, dynamic-index/loop/case dependencies, whole-signal partial
writes, conditional clock aliases, unknown external domains and shadowed names.
Single-clock emitted text and definition-order independence are checked exactly.

**At this initial gate, actual CDC modules remained unsupported.** `usb_ulpi_cdc_mailbox` rejects with
`clock-domain inference would merge clocks dst_clk, src_clk; explicit CDC intent
is required`. The full five-file `usb_ulpi_fs_cdc_link` dependency closure rejects
with the corresponding `phy_clk, sys_clk` diagnostic. Both public CLI calls return
1 and emit no partial files. Their shared synchronous reset, request/acknowledge
synchronizers, bundled-data path and status synchronizer need explicit reviewed
CDC/reset intent not represented in the current source AST. No all-clocks-equal
fallback, blanket or local inferred `unsafe(cdc)`, RTL edits, generated production
file edits, gate exemptions or SRAM replacements were introduced. The parent/ULPI
owner retains the four-file regeneration and global gate; the two CDC omissions
remain genuine blockers.

Initial-gate evidence is retained in `target/veryl-cdc-review-20261216/`: the sequential
`verify.py` driver records exact argv, working directories, exits and durations in
`results.json`, logs per command in `logs/`, and source/tool hashes before/after.
The accepted fixture project is `accepted-final/`. Validation runs in a detached
one-CPU, 3-GiB container with no network or lifetime timeout, using the retained
`protocol-emulator-w6-matrix:ready` image as a launcher for installed host tools.
The repository is read-only except `target/`; existing per-tool runner deadlines
remain in effect. The container exited 0 without an OOM kill. All 17 commands had
the expected exit code (15 zero, two intentional CDC rejections at 1), and all 57
code/tool hashes were unchanged during execution. The container's Dune logs include
opam's root-user advisory, not a compiler diagnostic. No existing model/Hardcaml
coverage code changed; the previous 1,885/1,885 coverage result is retained, not
claimed as a fresh coverage run or as transpiler coverage.

| Fresh check | Result |
| --- | --- |
| Dune build and forced transpiler tests | All nine suites pass, including previous signed-index/constant/widening guards |
| Veryl 0.23, eight accepted public fixtures | `fmt`, `fmt`, `fmt --check`, `check`, `build` all return 0 |
| Native/generated independent clocks | 512 samples, 1,024 output comparisons; independent scoreboard, including X/Z data |
| Actual mailbox and full link closure | Exact unsupported CDC diagnostics, exit 1, no emitted files |
| Spade CPU, 2/3/8 nibbles | 42,246 comparisons, 288 arithmetic programs; mutation detected |
| Spade canonical nibble/instruction memory/wide | 65,752 / 30,454 / 2,048 comparisons; mutation detected |
| Spade generate | 1,025 comparisons per branch; mutation detected |
| Spade packed connectivity/storage | 65,537 / 131,073 comparisons; mutation detected |
| Spade packed views | 5,513 checks; mutation detected |

Exact commands, per-command logs, retained gate directories and final source hashes
are listed in `target/veryl-cdc-review-20261216/RESULTS.md`. This validation does not
turn either actual CDC rejection into a passed production completeness gate.


### Explicit CDC intent (2026-12-16)

The initial unsupported-CDC result above is superseded by generic, explicit source
contracts. `(* veryl_cdc = "src_clk -> dst_clk : source_q" *)` belongs to one
procedural or continuous assignment; `(* veryl_shared_sync_reset *)` belongs to an
unsigned scalar reset input. The AST retains these contracts. Domain inference
validates named clocks, source signals, destination context and reset-only use,
while keeping unlisted data, conditions, indices and subsequent reads checked.
Unknown/misplaced attributes and unannotated crossings still reject. There are no
module-name or signal-name exceptions and no inferred all-clocks-equal fallback.

Veryl 0.23 disallows `unsafe(cdc)` inside `always_ff`. Each approved read instead
uses one typed `let ...: 'domain tri ... = source` inside a module-level
`unsafe(cdc)`. `tri` is essential: plain `let`, or a variable plus `assign`, emits
an `always_comb` buffer and changed the mailbox reset-edge trace. The final
continuous identity net preserves widths, signedness, X/Z values and declaration
order. Only approved reads are redirected, not whole processes. Forwarded reset
copies use `$unsigned(copy)`, an identity for the validated unsigned scalar that
prevents Icarus collapsing the net into a child variable input. No child port types
or source RTL logic were changed. The alternative `input tri` was not retained:
Veryl 0.23 emits invalid `input var tri` SystemVerilog for it.

Initial explicit-intent validation covered six positive `test_veryl_cdc` modules
and 31 rejection cases, plus explicit Spade rejection of CDC metadata. The later
[cast-discovery review](#cdc-cast-discovery-review-2026-12-16) adds two positive
modules without changing these existing outputs. Positive cases include two clock
domains, shared reset gating/forwarding/fanout, signed packed data, localparam-sized
copies, single-clock contracts and hygienic names. All ten transpiler suites pass,
including the previous signed constant, nested widening and signed dynamic-index
regressions. The three `elab.ml` changes required by CDC are mechanical `Assign`
record adaptations; the signed guards are unchanged. Its current SHA-256 is
`42cbe7b0960a851dd21f2062fb540283cc30dcbf5b7ff80db4b1d1fa097a98ab`.

Fresh final-code evidence is in `target/veryl-cdc-intent-20261216/RESULTS.md`,
`results.json`, `traces.json`, per-command logs and before/after source manifests.
The main run used detached container `veryl-cdc-intent-20261216-v7`, one CPU,
3 GiB, no network, read-only sources and writes only under `target/`. It exited 0
without OOM. All 83 tool invocations have their expected exit: 76 zero and seven
intentional rejection exits. All 58 code/tool hashes were unchanged across the run.

| Fresh check | Result |
| --- | --- |
| Dune build and forced tests | All ten transpiler suites pass |
| 14 public domain/CDC fixture modules | Real Veryl 0.23 `fmt`, `fmt`, `fmt --check`, `check`, `build` pass |
| All production RTL plus TT wrapper | 34 generated files pass the same real Veryl pipeline; only the two scratch CDC sources carry added annotations |
| Remove each of six source contracts | All reject with explicit CDC diagnostics and emit no partial files |
| Remove one generated CDC waiver | Real Veryl rejects with `mismatch_clock_domain` |
| Actual mailbox/link co-simulation | All 14 variants pass independent scoreboards and match all 31,177 native/generated trace/counter/capacity records exactly |
| Four-state public CDC/reset fixtures | 1,024 samples / 4,096 output comparisons; exact native/generated agreement for X/Z reset/data and same-domain reset fanout |
| Spade CPU | 42,246 public-port comparisons, 288 arithmetic programs, mutation detected |
| Spade canonical | 65,752 nibble / 30,454 instruction-memory / 2,048 wide comparisons, mutation detected |
| Spade generate | 1,025 comparisons per branch, mutation detected |
| Spade packed connectivity | 65,537 combinational / 131,073 storage comparisons, mutation detected |
| Spade packed views | 5,513 checks, mutation detected |

Mailbox parameters are widths 1, 3, 9 and 12 with source/destination half-periods
(3,11) and (11,3): all eight runs deliver 96 words each. Link parameters are
capacities 1, 3 and 5 with `(LOW_SPEED,SYS_HALF)` equal to `(0,3)` and `(1,17)`:
each run completes eight TX results, including backpressure, RX overflow, startup,
common reset and stopped-destination scenarios. All native/generated Icarus
compilation logs in this matrix are warning-free. The supplemental four-state
public-fixture run used detached container `veryl-cdc-four-state-20261216-v3`, which
also exited 0 without OOM; all four of its compiler/simulator commands pass, without
warnings, and the 58 hashes still match. No differences or reset samples were
filtered. Exact per-variant counters and command arguments are retained.

This work did not edit canonical SystemVerilog or checked-in Veryl. The parent and
ULPI owner retain production annotation, regeneration and final global-gate
ownership; exact placement of the four assignment attributes and two reset
attributes is recorded in `target/veryl-cdc-intent-20261216/COORDINATION.md`.
These contracts do not prove metastability safety, reset sequencing, physical
synchronizer constraints or bundled-data stability. Whole-signal domain inference,
conservative generate-branch checking, and rejection of procedure-local/unpacked
crossing sources or unknown external reset forwarding remain explicit limitations.
Spade multi-clock intent and full brick/SRAM lowering remain unsupported; no dummy
SRAM substitution or new equivalence claim is made. This is fresh transpiler and
co-simulation evidence, not a fresh Hardcaml/model coverage run.

### CDC cast-discovery review (2026-12-16)

An independent review found that the discarded CDC discovery render populated
`scope.casts`. The final render then emitted every discovered alias before its
first body item, ahead of localparam dependencies. The exact unsigned repro uses
`localparam int W = 8`, `source_q <= W'(d)` on `a_clk`, and an explicitly annotated
transfer to `q` on `b_clk`. The retained pre-fix public CLI accepts it, but real
Veryl 0.23 rejects its output with `referring_before_definition` for `W`.

`emit_veryl.ml` now clears the discovery render's cast table before the final
render. Discovered CDC bridges remain intact; aliases are rediscovered and emitted
at first use, after their localparams. The public test adds `cdc_cast_localparam`
and `cdc_cast_chain`, including signed casts and two successive localparam widths.
Both assert declaration-before-use and deterministic output. The test executable's
new `--emit-sv EXISTING_DIRECTORY` mode emits all eight CDC source fixtures for
repeatable public CLI testing.

Fresh evidence is retained in `target/veryl-cdc-cast-review-20261216/RESULTS.md`.
Detached container `veryl-cdc-cast-review-20261216-v2` exited 0 without OOM, using
one CPU, a 3-GiB cap and no network. All 20 recorded commands have the expected
exit: 19 zero and the one intentional pre-fix Veryl rejection. Checks include:

- Dune build and all ten forced transpiler suites, including prior Spade signed
  constant, nested widening and signed dynamic-index regressions.
- Eight CDC fixtures translated through the public CLI, byte-identical to the
  public API output; together with eight domain fixtures, all 16 pass real Veryl
  `fmt`, `fmt`, `fmt --check`, `check` and `build`.
- All 34 production generated files byte-identical before/after the fix and to the
  checked-in Veryl, using exactly the same snapshotted RTL inputs. The complete
  fresh production output passes the same real Veryl pipeline.
- All 14 previously validated public fixture files remain byte-identical. Only
  the two added regression fixtures introduce new generated files.
- All 58 tested source/tool hashes remain stable during the run. Relative to the
  preceding intent validation, only `emit_veryl.ml`, `test_veryl_cdc.ml` and the
  rebuilt CLI hash change. `elab.ml` and all Spade sources are unchanged.

This review changes only the emitter, its public CDC test and local README/report;
no canonical RTL, checked-in generated source or central documentation is edited.
The prior full Spade and CDC trace matrices are retained evidence, not rerun here:
this emitter-only change leaves their production Veryl bytes unchanged. Exact
commands, input/source hashes and parity file lists are in the retained report.

### Constant continuous drivers in generate alternatives (2026-12-16)

The coordinated CPU has procedural response registers in its cascade branch and
constant continuous drivers in its direct branch. Module-wide driver collection
must keep those destinations as variables. Previously, Veryl turned the constant
assignments into zero-sensitivity `always_comb` processes. The emitter now inserts
an assignment-local, exactly typed `tri` source inside the continuous branch and
copies it to the original variable. No driver is inserted in the procedural branch;
width, signedness and four-state fills retain their assignment context. Mixed partial
writes, unpacked aggregates and non-logic types are not newly supported by this fix.
The prefix CPU bench explicitly connects `cascade_advance` to one and leaves its
unused cascade outputs open, matching its direct-mode configuration.

The public API regression checks branch-local constants, signed types, stable and
collision-free names, and the CDC discovery second render. The public CLI fixture
`veryl_constant_controls.sv` compiles with real Veryl and compares native/generated
constant and registered branches against an independent scoreboard at widths 3,
8 and 17. It covers X/Z fills, signed extension, internal child inputs, wire
initializers and pre-/post-clock old-state observations. The pre-fix emitter hash
`e449c9247045522d333cd1bea649a84e1910a6bc3d113cc93a40d762d0896106`
reproduces seven zero-sensitivity warnings and is rejected by this unchanged runner.

Fresh evidence is under `target/veryl-constant-drivers-20261216/`:

- All eleven forced OCaml transpiler suites pass, including the Spade signed-index,
  signed-constant and nested-widening guards.
- Four public fixtures pass real Veryl formatting/build and warning-fatal Icarus
  compile/simulation: 6,144 prefix checks, 2,049 storage checks and 1,026
  constant/registered checks at each of the three widths (each checks both DUTs).
- All 42 production units pass `veryl fmt` twice, `fmt --check`, `check` and `build`.
  All sixteen native/generated CPU/eTPU prefix simulations pass: CPU SLICES 2, 3,
  5 and 8; eTPU ACC_W 8, 17, 24 and 32. Production inputs and compiler/library hashes
  remain stable during this run. Exact commands are in `production-results.json`.
- Comparing the pre-fix and fixed emitter against the **same current inputs**, 41
  of 42 formatted Veryl files are byte-identical; only `protocol_emulator.veryl`
  changes. All 19 production Spade files are byte-identical. This is emission parity,
  not a new full-brick behavioral run. Older retained Spade output differs in two
  files because the coordinated core RTL changed separately.
- Python syntax, Ruff formatting/lint and strict mypy pass for the modified runner.

The scratch run uses Veryl 0.23.0 and the separately documented Icarus 13.0 input-var
conformance backport, with one CPU and a 2-GiB address-space cap. At this verification,
the checked-in `protocol_emulator.veryl` still needs regeneration by its owner;
no checked-in generated source or canonical RTL is changed by this fix. Final global
source-parity/brick gates remain the generator/parent owner's responsibility after
coordinated core hashes are finalized. No diagnostic waiver is added.

### Concurrent RTL integration (2026-12-15)

Regenerated from all current `systemverilog/rtl/*.sv` inputs plus the production
`systemverilog/tiny_tapeout/tt_um_protocol_emulator.sv`, using the public OCaml CLI,
then `veryl fmt` twice, `veryl fmt --check`, `veryl check` and `veryl build` with
Veryl 0.23.0. The changed checked-in sources are `br_brick.veryl`,
`br_cascade_edge.veryl`, `usb_ulpi_fs_packet_buffer.veryl` and
`tt_um_protocol_emulator.veryl`. No generated HDL was hand-edited and no lowering
approximation or new unsupported-construct exemption was needed.

The existing RTL-directory discovery already includes both new leaf modules.
The xtask generation list and public source-parity list now also include the
Tiny Tapeout wrapper, which lives outside that directory. `Veryl.toml` already
uses directory discovery; `veryl build` regenerated its ignored SV output and
`protocol_emulator.f` automatically. The retained `pe_carry_hop.veryl` helper was
not deleted or changed.

Evidence is under
[`target/veryl-concurrent-integration-20261215-sol/`](../../target/veryl-concurrent-integration-20261215-sol/).
[`input.sha256`](../../target/veryl-concurrent-integration-20261215-sol/input.sha256)
records the 29 production inputs; the integration runner additionally records its
unchanged benches and functional SRAM models in `integration-input.sha256`.

| Command/check | Observed result | Log in that directory |
| --- | --- | --- |
| Dune build and `dune runtest --force ... ./transpiler` | PASS; all four transpiler suites | Terminal output |
| `scripts/hdl_check.sh` with the extracted Spade executable on `PATH` | PASS, exit 0; Veryl and Spade compile and lint warning-free | `hdl-check.log` |
| `scripts/test_veryl_checks.sh` | PASS, exit 0; 29 freshly generated formatted sources match the checkout; 6,144 fixture checks; 2,048 production CPU/eTPU checks; 12 generated plus 12 authored parameter tops; expected guard-mutation rejection | `veryl-checks.log` |
| `scripts/test_veryl_brick.sh --keep` | PASS, exit 0; 493 cycles x 18 fields; CPU/eFPGA/eTPU mutations detected at cycles 85, 304 and 413 | `veryl-brick.log` |
| `python3 target/veryl-concurrent-integration-20261215-sol/check_integration.py` | PASS, exit 0; 13 native/generated pairs, warning-free compilation and identical bench output | `integration.log` |
| `cargo check -p xtask`, `cargo test -p xtask`, `cargo clippy -p xtask --all-targets -- -D warnings`, `cargo fmt --check` | PASS, exit 0 | Terminal output |
| Python byte compilation, Ruff formatting/lint and strict mypy for `check_veryl_prefix.py` | PASS, exit 0 | Terminal output |
| `cargo test --workspace` | FAIL, exit 101, before workspace tests completed: `hw_marlin` bundled Verilator build encounters `FlexLexer.h:152:38: error: macro 'yyunput' passed 2 arguments, but takes just 1` | `workspace-tests.log` |

The 13 integration pairs reuse the authors' benches without modifications:

- All four `HAS_LO`/`HAS_HI` cascade-edge configurations (65,536 patterns plus X/Z),
  the standalone CPU adapter comparison and the two-brick cascade comparison.
- The legacy Tiny Tapeout loader and pin-only QDF host bench, with the real
  synchronous IHP SRAM simulation model. The latter covers preload vectors
  1001/1002/1003, live refill including a 512-byte packet, serial abort/reset,
  concurrent client arbitration and legacy-view isolation.
- USB packet-buffer capacities 1, 2, 3, 5 and 128. Native/generated edge counts
  match respectively at 451, 694, 753, 873 and 3,310, along with TX/RX counters.

The brick trace's existing Icarus-notice allowances are unchanged. The separate
13-pair integration run rejects every warning or `sorry` diagnostic. These are
simulation/source-parity results, not new physical signoff or full Spade support.
The failed Rust workspace build is separate from the passing installed-tool HDL
checks and was not repaired outside this integration's ownership.

### Previously retained lowering coverage

`lib/emit_veryl.ml` preserves unpacked dimensions on both initialized and uninitialized
wire declarations. Zero-based descending ranges are supported **only when fully indexed**;
ascending/nonzero-lower-bound ranges and whole-array reads, writes or initializers are
explicitly rejected. This preserves element indices without pretending that reversing
aggregate order is safe. All 25 current RTL inputs now generate successfully.

Continuous four-state expressions, including constant wire initializers, use `tri logic`
so Veryl emits native SystemVerilog `assign`, not constant or partial procedural writers.
Ports and instance-connected signals retain their variable declarations and receive a
single whole-value copy from an internal, same-shaped `continuous_<name>` net. Continuous
assignments and known child output connections target that net; child inputs still read
the original variable. This handles buses with both continuous and child-output slice
drivers without multiple procedural writers. Generated names avoid authored identifiers
and previously allocated bridges; a regression failed before the latter fix and passes
afterward. All 25 production outputs are byte-identical before/after that naming-only fix.

This avoids Veryl 0.23's invalid `output var tri logic` and Icarus's inout coercion when
nets are directly connected to input-variable ports. Expression evaluation stays on the
native net, preserving constants, X/Z and assignment-context signed widening. Procedural
destinations, clocks, two-state types, integers, enums and named types are not converted.
This is not a claim of unrestricted SystemVerilog net, multi-driver or inout support.
No diagnostic suppression, two-state coercion or generated-SV repair was added.

`ocaml/transpiler/test/check_veryl_prefix.py` uses the real CLI, Veryl and Icarus and rejects
compiler/simulator warnings, errors, fatal diagnostics and `sorry` notices. It is invoked
by `cargo xtask test-veryl-checks` and can also be run directly:

```sh
python3 ocaml/transpiler/test/check_veryl_prefix.py \
  --transpiler /work/build/dune/default/transpiler/bin/main.exe
```

Coverage:

- **6,144** indexed-array/packed-prefix cases, including every four-state four-bit input,
  out-of-range reads and sizes 1, 3 and 5, against RTL and independent expectations.
  The same sweep checks constant X/Z wire initializers through child ports, parameter
  constants, signed widening/arithmetic shift, mixed continuous/child-output slices and
  compiled probes of first, else-if and nested-wrapper generate labels.
- Production CPU: **128 cases per width**, at 2, 3, 5 and 8 slices, through instruction
  writes, memory responses and stores. Operands include X/Z; expected addition uses an
  independent serial bit-carry recurrence, not the production grouped prefix network.
- Production eTPU: **128 read results per width**, at accumulator widths 8, 17, 24 and 32,
  through LOAD/STREAM/READ. Expectations use carry-save compression followed by a serial
  carry recurrence, preserving known bits instead of replacing an uncertain sum with all X.
- Both production benches run against authored and freshly generated HDL: **1,024 CPU
  cases plus 1,024 eTPU reads** in total. No hierarchical forcing or production test hooks.
- Parameter-error checks cover **12 generated plus 12 authored tops** and compiler-failure
  rejection. The public runner reaches its final cache-hierarchy-guard mutation, observes
  exactly the expected `tb_hier_bad_order` failure and reports mutation sensitivity verified.

The existing grid bench exercises both ports of all four eTPUs, complementary concurrent
layouts, CPU contention, result invalidation and refill/write races. Both authored and
generated grid runs use it unchanged and finish with a standalone `PASS`; no alternate
topology or replacement testbench was introduced.

The unchanged bench now elaborates against generated grid HDL, including its
`dut.g_bridge[b].bridge.g_cpu_cache.cpu_cache.pending_addr_q` probe. The emitter preserves
explicit labels on first, else-if and else branches and does not flatten a named wrapper
around a nested conditional. Anonymous arms retain generated labels; reserved labels use
the existing renaming rules. Public-emitter tests and compiled hierarchy probes cover
these cases. No bench aliases or generated-SV patches were added.

### Fresh evidence and remaining limits

The final generator snapshot is in the detached `models-hdl-generator-20261214` container;
per-command logs and numeric completion markers are under `/work/logs/`. Earlier flat,
packed and grid-v2 snapshots retain the failed experiments, not final acceptance evidence.
The `accepted-*` results below precede canonical formatting; `canonical-*` logs record
fresh regeneration, formatting and hardware reruns. `isolated-*` logs record final public
gates against the separate, byte-identical source snapshot.

**Both public wrappers pass after canonical formatting.** `isolated-public-veryl.log`
completes the strict fixture, source-format/parity gates, all authored/generated CPU/eTPU
cases, parameter checks, compiler-failure self-test and final guard mutation. The mutation's
deliberately failing `tb_hier_bad_order` output is expected; the wrapper returns zero only
after verifying that exact failure. No warning filter was changed.
`isolated-public-spade.log` checks all 4,096 ALU/prefix combinations.

Warning-fatal Verilator lint and Yosys `synth; check -assert` also pass on both authored
and generated CPU at `SLICES=3,5` and eTPU at `ACC_W=17`. All 12 commands returned zero.
The bridge-name collision regression failed before the fix, passed afterward, and a
second generation reported `25 GENERATED_DIFF []` against the already tested production
outputs. Those outputs were the pre-format inputs, with the orphan
`pe_carry_hop.veryl` preserved. The pre-format checkout comparison reports
`FINAL_SOURCE_SNAPSHOT_DIFF []`, `GENERATED_COUNT 25` and `GENERATED_DIFF []`.
An earlier audit of 62 source/runner/bench files, including the public wrappers and
unchanged grid bench, reports `SOURCE_DIFF []` in `accepted-final-review.log`.
The final post-format audit compares **86 source/runner/bench files** with the isolated
public snapshot: `SOURCE_DIFF []`. All **26 formatted checked-in Veryl files** also match
the canonical generation project: `FORMATTED_DIFF []`, including the retained orphan.
See `canonical-final-source-audit.log`.

The brick baseline trace passes. Its eFPGA mutation initially found zero sites because
it still searched for `always_comb ext_out = routed[...]`. The mutation now targets the
unique native `assign continuous_ext_out = routed[...]`; the rerun detects all three
faults and returns zero. The existing brick diagnostic allowances are unchanged, not
extended. This is not a claim of globally warning-free arbitrary generated HDL.

Canonical generation now runs the already-required Veryl formatter after the pure OCaml
emitter: `veryl fmt`, `veryl fmt`, `veryl fmt --check`, then `veryl build`. The two passes
are necessary for Veryl 0.23.0: the first wraps long grid indices, and the second removes
four leftover alignment differences. A third pass and check on the probe also passed.
The public runner applies this bounded pipeline in its scratch project; the prefix
regression applies it to fixtures and production, checks the entire checked-in project's
formatting, and byte-compares all 25 current generated sources with the checkout.
The retained orphan `pe_carry_hop.veryl` is formatted, not silently deleted or replaced.
No formatter failure is ignored, no unbounded retry or dependency was added, and no
handwritten emitter snapshots are changed merely to imitate Veryl's formatter.
Deliberate private mutations verify both new failure gates through
`scripts/test_veryl_checks.sh`: a formatted-but-stale source is rejected by byte comparison,
and an unformatted declaration is rejected by `veryl fmt --check`. Both return 1 for the
expected reason; after restoring the original bytes, the complete public command passes.

The current host uses Ruff **0.17.5**. `ruff check .` reports only four
`rule-codes-in-selectors` configuration findings in `pyproject.toml:16-17`: `S101` and
`PLR2004` on each line. It reports **no brick-runner source findings**. Earlier container
Ruff 0.15.12 source findings are superseded, not current blockers. Configuration was not
changed. This is not a whole-tree Python lint pass; the remaining four findings are
configuration diagnostics.

### Latest command results

These results were read from `models-hdl-generator-20261214`. Final public results use
`isolated-*`; the initial `canonical-public` batch queued behind the optional workspace
build is not substituted for those completed results. The `accepted-*` reruns use
the final bridge-name fix and updated brick mutation site. The first `final-public-spade`
run encountered the deliberately failing naming regression before its fix; the first
`final-brick` run found the obsolete mutation site. Neither is represented as a passing
run. The earlier serial pipeline finished, including both `sv-check` commands and its
Rust checks. Its aggregate marker still contains those two earlier failures; use the
successful `accepted-*` reruns for the final public-Spade and brick results. A running
process or a queued command is **not** a passing check.

| Command/check | Observed result | Log under `/work/logs/` |
| --- | --- | --- |
| `dune build ... ./transpiler` and `dune runtest ... --force ./transpiler` | PASS; both exit 0, current generator | `canonical-dune-build.log`, `canonical-dune-tests.log` |
| Transpile all 25 RTL inputs; compare generated files with checkout | PASS; `GENERATED_DIFF []` and `FINAL_SOURCE_SNAPSHOT_DIFF []` | `bridge-final-regenerate.log`, `accepted-source-consistency.log` |
| `veryl check`; `veryl build` in `/work/veryl` | PASS; both exit 0, no diagnostics | `accepted-veryl-check.log`, `accepted-veryl-build.log` |
| `cargo xtask hdl-check` | PASS; exit 0, Veryl and Spade compile/lint warning-free after canonical formatting | `isolated-hdl.log` |
| `cargo xtask sv-check 1`; `cargo xtask sv-check 200` | PASS; both exit 0, warning-free lint/synthesis/simulation, 313 runs each match Rust, including one LD/ST event program | `final-sv-fast.log`, `final-sv-full.log` |
| CPU `SLICES=3,5`, eTPU `ACC_W=17`: Verilator `-Wall`, Yosys `-e '.*'` synthesis and `check -assert`, authored and generated | PASS; all 12 commands exit 0, no warnings | `final-{rtl,generated}-{cpu-3,cpu-5,etpu-17}-{lint,synth}.log` |
| Authored and generated grid: unchanged bench, functional PDK models, Icarus `-g2012 -Wall` | PASS compilation; both exit 0, no diagnostics; generated rerun uses canonically formatted sources | `accepted-authored-grid-compile.log`, `canonical-grid-compile.log` |
| Authored grid: `vvp -N /work/build/authored-grid.vvp` | PASS; exit 0, standalone `PASS`, no diagnostics | `accepted-authored-grid-sim.log` |
| Generated grid: `vvp -N /work/build/canonical-grid.vvp` | PASS; exit 0, standalone `PASS`, no diagnostics, from canonically formatted sources | `canonical-grid-sim.log` |
| Generated `br_brick`: Yosys `-e '.*'`, synthesis and `check -assert` | PASS; exit 0, no diagnostics, from canonically formatted sources; SRAM macro uses the existing lint stub | `canonical-brick-synth.log` |
| `scripts/test_spade_alu.sh` | PASS; exit 0, all 4,096 ALU/prefix cases | `isolated-public-spade.log` |
| `scripts/test_veryl_checks.sh` | PASS; exit 0, 6,144 fixture cases, 2,048 production checks, 25-file canonical parity, formatting, parameters and final mutation | `isolated-public-veryl.log` |
| `cargo xtask test-veryl-brick --keep` | PASS; exit 0, 493 cycles × 18 fields, 3/3 mutations detected; existing diagnostic allowances unchanged | `isolated-brick.log` |
| `cargo test -p xtask`; `cargo check -p xtask` | PASS; both exit 0, with formatter-stage integration | `canonical-rust-{tests,check}.log` |
| `cargo clippy -p xtask --all-targets -- -D warnings`; `cargo fmt --check` | PASS; both exit 0, with formatter-stage integration | `canonical-rust-{clippy,fmt}.log` |
| Host Python byte-compilation, `ruff format --check`, `mypy --strict` for both runners | PASS; all exit 0 on current sources | Host terminal (fresh rerun) |
| Host Ruff 0.17.5: `ruff check ocaml/transpiler/test/check_veryl_prefix.py veryl/test/brick_equivalence.py` | PASS; no source findings | Host terminal (fresh rerun) |
| Python reproduction snippet: `ruff format --check --stdin-filename validation_snippet.py` | PASS; exit 0 on current Markdown | Host terminal (fresh rerun) |
| Host Ruff 0.17.5: `ruff check .` | FAIL; four `rule-codes-in-selectors` configuration findings in `pyproject.toml:16-17`, no brick-runner source findings | Host terminal; old `accepted-python-lint.log` is superseded |
| Veryl 0.23.0 formatter probe: second pass/check and third pass/check | PASS; all exit 0, unlike the first pass/check | `format-probe-second.done` |
| Canonical regeneration: `veryl fmt` twice, `veryl fmt --check`, `veryl check`, `veryl build` | PASS; all exit 0; all 26 files formatted by Veryl, not hand-edited | `canonical-generation.done`, `canonical-{format-check,veryl-check,veryl-build}.log` |
| Compiled SV before/after canonical formatting | PASS; all files equal ignoring whitespace | `canonical-sv-comparison.log` |
| Final checkout/snapshot audit | PASS; 86 source files identical, all 26 formatted Veryl files match canonical project | `canonical-final-source-audit.log` |
| Public gate with deliberately stale or unformatted checked-in source | Expected rejection; both exit 1 for the matching new gate | `isolated-reject-stale.log`, `isolated-reject-unformatted.log` |
| `scripts/test_veryl_checks.sh` after restoring original source bytes | PASS; exit 0, complete public command | `isolated-public-restored.log`, `isolated-public-complete.done` |

Both older `cargo test --workspace` jobs (`models-hdl-final-regression-20261214` and
`models-hdl-packed-regression-20261214`) have finished unsuccessfully. All six
`hw_marlin/tests/etpu.rs` tests fail to load the Verilator dynamic library with
`DlOpen { desc: "Dynamic loading not supported" }` under the default
`x86_64-unknown-linux-musl` target. These use earlier RTL snapshots and do not validate the
final RTL or identify a new generator error. No whole-workspace pass is claimed.
At the latest poll on 2026-12-14, the supplementary `cargo test --workspace` attempt in
`models-hdl-generator-20261214` was still building the separately pinned Verilator 5.054.
`canonical-workspace-tests.done` was absent; Cargo, the `hw_marlin` build script, `make`
and compiler/linker processes were active. `canonical-workspace-tests.log` had reached
compilation of `hw_marlin`, `marlin-verilator` and `marlin`, with no completed test result.
This is neither a passing test nor an observed RTL failure. The job remains detached
without a timeout; the scoped public validation completed independently in the isolated
snapshot.

Representative supplementary commands, after the build above:

```sh
verilator --lint-only -Wall --top-module protocol_emulator -GSLICES=3 \
  systemverilog/rtl/pe_pkg.sv systemverilog/rtl/pe_alu_slice.sv \
  systemverilog/rtl/pe_nibble.sv systemverilog/rtl/pe_instruction_memory_bank.sv \
  systemverilog/rtl/pe_instruction_memory.sv systemverilog/rtl/protocol_emulator.sv
yosys -q -e '.*' -p 'chparam -set SLICES 3 protocol_emulator; hierarchy -check -top protocol_emulator; synth -top protocol_emulator; check -assert' \
  systemverilog/rtl/pe_pkg.sv systemverilog/rtl/pe_alu_slice.sv \
  systemverilog/rtl/pe_nibble.sv systemverilog/rtl/pe_instruction_memory_bank.sv \
  systemverilog/rtl/pe_instruction_memory.sv systemverilog/rtl/protocol_emulator.sv
verilator --lint-only -Wall --top-module etpu -GACC_W=17 systemverilog/rtl/etpu.sv
yosys -q -e '.*' -p 'chparam -set ACC_W 17 etpu; hierarchy -check -top etpu; synth -top etpu; check -assert' systemverilog/rtl/etpu.sv
```

CPU `SLICES=5` repeats the first two commands with 5. Generated lint and synthesis use
the same filenames under `veryl/sv/` instead of `systemverilog/rtl/`.
The generated brick synthesis uses an SRAM black box, not a physical memory model:

```sh
yosys -q -e '.*' -p 'hierarchy -check -top br_brick; synth -top br_brick; check -assert' \
  veryl/sv/pe_pkg.sv veryl/sv/pe_alu_slice.sv veryl/sv/pe_nibble.sv \
  veryl/sv/pe_instruction_memory_bank.sv veryl/sv/pe_instruction_memory.sv \
  veryl/sv/protocol_emulator.sv veryl/sv/pe_cpu32.sv \
  veryl/sv/br_cpu_sram_client.sv veryl/sv/br_efpga.sv \
  veryl/sv/br_efpga_client.sv veryl/sv/br_sram_arbiter.sv veryl/sv/br_sram_macro.sv \
  veryl/sv/etpu.sv veryl/sv/etpu_port.sv veryl/sv/etpu_single.sv \
  veryl/sv/br_brick.sv target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv
```

The authored-grid compile and simulation use the existing bench without edits:

```sh
iverilog -g2012 -Wall -c systemverilog/tools/timescale.f \
  -s tb_br_etpu_grid -DFUNCTIONAL -o /work/build/authored-grid.vvp \
  systemverilog/tools/timeunit.sv \
  systemverilog/rtl/br_efpga.sv systemverilog/rtl/br_efpga_client.sv \
  systemverilog/rtl/br_sram.sv systemverilog/rtl/br_sram_arbiter.sv \
  systemverilog/rtl/br_cache.sv systemverilog/rtl/br_sram_macro.sv \
  systemverilog/rtl/br_bridge.sv systemverilog/rtl/etpu.sv \
  systemverilog/rtl/etpu_port.sv systemverilog/rtl/etpu_dual.sv \
  systemverilog/rtl/br_etpu_grid.sv systemverilog/testbench/rtl/tb_br_etpu_grid.sv \
  target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog/RM_IHPSG13_1P_64x16_c2.v \
  target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog/RM_IHPSG13_1P_core_behavioral.v
vvp -N /work/build/authored-grid.vvp
```

For the generated-grid compile, replace only the eleven `systemverilog/rtl/`
source paths with `veryl/sv/` and use `/work/build/generated-grid.vvp` as the output.
The bench, timeunit source and functional PDK models stay unchanged.

### Ascending unpacked storage and open input-port blocker (2026-12-16)

Zero-based unpacked ranges now support both `[DEPTH-1:0]` and `[0:DEPTH-1]`.
Each numeric element index is preserved. Veryl continues to reject whole-array
uses/initializers of ranged arrays; Spade retains its no-aggregate unpacked storage
contract, checked index widths/signedness and 1..1024 length bounds. Packed-range
restrictions and nonzero-based unpacked-range rejection are unchanged.

Fresh evidence is under `target/transpiler-boundaries-20261216/final/`:

- All **11 transpiler suites** pass, including ascending/descending public Spade
  output parity and invalid-bound regressions.
- All eight scoped Python files pass Ruff format/lint and strict mypy.
- The real Veryl prefix/storage runner passes **6,144** existing prefix cases and
  **2,049** ascending/descending storage checks against native RTL and an independent
  scoreboard, including X/Z data, uninitialized storage, holds and NBA old-state reads.
- All **38 current production inputs**, including `usb_cpu_tx`, generate; real Veryl
  format twice, format-check, check and build pass in scratch.
- The current Spade executable regenerates all **19** previously co-simulated production
  brick/cascade sources byte-identically. No new full Spade compilation is claimed.

The separate `tb_pe_cascade_control` generated-Icarus gate is **still blocked**, not
passed. An isolated source with an entirely unused `input var logic` reproduces
input-to-inout coercion even with no tri net or identity assignment. The installed
Veryl 0.23 emitter unconditionally prints `var` on input ports; asking for `input tri
logic` instead prints invalid `input var tri logic`. Input-value casts inside the
module do not fix this behavior and that attempted change was removed. The unchanged
control bench still reports eight multiple-driver errors. No warning waiver, native
bench change, port tie-off, wrapper hierarchy, or generated-SV patch was applied.
Resolving that gate requires a reviewed input-port representation/toolchain remedy;
it is not evidence of a passing global parity gate.

## Spade: full CPU and production brick co-simulation

The public ALU runner now uses the shared `tb_alu.sv` entrypoint, which instantiates
`spade/test/tb_alu_prefix.sv`. It regenerates and compiles the current `(f, group_g, group_p)`
interface and checks **4,096** exhaustive function/operand/carry combinations, independent
expected results and carry reconstruction. See [the leaf tests](../../spade/test/README.md).

All three checked-in leaves regenerate byte-identically and compile together with real
Spade in the final-source review. They pass warning-fatal Yosys synthesis, `check -assert`
and Verilator `-Wall` on Yosys-regenerated netlists
([`leaf-netlists.log`](../../target/spade-packed-final-review-20261214-sol-v1/results-v2/leaf-netlists.log)).
The same rerun passes the **4,096 ALU cases** and **21 seeded memory runs / 330,000 random
cycles**, plus directed checks, with seeds 1, 42 and 999. The exact commands and results are
in [`leaf-regressions.log`](../../target/spade-packed-final-review-20261214-sol-v1/results-v2/leaf-regressions.log).
Those retained leaf runs alone do not establish CPU integration; the current CPU gate below does.

### Packed-view support and review-fix evidence

At the packed-view stage, the backend supported up to two zero-based descending packed
dimensions on ports and wire aliases, with a maximum flattened width of 60 bits.
The canonical-hierarchy increment below supersedes these width/rank limits. Internal packed register
banks retain word-array storage; whole-value views concatenate highest-index words
first. Constant packed selects and trailing constant part selects also work after
supported array-word reads, including `words[address][3:1]`. True unpacked arrays are
not aggregate integers. See [the supported subset](README.md#spade-packed-views).

The two review fixes preserve checked slice widths with explicit Spade result types
(`trunc::<_, uint<N>>`) inside concatenations, comparisons and replications, and distinguish
unranged scalars from explicit `[0:0]` vectors. Scalar bit/part selections, including
nested selections on scalar-array words, fail with typed elaboration errors; explicit
one-bit vectors remain selectable. Bounds, widths and driver checks remain enforced.

The completed final-source review run is retained in
[`validation.log`](../../target/spade-packed-final-review-20261214-sol-v1/results-v2/validation.log).
It rebuilt the public CLI from a read-only source snapshot in a detached, network-disabled
container limited to two CPUs and 4 GiB, without a job timeout; the container exited zero.
[Tool metadata](../../target/spade-packed-final-review-20261214-sol-v1/results-v2/tool-versions.log)
records Spade 0.21.0 at revision `423b451b`, Icarus 13.0, Yosys 0.52 and Verilator 5.032.
The run establishes:

- All three public-API OCaml test suites pass. The public CLI emits the packed-view,
  packed-port and scalar-rank fixtures, and **real Spade 0.21 compilation succeeds**.
  All six original valid review repros also compile, including selected-slice concat,
  comparison and replication. The three original illegal scalar repros reject; the
  expanded gate checks six scalar-selection failures against both the CLI and Icarus.
- **5,513 co-simulation checks** pass, including 4,096 known-valued packed/shift cases,
  256 X/Z data cases and 384 writes compared with unchanged canonical `pe_nibble` RTL
  through its public register view. This translates a bounded projection of canonical
  declarations and shift wiring, **not the full nibble**. A word alias is used only in
  the native projection to accommodate Icarus's nested packed-select limitation.
- Untouched Spade-generated HDL passes Icarus compilation/simulation and warning-fatal
  Yosys synthesis and `check -assert`. Verilator `-Wall` passes on **Yosys-regenerated
  netlists** after `clean -purge; splitnets -ports`, not on raw Spade output. No generated
  HDL is hand-edited and no diagnostic is suppressed.
- All three existing leaves regenerate byte-identically. A retranslated/recompiled
  reversed-register-order mutation fails the independent assertion as intended; its
  logged `FATAL` is expected rejection evidence, not a failed acceptance run.

Controls and indices remain known-valued. The X/Z cases exercise **data only**; they
establish neither general unknown-control/address equivalence nor preservation of
single-bit Z through Boolean lowering.

Scoped Python compilation, Ruff format/lint and strict mypy also pass
([`python-checks.log`](../../target/spade-packed-final-review-20261214-sol-v1/results/python-checks.log));
the focused log records warning-fatal Verilator lint of both authored design fixtures.
The [input snapshot hashes](../../target/spade-packed-final-review-20261214-sol-v1/verified-inputs.sha256)
and [final handoff hashes](../../target/spade-packed-final-review-20261214-sol-v1/verified-sources.sha256)
are retained separately. Earlier evidence under `target/spade-packed-reviewfix-20261214-sol/`
was not overwritten.

With the tools installed, reproduce the focused gate from the repository root with:

```sh
(cd ocaml && dune build --build-dir "$PWD/../target/dune-packed" ./transpiler)
python3 spade/test/check_packed_views.py \
  --transpiler target/dune-packed/default/transpiler/bin/main.exe
```

The separate retained [GNU report](../../target/validation-20261214-current-gnu-v2/validation-report.md)
records **763 passing Rust tests** and includes both functional review fixes. That broad
run was not repeated for this review and did not repeat dedicated Spade long co-simulation;
the fresh focused logs above establish the packed-view and leaf counts.

### Constant packed connectivity (2026-12-15)

The backend now lowers constant indexed part-select reads (`+:` and `-:`) and
continuous constant outer-word writes to flattened packed ports and wire nets. Each
word is a separately checked driver, with descending-index whole-value ordering and
element-level dependencies. Both bounds and widths are checked; overlaps, missing
words, whole/partial conflicts and combinational cycles remain errors. Standalone
RHS `'0`/`'1` literals are sized only where the target type is already checked.
Internal packed storage arrays are not reclassified as wire nets.

The public [packed-connectivity gate](../../spade/test/README.md#constant-packed-connectivity)
passes with real Spade 0.21.0 at the Dockerfile-pinned revision `423b451b`, Icarus 13.0,
Yosys 0.66 and Verilator 5.054. The compiler was built under root `target/` by a detached
user service capped at two CPUs and 6 GiB; no image was built. The final run is recorded
in [`spade-connectivity-final.log`](../../target/spade-connectivity-final.log), with
[fixture hashes](../../target/spade-connectivity-w736omum/fixtures.sha256) and
[canonical RTL hashes](../../target/spade-connectivity-w736omum/rtl.sha256).

- **65,537** packed comparisons pass against native RTL and independent expectations,
  including exhaustive 12-bit data / 4-bit salt combinations, sibling-word forwarding,
  both indexed directions, explicit truncated widths in compound expressions, a
  60-bit packed boundary and single-word vectors.
- **131,073** storage comparisons pass before and after writes, including initial
  unknown storage, holds and asynchronous reads. Indexed slices follow an existing
  dynamic array-word read; runtime starts on flattened packed values remain rejected.
- Both authored fixtures pass warning-fatal Verilator lint. Untouched Spade output
  passes Icarus co-simulation and warning-fatal Yosys synthesis/`check -assert`.
  Yosys-regenerated bit-split netlists pass Verilator `-Wall`; no raw generated HDL
  is edited or its diagnostics suppressed.
- Eight exact CLI rejection cases and all five canonical first-blocker probes pass
  without partial output. A wrong indexed offset is mutated in source, retranslated
  and recompiled; the bench rejects it at comparison 17. The logged `FATAL` is expected
  mutation evidence, not a failed acceptance run.
- All **six** public-entry OCaml suites pass `dune runtest --force ./transpiler` in
  `target/dune-spade-connectivity`. Scoped Python compilation, Ruff formatting/lint
  and strict mypy (`--explicit-package-bases`) pass.
- Three existing leaves regenerate byte-identically. Fresh regressions pass the
  [**5,513-check packed-view gate**](../../target/spade-connectivity-packed-views.log),
  [**1,025 comparisons per generate branch**](../../target/spade-connectivity-generate.log),
  [**4,096-case ALU gate**](../../target/spade-connectivity-alu.log), and
  [**21 seeded memory runs / 330,000 random cycles**](../../target/spade-connectivity-memory.log)
  plus directed checks. The leaf runners use the existing xtask binary, not Rust changes.

That packed-connectivity increment did **not** establish full nibble/CPU/brick
translation or equivalence. Controls and input data in those fixtures are known-valued;
initial unknown storage does not establish general X/Z control or one-bit Z equivalence.
The following increment resolves packed storage word drivers, child-output word
connections, contextual expression fills, parameterized sequential hierarchy, bounded
generate loops and whole-value combinational processes. Partial/nested writes and
dynamic indexed starts remain gaps.

### Full canonical nibble and instruction-memory hierarchy (2026-12-15)

This earlier stage introduced whole-value blocking `always_comb` processes with nested
`if` and ordinary constant-label `case`, preserving source order and definite assignment.
At that stage partial writes and procedural loops still rejected; the CPU layer below
adds their checked constant subset. Read-before-assignment, latch paths, repeated
labels/defaults, array procedural targets, local declarations and tasks still reject.
Width, driver and combinational-cycle checks apply across processes.

Bounded generate loops expand into lexical iteration scopes (constant nonnegative
bounds, `<`, unit increment, at most 1024 iterations). Fully continuously driven internal
two-dimensional packed arrays retain Spade array representation. Child output words are
checked for bounds, widths, overlap and completeness. Named constant parameter overrides
create cached hygienic entities; sequential clocks propagate transitively. Recursion,
clock-as-data, duplicate/unknown parameters or port connections, negative/out-of-range
captured integers and signed packed constants reject explicitly. Specializations are
appended to the first emitted file; all emitted files must be compiled.

Packed ports/wires, concatenation, replication and whole packed views now accept up to
**4096 bits**, including higher packed rank on ports/wires. Contextual fills avoid host
integer overflow. Unsigned runtime size casts narrow or zero-extend explicitly. Sized
numeric literals and constant casts remain limited to 60 bits; this is not arbitrary
precision constant evaluation.

The public [canonical gate](../../spade/test/README.md#full-canonical-nibble-and-instruction-memory)
passes with real Spade 0.21.0 (pinned `423b451b`), Icarus 13.0, Yosys 0.66 and Verilator
5.054. No container/image build was needed for this increment. Fresh final-tree logs:

| Gate | Measured result | Log under `target/` |
| --- | --- | --- |
| OCaml public API | All seven suites | `spade-ocaml-final.log` |
| Full canonical nibble | 16,438 comparisons for each of four parameter combinations, 65,752 total | `spade-canonical-final.log` |
| Full canonical instruction memory | 30,454 comparisons, including 10,000 random cycles | `spade-canonical-final.log` |
| Wide/process layer | 2,048 comparisons, real 4096-bit output | `spade-canonical-final.log` |
| Packed connectivity/storage | 65,537 / 131,073 comparisons | `spade-connectivity-final.log` |
| Packed views | 5,513 comparisons and byte-identical leaf regeneration | `spade-packed-views-final.log` |
| Conditional generates | 1,025 comparisons per branch | `spade-generate-final.log` |
| Prefix-output ALU | 4,096 exhaustive cases | `spade-alu-final.log` |
| Leaf memories | 21 seeds/configurations, 330,000 random cycles plus directed checks | `spade-memory-final.log` |

Nibble and instruction-memory comparisons use both native canonical RTL and independent
public-interface scoreboards. The nibble is instantiated through a parameterized sequential
parent; its authored RTL is unchanged. Tests cover pipeline old-state writeback, forwarding
priority, register/Q state, ALU/source/writeback cases, resets, run stalls and shift links.
Memory checks cover all eight banks, initial unknown words, known-address X writes,
asynchronous cross-bank reads, holds and same-address writes. A wrong nibble default source
is retranslated and recompiled; the gate catches it at comparison 121. Existing packed,
generate and indexed-offset mutations are also still detected.

Every new baseline passes warning-fatal authored-design Verilator lint, raw untouched
Spade-output Icarus co-simulation, Yosys synthesis/`check -assert`, and Verilator `-Wall`
on **Yosys-regenerated flattened bit-split netlists**. Only that lint netlist uses
`rmports; clean -purge` to remove unused public inputs from disabled parameter branches;
raw simulated HDL/interfaces are unchanged. Python compilation, Ruff format/lint and
strict mypy also pass. RTL manifests live in each gate's retained scratch directory;
`target/spade-hierarchy-sources.sha256` records final owned-source hashes.

These are full nibble and full instruction-memory tests, **not CPU/brick equivalence**.
Controls/indices stay known. Mux-based `always_comb`/`case` lowering does not establish
SystemVerilog unknown-control, case-selector X/Z, or general single-bit Z equivalence.

### Full CPU lowering and current evidence

The CPU layer now includes unsigned, equal-width runtime arithmetic and relations,
exact-width unsigned dynamic bit reads, constant procedural partial writes, bounded nested
procedural loops, constant net/child part-select connections and recursive output-sensitive
hierarchy dependencies. Arithmetic truncates Spade's extra result bit explicitly. A
widening arithmetic cast still rejects because its SystemVerilog context sizing is not
implemented. The signed-constant capture and nested signed-widening regressions remain
in the full OCaml suite.

Combinational partial updates require a preceding whole assignment and preserve source
order. Each partial update has a shared temporary rather than exponentially duplicating
its previous expression. Driver coverage, overlapping slices and true combinational
cycles remain errors. Child outputs are not unconditional dependency roots: dependencies
come from the recursively checked child IR, with only register state breaking feedback.
Spade forward declarations retain actual instantiated hierarchy and state; forward aliases
are not removed before their earlier readers can resolve them.

`spade/test/check_cpu.py` passes all **2, 3 and 8 nibble** cases using unchanged canonical
RTL and parameterized parents: **42,246 public-port comparisons**, **288 independent
ADD/SUB/XOR programs**, memory request/response stalls, pin WAIT/jump, delay, output,
trap metadata and a rejected PC-increment mutation. Every width passed authored-design
Verilator lint, real Spade compilation, raw-output Icarus simulation, warning-fatal Yosys
synthesis/`check -assert`, and lint of a regenerated flattened bit-split netlist. Flattening
is only for the lint artifact, not the translated or simulated design. The runner keeps
a 3 GiB memory cap and uses a 64 MiB compiler stack.

Current artifacts: [`spade-cpu-9ox0hamt`](../../target/spade-cpu-9ox0hamt/), with commands
and results in [`spade-ws2-cpu-final.log`](../../target/spade-ws2-cpu-final.log).
The retained gates also pass: [`canonical`](../../target/spade-ws2-canonical.log),
[`generate`](../../target/spade-ws2-generate.log), and
[`packed connectivity`](../../target/spade-ws2-connectivity.log). The latter confirms
byte-identical regeneration of all three checked-in leaves. The OCaml `dune runtest`
suite includes the new public-API CPU-layer regression.

Control/architectural outputs are compared every cycle, memory data only for valid requests,
trap metadata only for a trap, and link vectors only when the native vector is known.
Invalid pipeline values, uninitialized views, arbitrary unknown controls, and one-bit Z
are not claimed equivalent. This gate is a full single-core test, not a U-cascade/shared-fetch
or full-brick equivalence claim.

### Signed dynamic-index review fix (2026-12-16)

A matching index width did not establish signedness. The public repro
`module repro(input logic c,input logic[7:0]a,output logic q); assign q=a[c?3'(7):3'(0)]; endmodule`
selects signed index `-1` when `c=1`: native simulation returns **X**, not `a[7]`.
Both packed-bit and storage-array reads now reject signed dynamic indices with
`module repro: signed dynamic index of a is not supported` (or `bits` for the array).
The guard is conservative: no dynamic signed-range proof is attempted, including for
apparently nonnegative branches. Checked constant indices, signed constant capture and
nested signed-widening guards are unchanged.

`test/test_spade_cpu.ml` exercises the public `Transpiler.to_spade` entry point with
seven signed forms on both packed vectors and clocked storage arrays: the exact repro,
nested conditional, unary complement, same-width/narrowing casts, bitwise expression,
and a nonnegative-but-unproven conditional. Four unsigned forms on both storage kinds
remain accepted, including a mixed signed/unsigned conditional whose result is unsigned.
A separate native/real-Spade check confirms the exact repro produces X and all **512**
known input combinations of the four supported forms pass **2,048** output comparisons.

All gates were rerun with the fixed CLI, sequentially under the 3 GiB cap. Logs and
fresh source/tool manifests are in [`spade-index-review-20261216`](../../target/spade-index-review-20261216/).

| Check | Fresh result | Log in that directory |
| --- | --- | --- |
| `dune runtest --force -j 1 ./transpiler` | All eight public-entry suites pass, including prior signed-capture/widening tests | `dune-runtest.log` |
| `check_cpu.py` | 42,246 comparisons; 288 arithmetic programs; PC mutation rejected | `cpu.log` |
| `check_canonical.py` | 65,752 nibble, 30,454 instruction-memory, 2,048 wide/process comparisons; mutation rejected | `canonical.log` |
| `check_generate.py` | 1,025 comparisons per branch; mutation rejected | `generate.log` |
| `check_packed_connectivity.py` | 65,537 packed and 131,073 storage comparisons; mutation rejected; leaves regenerate identically | `packed-connectivity.log` |
| `check_packed_views.py` | 5,513 checks; reversed-word mutation rejected; leaves regenerate identically | `packed-views.log` |
| Exact CLI rejection and unsigned native/Spade check | Signed repro rejected without output; unsigned forms agree | `index-cli.log` |
| Full OCaml tests with `BISECT_ENABLE=yes` | All tests pass in a fresh build directory | `coverage-tests.log` |
| Existing OCaml coverage gate | 1,885/1,885 points, 24 files; 25 HTML reports have no zero-count points | `coverage-check.log` |

Coverage uses the existing `src/`, `bin/`, `hardcaml/src/` and `hardcaml/bin/` scope,
excluding `hardcaml/src/ports.ml`. **The transpiler is not instrumented by that gate**;
its public regressions pass, but these counts are not a transpiler-coverage claim.
The cleanup-free coverage run uses a fresh `coverage/` build directory and the same
summary/HTML assertions as `coverage-ocaml`; no existing build was cleaned. No Rust
rerun, canonical RTL edits, SRAM stand-in or brick/cascade equivalence claim accompanies
this review fix. The known-control and four-state limitations above still apply.

### Current first lowering blockers

This retained pre-binding snapshot is superseded by the production brick section below.
The ordinary CLI without `--ihp-sram` still fails closed on the missing external macro.

`check_generate.py` and `check_packed_connectivity.py` now require four successful canonical
translations. CPU probes use dependency-only source sets. Rejected translations require
exit 1, exact stderr, empty stdout and no partially emitted files.

| Target | Pre-binding result |
| --- | --- |
| `pe_nibble` | Full translation, compilation and public-port co-simulation pass |
| `pe_instruction_memory` | Eight-bank translation, compilation and co-simulation pass |
| `protocol_emulator` | Full 2-, 3-, 8-nibble compile/co-simulation pass |
| `pe_cpu32` | Parameterized wrapper translation passes; 32-bit core co-simulation passes |
| `br_brick` | `module br_brick: module RM_IHPSG13_1P_64x16_c2 is not in the sources` |

At that checkpoint no external SRAM binding was provided. The macro's active-high
enable/read/write, write-through, output-hold, unknown-initial-memory and mandatory
`A_DLY=1` contract required an explicit functional model, not a dummy zero memory.
The earlier unchanged-source probes reported:

- `br_cpu_sram_client` and `br_efpga_client`: `typedef state_t is not supported yet`.
- `br_sram_arbiter`: `candidate is not a constant` (dynamic procedural bit writes and
  dynamic packed-word selection are needed).
- `br_efpga`: `this expression is not a constant integer`.

Exact probe output is retained in
[`diagnostics.txt`](../../target/spade-ws2-brick-probes/diagnostics.txt).
The production-brick increment below implements enum constants, sequential cases,
packed partial writes, signed eTPU arithmetic and explicit macro integration. Dynamic
indexed part-select starts, selects after a part select and continuous unpacked array
writes remain unsupported. Active initial fatal/elaboration tasks still reject; unknown
initial forms fail parsing even in inactive branches.

### Production Spade brick and coordinated cascade (2026-12-16)

The public `spade/test/check_brick.py` gate uses `spade --ihp-sram` to translate the
actual `br_brick` dependency closure. The binding models the 64×16 macro's functional
contract, including unknown initial memory/output, enabled writes, REN-controlled
read/write-through and output hold. Every instantiated `A_DLY` must be constant one;
ordinary lowering without the opt-in still rejects the missing macro. Binding filenames
are hygienic when an authored input is itself named `ihp_sram_binding`.

The closure retains the real CPU, enum/sequential-case clients, dynamic arbiter,
serial eFPGA, eTPU port and signed MAC. Lowering preserves old-state nonblocking RHS
reads, source-order partial-write priority, disjoint-bit ownership across processes,
current-environment dynamic blocking indices, checked packed order/width and
output-sensitive hierarchical scheduling. It does not flatten away brick state.
Local unsigned enums are checked for duplicate values/overflow. Explicit runtime
signed extension and truncated equal-width products implement the production eTPU;
inherited signed constant/conditional widening and signed dynamic indices still reject.

The integration bench reuses the unchanged canonical directed stimulus and the existing
Hardcaml seeds 1, 7, 42 and 99, with native and raw generated instances driven together.
It compares each public output whose native vector is known, retains original assertions,
and replays the same trace in the independent Hardcaml model. The separate macro bench
checks unknown initial state explicitly. Three native-reference mutations (CPU store,
serial-fabric store and eTPU stream count) must produce public divergence.

The final public run passed with the following measured scope:

| Gate | Measured result |
| --- | --- |
| Directed production brick | 493 cycles, 9,324 public-output comparisons |
| Four production-brick seeds | 2,434 cycles and 48,144 comparisons each; seeds 1, 7, 42, 99 |
| Combined single-brick traces | 10,229 cycles, 201,900 comparisons; all five independent Hardcaml replays pass |
| Functional SRAM contract | 1,090 native/independent comparisons, including initial unknown memory/output |
| Signed production eTPU | 256 jobs, 4,353 native comparisons, 512 independent ReLU results |
| Mutation sensitivity | CPU-store, serial-fabric-store and eTPU-count mutations all rejected |
| Actual coordinated two-brick chain | 921,720 known public-output comparisons; original directed assertions pass |
| Hierarchy/driver checks | Warning-fatal Yosys `hierarchy -check` and `check -assert`; exactly one SRAM and real client set per brick, two in the chain |

`final/results.json` records exact commands, working directories, elapsed times and
zero exit codes for all 14 final driver steps. This includes all **11 transpiler suites**
(the ten existing suites plus the brick suite), Ruff formatting/lint and strict mypy
on all eight scoped Python files, plus fresh CPU, canonical, conditional-generate,
packed-connectivity and packed-view gates. The final CPU gate checks 42,246 public
outputs; canonical gates check 65,752 nibble, 30,454 instruction-memory and 2,048
wide-value cases; packed gates check 65,537 connectivity, 131,073 storage and 5,513
view cases; conditional generates check 2,050 cases. Their rejection probes,
mutations and synthesis/lint checks also pass.

The final driver verifies stable source/tool hashes and byte-identical regeneration
of all **19** production Spade files, including the SRAM-binding filename-collision
CLI/real-compiler regression. Exact generated/raw-HDL hashes, canonical inputs,
bench inputs and owned-source manifests are retained with the results. No raw
Spade-generated HDL is modified for simulation.

The supplemental full OCaml run retains **1,885/1,885** covered points in 24
model/Hardcaml source files, all 25 summary rows at 100.00%, and all 25 HTML reports
without zero-count points. This is the existing model/Hardcaml coverage scope,
**not transpiler instrumentation**. No OCaml code changed after that run. Real Veryl
format-twice, format-check, check and build also pass on 18 emitted fixture modules,
including CDC/localparam cast ordering and defaulted child inputs.

Artifacts and exact command logs are under `target/spade-brick-final-20261216/`:
`final/` is authoritative for the final public gates, `supplement/` for full OCaml
coverage, and `logs/veryl-*.log` plus `veryl-fixtures/` for real Veryl checks. Earlier
aggregate-driver failures are retained, not presented as passing runs.
Resource-bound detached containers use one CPU and 3 GiB, no network or lifetime timeout;
Spade gets a 64-MiB stack. Raw generated Verilog is never patched. Scratch native copies
rename modules and use the identical command-file timescale instead of mixed explicit
and default time units. The pre-binding probe errors above are retained historical
results, not current supported-layer limits.

Remaining unsupported semantics include general signed arithmetic/relations, signed
public ports, context-dependent arithmetic widening, signed runtime indices without a
range proof, runtime indexed part-select starts, selections after part selects,
continuous unpacked-array writes, multiple clocks/CDC and active initialization/tasks.
Known-control integration traces do not establish general X/Z-control or single-bit Z
equivalence. The functional SRAM binding is not a timing/analog macro proof; co-simulation
does not establish physical closure or arbitrary-topology U-cascade equivalence.

### Bounded topology and four-state follow-up (2026-12-19)

The coordinated two-brick result above remains historical evidence with its original
**921,720** comparisons. A separate public matrix runner subsequently specialized only
the chain's `BRICKS` default and reused the hash-pinned public cascade stimulus. The
fresh artifact is [`spade-topology-fz6efxah`](../../target/spade-topology-fz6efxah/):

| Chain | Aggregate known public-output comparisons | Hierarchy result |
| ---: | ---: | --- |
| 1 brick | 705,390 | One SRAM and all real brick clients |
| 2 bricks | 1,135,950 | Two SRAMs and all real brick clients |
| 3 bricks | 1,566,510 | Three SRAMs and all real brick clients |

Every bench reached standalone `PASS`, and warning-fatal Yosys hierarchy/driver checks
passed at every width. These are aggregate counts for bounded linear-chain traces, not
per-port coverage proofs or arbitrary-topology equivalence. Custom widths are only
positive-count smoke checks. The runner rejects missing, zero, duplicate, malformed and
aggregate-drifted default counts; source, generated-bench and executable hashes are
retained. Public wrapper regressions cover caller-relative tool paths.

The separate fresh four-state artifact is
[`spade-four-state-84fp9c4q`](../../target/spade-four-state-84fp9c4q/). All **128**
fully known control cases match native RTL. The other **896** binary-data cases
characterize not-fully-known controls/selects: combinational procedural `if` has **384**
mismatches and procedural `case` has **576**. This fixture observes zero ternary and
zero direct-single-bit mismatches, which is not a general four-state proof. Sequential
control flow is not characterized. Native/generated Yosys checks and generated-netlist
Verilator lint pass; `sources.sha256`, `tools.sha256` and the available Spade package
metadata record provenance.

## Arty target-brick synthesis and hardware: retained evidence only

The earlier `cargo xtask fpga-synth` run **failed before synthesis** because Verilator
5.032 did not recognize `PROCASSINIT` controls in the then-current FPGA sources. That
historical failure does not establish the current FPGA state; those files were not
modified or freshly validated here.

The earlier detached `models-hdl-arty-synthesis-20261214` job independently ran both
unchanged Yosys scripts against the exact `SOURCES` list from `crates/xtask/src/fpga.rs`:

```text
synth_xilinx -family xc7 -top arty_a7_top; check -assert; tee -o utilization_plain.txt stat
synth_xilinx -family xc7 -nocarry -top arty_a7_top; splitnets -driver; clean -purge; setundef -zero -params; check -assert; write_verilog -noattr arty_a7_top.v; tee -o utilization.txt stat
```

Both passed with `yosys -q -e '.*' -p SCRIPT SOURCES...`, including `check -assert`.
These are historical whole-`arty_a7_top` mapping results, not fresh synthesis results for
the prefix/grid edits above:

| Mapped primitive count | Plain | `-nocarry` + cleanup |
| --- | ---: | ---: |
| Total cells | 13,226 | 12,481 |
| LUT1 through LUT6, summed | 5,324 | 4,985 |
| FDRE + FDSE | 4,459 | 4,459 |
| DSP48E1 | 4 | 4 |
| CARRY4 | 201 | 0 |
| RAM64X1S | 16 | 16 |

They do not establish placed-and-routed timing or hardware behavior. The earlier environment
inspection found no Vivado installation and no Arty/Digilent/FTDI USB device or serial port.
No fresh board enumeration was performed here. The target is `xc7a35ticsg324-1L` at 100 MHz;
Vivado implementation/timing, a bitstream and attached-board validation remain external gates.
Do not infer them from Yosys primitive counts or infer Spade CPU support from leaf tests.

## Inspecting retained jobs

```sh
docker inspect models-hdl-generator-20261214 \
  --format '{{.State.Status}} exit={{.State.ExitCode}}'
# This container stays alive after the detached commands finish; read their markers.
docker exec models-hdl-generator-20261214 cat /work/logs/isolated-public.done
docker exec models-hdl-generator-20261214 cat /work/logs/isolated-public-complete.done
docker exec models-hdl-generator-20261214 cat /work/logs/canonical-generation.done
docker exec models-hdl-generator-20261214 cat /work/logs/canonical-hardware.done
docker exec models-hdl-generator-20261214 cat /work/logs/canonical-workspace-tests.done
docker exec models-hdl-generator-20261214 cat /work/logs/accepted-public-validation.done
docker exec models-hdl-generator-20261214 cat /work/logs/final-grid-validation.done
docker exec models-hdl-generator-20261214 cat /work/logs/accepted-authored-grid-validation.done
docker exec models-hdl-generator-20261214 cat /work/logs/final-sv-fast.done
docker exec models-hdl-generator-20261214 cat /work/logs/final-sv-full.done
# Completed containers retain their files; docker exec requires a running container.
# Retain temporary logs outside the source tree:
docker cp models-hdl-generator-20261214:/work/logs target/models-hdl-logs
```

`canonical-generation.done` records generation, the two formatting passes, format checking,
Veryl checking and building. `canonical-hardware.done` records the formatted grid's compile
and simulation and formatted-brick synthesis. The final public command statuses are in
`isolated-public.done`; the separate `isolated-public-complete.done` is written only after
restoring the intentionally mutated private source and completing the last public run.
Nonzero stale-source/format probes in the first marker are expected rejection checks,
not passing invocations. `canonical-workspace-tests.done` records exit **101**: the optional
full-workspace run built its pinned Verilator, but all six `hw_marlin` eTPU tests failed to load
the generated model with `Dynamic loading not supported` under the musl target. This is not a
passing workspace result; the native GNU-target check is separate.

The retained container's `final-supplement-validation.done` records all 12 warning-fatal
CPU/eTPU lint/synthesis results. Both `final-sv-fast.done` and `final-sv-full.done` are zero;
these jobs have finished, not merely started. `accepted-source-consistency.log` compares
the final source snapshot and all 25 generated outputs with the checkout. The `accepted-*`
logs retain the pre-format public and brick reruns; the final post-format results are in
`isolated-*`. Earlier `final-*` public/brick failures are explained above, not discarded. A private `grid-progress` probe stopped at 1,000 cycles
and is explicitly diagnostic-only; it does not replace the unmodified grid bench.

Earlier `models-hdl-prefix-probe2-20261214` and
`models-hdl-procedural-probe2-20261214` record the unsuccessful vector-stage experiment
and the successful ordered-prefix experiment. Old flat/grid-v2 supplements retain
pre-bridge warnings and missing-label failures. None is substituted for the final
source-snapshot regressions.

Containers/logs are local evidence, not committed reproducibility artifacts. Commands,
coverage limits, tool versions and explicit remaining gates are the durable record.

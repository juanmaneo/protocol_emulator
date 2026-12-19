# Spade co-simulation

These checks compare supported leaves, full nibble/instruction-memory hierarchies,
CPUs and the explicit-SRAM production brick with authored SystemVerilog. Each gate
has a separate proof scope. Follow the [coding rules](../../coding_rules/README.md).

## Prefix-output ALU

The current ALU exports `(f, group_g, group_p, zero_by_cin, zero_sel_out)`, not `(f, cout)`.
`zero_by_cin[0]` predicts a zero result with carry-in 0; bit 1 predicts carry-in 1.
Both bits are independent of actual `cin`, and logic operations return the same zero
predicate in both bits. `zero_sel_out` is `r[3] | s_eff[3]`, the carry out of a slice whose
sum is zero. `pe_nibble` selects the pair with `zero_sel_in`, the `zero_sel_out` of the
nibble below (the real carry-in for the bottom nibble), not with its `carry_in`. The AND of
all nibble zeros is still the exact zero of the whole sum, without changing result data,
prefix terms, state or latency. Mapping must still verify the carry-independent cones under
`deferred_flatten`; this interface alone is not evidence of a timing gain.

`tb_alu_prefix.sv` checks all **4,096 binary** function/operand/carry combinations against
independent arithmetic/logic expectations, checking native RTL even without Spade. Each
combination checks `f`, both prefix terms, **both** zero candidates (not only the selected
one), selected zero, `zero_sel_out` (and that it equals the carry out whenever the
arithmetic sum is zero), and carry reconstructed as `group_g | (group_p & cin)`. The Spade
tuple is nine packed bits: `{f[3:0], group_g, group_p, zero_by_cin[1:0], zero_sel_out}`.
Thus `f` occupies bits 8:5, group generate/propagate bits 4/3, the candidates bits 2:1 and
the zero select bit 0.

This preserves the **binary** zero function, not arbitrary legacy four-state truth.
For example, ADD with `r=0`, `s=1`, `cin=X` gives old `f=00XX` and zero `X`, whereas both
precomputed zero candidates are 0 and their selection gives 0. No old X/Z-propagation
equivalence is claimed. Alternate HDL must match the new canonical behavior within its
stated validation scope; the binary exhaustive bench does not establish X/Z equivalence.

With Spade 0.21, Icarus, Rust and OCaml/Dune installed, the public runner regenerates the
ALU and executes this bench:

```sh
scripts/test_spade_alu.sh
# Equivalent:
cargo xtask test-spade-alu
```

To compile the already-generated leaf directly, run in a disposable copy:

```sh
mkdir -p target/spade-prefix
spade -o target/spade-prefix/pe_alu_slice.v spade/src/pe_alu_slice.spade
sed 's/module pe_alu_slice (/module sv_pe_alu_slice (/' \
  systemverilog/rtl/pe_alu_slice.sv > target/spade-prefix/pe_alu_slice_original.sv
iverilog -g2012 -s tb_alu_prefix -o target/spade-prefix/alu.vvp \
  systemverilog/tools/timeunit.sv systemverilog/rtl/pe_pkg.sv \
  target/spade-prefix/pe_alu_slice_original.sv target/spade-prefix/pe_alu_slice.v \
  spade/test/tb_alu_prefix.sv
vvp target/spade-prefix/alu.vvp
```

The run must exit zero, print standalone `PASS`, and contain no warnings/errors. Generate
Spade from production RTL, never by hand-editing its output: build the
[transpiler](../../ocaml/transpiler/README.md) and pass `pe_pkg.sv` and `pe_alu_slice.sv`
to its `spade` command. Regenerate after an ALU API change before using the Spade runner.

For a bounded native-only check before regeneration, reuse the renamed native source above:

```sh
iverilog -g2012 -Wall -c systemverilog/tools/timescale.f -s tb_alu_prefix \
  -Ptb_alu_prefix.CHECK_SPADE=0 -o target/spade-prefix/native.vvp \
  systemverilog/rtl/pe_pkg.sv target/spade-prefix/pe_alu_slice_original.sv \
  spade/test/tb_alu_prefix.sv
vvp -N target/spade-prefix/native.vvp
```

`CHECK_SPADE` defaults to 1. Setting it to 0 removes only the generated-Spade instance
and its checks; every native independent expectation, both candidates, selected zero and
carry check remains active. It does not report a Spade pass. A scratch mutation that flips
either zero-candidate bit must fail the independent native candidate assertion.

`tb_alu.sv` is a symlink into `systemverilog/testbench/spade/`. That shared entrypoint now
instantiates `tb_alu_prefix.sv`, so the public runner exercises the same exhaustive checks
rather than an obsolete `cout` interface. The ALU and memory shell wrappers dispatch to
their matching xtask commands.

## Leaf memories

With Spade 0.21, Icarus (`iverilog`, `vvp`), Rust and OCaml/Dune installed:

```sh
cargo xtask test-spade-memory
```

Set `SPADE` to select a different compiler executable. The command regenerates
`spade/src/br_sram.spade` and `spade/src/pe_instruction_memory_bank.spade` from
`systemverilog/rtl/`; edit the SystemVerilog rather than generated files. It uses private
scratch beneath `target/tmp/` for compiler and simulation artifacts.

- **SRAM** (`tb_sram.sv`): random reads/writes, reset values, disabled writes, output hold
  and write-through.
- **Instruction bank** (`tb_instruction_memory_bank.sv`): random accesses, unwritten words,
  same-address read/write and asynchronous address changes.

The measured suite passes **21 seeded runs, 330,000 random cycles**, plus directed checks.
Sizes are varied by changing parameter defaults in private RTL copies. Every simulation
must exit cleanly and print its `PASS:` line; the suite ends with `PASS: Spade memory suite`.

## Packed nibble views

`check_packed_views.py` exercises the packed-view lowering through the public transpiler
CLI. It does **not** translate the full nibble. The gate extracts the register/view
declarations and four shift-wire initializers from canonical `pe_nibble.sv`, adds a
bounded word-write process in scratch, and translates that projection. The unchanged
real nibble is also simulated: writes traverse its two writeback stages and its public
`reg_view` is compared without hierarchical access or production test hooks.

With Spade 0.21, Icarus, Verilator, Yosys and OCaml/Dune installed, run from the repository
root (no Rust build or additional Python packages are required):

```sh
(cd ocaml && dune build --build-dir "$PWD/../target/dune-packed" ./transpiler)
python3 spade/test/check_packed_views.py \
  --transpiler target/dune-packed/default/transpiler/bin/main.exe
```

Use `--spade PATH` to choose the compiler. By default each run retains its artifacts in
a new `target/spade-packed-*` directory; `--work PATH` selects a new explicit directory.
The gate requires:

- All three existing leaves to regenerate byte-identically, and the full canonical
  nibble to translate successfully (full co-simulation is a separate gate below).
- **5,513** comparisons covering 4,096 known-valued shift/link combinations, 256 X/Z
  data cases, and 384 writes checked against the real nibble. Packed ports, nested word
  slices, asynchronous reads, initial unknown storage, holds, and the 60-bit boundary
  have native RTL and independent flattened expectations. The compiled fixture also
  covers selected slices in concatenations, equality comparisons and replications,
  plus explicit one-bit vectors and scalar/vector array words.
- Six invalid scalar-select cases must fail precisely through the public CLI and
  also fail native Icarus elaboration. Explicit `[0:0]` vectors remain selectable.
- The original Spade-generated SystemVerilog to compile and simulate without Icarus
  diagnostics, and to pass warning-fatal Yosys synthesis and `check -assert`.
- The Yosys-regenerated, bit-split netlists to pass warning-fatal Verilator `-Wall` lint.
  Synthesis removes Spade's unused debug aliases; `splitnets -ports` exposes bit-level
  dependencies rather than false packed-output feedback paths. Generated HDL is never
  hand-edited and no diagnostic is suppressed. This is a netlist lint gate, not a claim
  that raw Spade output is warning-free under Verilator.
- A source-level reversed-register-order mutation, retranslated and recompiled, to fail
  the independent word-order assertion.

`spade_packed_ports.sv`, `spade_packed_rank.sv` and `tb_spade_packed_views.sv` are the
authored fixtures and bench.
Only the native projection uses a word alias before a variable-indexed packed-word
slice, which Icarus cannot elaborate directly; the translated input retains the nested
select. Controls and indices stay known-valued. X/Z data checks do not establish unknown
control/address behavior or preservation of one-bit Z through Boolean operations.

## Constant packed connectivity

`check_packed_connectivity.py` translates the authored
`spade_packed_connectivity.sv` and `spade_indexed_storage.sv` fixtures through the
public CLI, then compiles the untouched generated sources with real Spade:

```sh
(cd ocaml && dune build --build-dir "$PWD/../target/dune-packed" ./transpiler)
PYTHONPYCACHEPREFIX=target/pycache python3 spade/test/check_packed_connectivity.py \
  --transpiler target/dune-packed/default/transpiler/bin/main.exe \
  --spade /path/to/spade
```

The gate retains artifacts and input hashes under `target/spade-connectivity-*`.
It requires:

- **65,537 packed comparisons** (all 65,536 12-bit-data/4-bit-salt combinations
  plus the initial value) against both native RTL and independent bit arithmetic.
  Cases cover constant outer-word writes, forward dependencies between words,
  whole-value ordering, both constant indexed-select directions, nested slices,
  typed concat/comparison/replication operands, a 60-bit boundary, standalone
  target-sized fills and explicit single-word packed vectors.
- **131,073 indexed-storage comparisons** before/after writes, including initially
  unknown words, disabled writes and asynchronous reads. Constant indexed slices
  follow the existing dynamic storage-array word read; this does not enable runtime
  indexed starts on flattened integers.
- Eight exact public-CLI rejection diagnostics with no partially emitted files,
  four successful canonical translations, one default-mode missing-SRAM rejection probe, and
  byte-identical regeneration of the three existing leaves. The separate OCaml public-API suite covers additional invalid
  widths/bounds, scalar rank, overlapping/missing drivers, name collisions and
  unsupported write shapes.
- Warning-fatal Verilator lint of authored fixtures, Icarus co-simulation of raw
  Spade output, Yosys synthesis/`check -assert`, and Verilator `-Wall` lint of
  Yosys-regenerated bit-split netlists. Raw generated HDL is not hand-edited.
- A wrong indexed offset, mutated in the source and retranslated/recompiled,
  must fail the comparison bench.

This is a packed-connectivity/storage fixture gate, **not full nibble, CPU,
instruction-memory hierarchy or brick equivalence**. Controls and input data are
known-valued; no broader unknown-control or one-bit Z behavior is established.
This gate does not cover part-select/nested writes; runtime indexed part-select
starts remain unsupported. Bounded generate loops, continuously driven packed storage words, child-output word connections
and parameterized sequential hierarchy are covered by the canonical gate below.

## Conditional generates

Build the transpiler as above, then run the public-CLI gate with Spade, Icarus,
Yosys and Verilator installed:

```sh
python3 spade/test/check_generate.py \
  --transpiler target/dune-packed/default/transpiler/bin/main.exe \
  --spade /path/to/spade
```

The gate retains artifacts and hashes of its RTL inputs under `target/spade-generate-*`.
It translates private copies of `spade_generate.sv` with each parameter default,
compiles them using Spade, and compares each result with native SystemVerilog and an
independent expectation for 1,025 cycles. It covers nested and sibling scopes, local
and parent shadowing, reset, enable holds and old-state sequential reads. Narrow
`VARHIDDEN` suppressions in the authored fixture allow deliberate shadowing; other
Verilator warnings remain fatal. Yosys checks the emitted Verilog, and Verilator checks
its Yosys-regenerated bit-split netlist. The gate also checks eight exact CLI rejection
diagnostics with no emitted files, four successful canonical translations and one
default-mode missing-SRAM rejection probe. CPU probes use dependency-only source closures.
A wrong selected-branch expression is retranslated and recompiled; the comparison
must reject that mutation rather than report a false pass.
Controls and data in this fixture are known-valued; this is not a full CPU simulation.

## Full canonical nibble and instruction memory

```sh
PYTHONPYCACHEPREFIX=target/pycache python3 spade/test/check_canonical.py \
  --transpiler target/dune-spade-hierarchy/default/transpiler/bin/main.exe \
  --spade /path/to/spade
```

`check_canonical.py` translates the unchanged canonical RTL and its dependencies,
compiles all emitted entities with real Spade, and runs:

- **Full nibble:** 16,438 before/after-edge comparisons for each of all four
  `HAS_IMM`/`HAS_OPC` combinations (**65,752 total**). A parent copies the canonical
  public interface and instantiates the real nibble with parameter overrides; there
  is no flattened or hand-reimplemented DUT. The native RTL and independent scoreboard
  cover ALU/source/writeback/Q cases including defaults, public register views,
  forwarding priority, pipeline old-state values, resets, run stalls and shift links.
  Controls are known; there are no hierarchical test hooks. A wrong default source
  expression is retranslated/recompiled and must fail the scoreboard.
- **Full instruction memory:** **30,454 comparisons**, including 10,000 random
  cycles, against native eight-bank RTL and an independent 64-word scoreboard.
  Checks include bank boundaries, initial unknown words, known-address X data writes,
  write-enable holds, same-address writes and asynchronous cross-bank reads.
- **Wide-value layer:** `wide_values.sv` and `tb_spade_wide_values.sv` provide
  **2,048 comparisons** against native RTL and independent expectations. They exercise
  128-bit source-order `always_comb`/`case`, contextual fills, concat/replication,
  reductions/comparisons, three packed dimensions, narrowing/zero-extending size casts,
  and an actual **4096-bit** packed output. Sized numeric literals remain limited to
  60 bits; this gate does not claim arbitrary-width constant arithmetic.

Every baseline requires warning-fatal authored-design Verilator lint, Icarus compilation
and simulation of **raw untouched Spade output**, Yosys synthesis and `check -assert`,
and Verilator `-Wall` lint of a **Yosys-regenerated flattened, bit-split netlist**.
For this lint-only netlist, `rmports; clean -purge` removes public inputs made unused
by disabled parameters; no warning is suppressed and the raw simulated interface is
unchanged. Generated files, native renamed copies and RTL hashes stay under a new
`target/spade-canonical-*` directory. All tools run locally; no image build is needed.

## Full canonical CPU

```sh
PYTHONPYCACHEPREFIX=target/pycache python3 spade/test/check_cpu.py \
  --transpiler target/dune-spade-hierarchy/default/transpiler/bin/main.exe \
  --spade target/spade-lowering-tools/install/bin/spade
```

The runner specializes only a parent wrapper's `SLICES` parameter, translates the
unchanged core, nibbles and all eight instruction banks, and compiles every emitted
entity. Defaults are **2, 3 and 8 nibbles** (8-, 12- and 32-bit datapaths). It retains
raw HDL, native renamed copies, RTL SHA-256 hashes and lint netlists under
`target/spade-cpu-*`. It caps virtual memory at 3 GiB and gives Spade a 64 MiB stack;
all compiler/simulator invocations are local and single-process.

Each width passes **14,082 public-port comparisons** (**42,246 total**), including:

- 96 reset-separated ADD, SUB and XOR programs loaded through the real instruction
  memory port, with independent wrapping arithmetic/store expectations;
- accepted-request counting, memory-ready stalls, delayed responses and low/high
  bank accesses through the full CPU controller;
- LDI/OUT, DLY, WAIT on a runtime-selected pin, a pin-conditioned branch over an
  illegal instruction, reserved-condition trapping and held trap metadata;
- before/after-edge comparison with native RTL, including all known link outputs.

Architectural/control outputs are compared every cycle. Request data is checked
only when valid, trap metadata only when trapped, and links only when the native
link vector is fully known. Invalid pipeline contents and uninitialized register/Q
views are not asserted to have four-state equivalence. Stimulus controls and memory
addresses are known-valued. The test does not establish arbitrary X/Z-control or
one-bit Z behavior, nor a multi-core U-cascade or complete brick equivalence.

Every width requires warning-fatal authored-design Verilator lint, Icarus co-simulation
of untouched Spade-generated HDL, Yosys synthesis/`check -assert`, and warning-fatal
Verilator lint of a flattened, bit-split, cleaned netlist. Unused split input bits
are removed only in that lint netlist, never from the simulated interface.
A retranslated/recompiled PC-increment mutation must fail the public-port bench.

## Production brick and coordinated cascade

```sh
PYTHONPYCACHEPREFIX=target/pycache python3 spade/test/check_brick.py \
  --transpiler target/dune-spade-hierarchy/default/transpiler/bin/main.exe \
  --spade target/spade-lowering-tools/install/bin/spade \
  --trace-tool target/dune-spade-hierarchy/default/hardcaml/test/brick_trace.exe \
  --cascade
```

Build `hardcaml/test/brick_trace.exe` in the selected Dune build directory first.
The runner uses the public CLI's explicit `--ihp-sram` binding and compiles every
emitted entity with real Spade. It retains generated sources, native renamed
references, raw compiler output, traces and SHA-256 input hashes under `target/`.
`--work NEW_DIRECTORY` selects a fixed artifact location; omit `--cascade` for a
single brick only. The process has a 4-GiB address-space limit and a 64-MiB stack;
the dev image's Spade aborts on the cascade at 3 GiB.
No source clients are replaced or simplified.

- The unchanged `tb_brick_equivalence.sv` directed stimulus and four existing
  Hardcaml stress seeds **1, 7, 42, 99** run against native RTL and raw Spade in
  parallel. Every known public output vector is compared after each clock edge;
  original assertions and independent Hardcaml trace replay remain enabled. The final
  run covers **10,229 cycles / 201,900 public-output comparisons**: 493 directed
  cycles and 2,434 cycles for each seed.
- The traces exercise the actual CPU client, serial fabric client and eTPU client,
  the real round-robin arbiter, LUT configuration/routing, SRAM accesses,
  backpressure, reset-preserved memory and trap/fabric independence.
- `tb_spade_macro.sv` independently checks initial unknown memory/output,
  all 64 locations, all MEN/WEN/REN combinations, read/write-through and output
  hold: **1,090** native/scoreboard comparisons. The binding is functional only,
  not an SRAM timing or analog equivalence claim; every bound `A_DLY` is one.
- `tb_spade_etpu.sv` compares **256** signed jobs (including negative extremes)
  against native RTL (**4,353 comparisons**) and independently checks **512**
  final ReLU results.
- Three scratch native-reference mutations must cause a public mismatch: CPU
  store data, serial-fabric store data and eTPU stream length.
- Yosys checks hierarchy/drivers and recursively counts one actual macro,
  wrapper and each real client per brick. There is no extra backing SRAM.
- `--cascade` additionally translates the real edge adapters, supervisor and
  two-brick chain. It reuses `tb_br_cascade_chain.sv` public stimulus, including
  independent rank state, SRAM contention, readiness, coordinated traps/reset,
  and requires two actual SRAM/client hierarchies. The final two-brick run passes
  **1,135,950 public-output comparisons**, including adjacent OUT-to-WAIT feedback
  without NOPs and contended load-dependent output handshakes, the original assertions, and the
  warning-fatal hierarchy/driver checks.

The counts above were rerun with `--cascade` on commit `32cb1ef`. Each run writes its own
source/tool/generated-HDL hashes and logs under `target/`; artifacts of earlier runs were
removed on 2026-12-16.

Scratch native references change module names only, except for removing the
identical explicit 1 ns/1 ps macro/bench timescale so all compilation units use
`systemverilog/tools/timescale.f` consistently. Raw generated HDL is not patched.

## Bounded linear-chain matrix

```sh
SPADE=target/spade-tools/bin/spade scripts/check_spade_topology.sh
# Or select another unique positive matrix:
BRICKS=1,2,4 SPADE=target/spade-tools/bin/spade scripts/check_spade_topology.sh
```

The runner specializes only the chain's `BRICKS` default, translates the real brick
and edge-adapter closure, and reuses the public cascade stimulus. The default
`BRICKS=1,2,3` matrix retains exactly **705,390**, **1,135,950** and **1,566,510**
aggregate known public-output comparisons respectively. It rejects missing, zero,
duplicate, malformed or aggregate-drifted counts at those default widths, including
in mixed matrices. Other custom widths are positive-count smoke checks, not retained
per-port coverage proofs.
The runner first executes `spade.test.test_check_topology`. It also pins the public
cascade stimulus by SHA-256 and records that hash and the generated comparison-bench
hash in every chain manifest; a stimulus edit fails until its coverage, retained
hash and comparison counts are reviewed together. Warning-fatal hierarchy/driver
checks require the actual SRAM and client hierarchy at every rank. These are
linear-chain, known-output traces, not arbitrary-topology or general X/Z equivalence.
The fresh 2026-12-19 default matrix passed all three simulation and hierarchy checks;
its logs, source hashes and tool provenance are in
`target/spade-topology-fz6efxah/`. Public wrapper regressions live in
`spade.test.test_spade_runners`.

## Four-state characterization

```sh
SPADE=target/spade-tools/bin/spade scripts/test_spade_four_state.sh
```

The runner first executes `spade.test.test_check_four_state`. The combinational
fixture sweeps 1,024 binary-data trials: **128** have fully known `control` and
`select`, and **896** have at least one unknown control/select bit. All 128 known
control cases match native RTL. The remaining cases characterize the current
`always_comb` lowering rather than asserting equivalence: procedural `if` has
**384** mismatches and procedural `case` has **576**, while this fixture observes
zero ternary and zero direct-single-bit mismatches. Thus accepted combinational
procedural `if`/`case` lowering can become an ordinary mux and does not preserve
native unknown-control semantics. Sequential control flow is not characterized.
The zero observations are limited to this fixture, not a general four-state proof.
Stimulus is driven between clock edges and checked after the following rising edge.
Native and generated sources pass warning-fatal Yosys checks; generated netlists
also pass warning-fatal Verilator lint.

Each run records exact compiler/transpiler hashes in `tools.sha256` and input hashes
in `sources.sha256`. When the pinned layout provides
`target/spade-tools/.crates.toml`, the runner copies it to `spade-crates.toml`; that
file identifies Spade **0.21.0** at revision `423b451b`. An arbitrary `SPADE`
override does not by itself establish that version provenance. The fresh
2026-12-19 four-state run passed with artifacts in
`target/spade-four-state-84fp9c4q/`.

## Limits

Memory controls/addresses in the integration traces are known-valued, and the
four-state fixture keeps data inputs binary. Integration `dual_bench` comparisons
skip a native output vector when it contains X/Z; the dedicated SRAM bench checks
initial X explicitly. The four-state fixture deliberately compares unknown-control
outputs and records their mismatches instead. This is not general unknown-control,
one-bit Z, asynchronous CDC, physical timing, or arbitrary-topology U-cascade
equivalence. Constructs outside the documented lowering contract are rejected, but
accepted combinational procedural `if`/`case` unknown-control behavior is an
explicit exception: it can be approximated by a mux as measured above. See
[the validation report](../../ocaml/transpiler/VALIDATION.md) for measured gates
and the remaining unsupported semantics.

# Spade leaf co-simulation

These checks compare supported Spade leaves with authored SystemVerilog, not a translated
CPU or brick. Follow the [coding rules](../../coding_rules/README.md).

## Prefix-output ALU

The current ALU exports `(f, group_g, group_p)`, not `(f, cout)`.
`tb_alu_prefix.sv` checks all **4,096** function/operand/carry combinations against both
production RTL and independent arithmetic/logic expectations. It also reconstructs the carry
as `group_g | (group_p & cin)`. The Spade tuple is packed as `{f, group_g, group_p}`.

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

The run must exit zero, print standalone `PASS`, and contain no warnings/errors. The checked-in
Spade source was regenerated from production RTL, not hand-edited. To regenerate it again,
build the [transpiler](../../ocaml/transpiler/README.md) and pass `pe_pkg.sv` and
`pe_alu_slice.sv` to its `spade` command.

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
  nibble to reach the next explicit rejection: unsupported `always_comb` lowering.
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
diagnostics with no emitted files and probes five real canonical target blockers.
A wrong selected-branch expression is retranslated and recompiled; the comparison
must reject that mutation rather than report a false pass.
Controls and data in this fixture are known-valued; this is not a full CPU simulation.

## Limits

These benches do not cover a Spade CPU, the instruction-memory hierarchy or the brick.
Memory controls/addresses are known-valued; X/Z control equivalence is not established.
The backend rejects unsupported constructs rather than approximating their semantics.
See [the validation report](../../ocaml/transpiler/VALIDATION.md) for the full-CPU/full-brick
translation probes and their concrete blockers.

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

## Limits

These benches do not cover a Spade CPU, the instruction-memory hierarchy or the brick.
Memory controls/addresses are known-valued; X/Z control equivalence is not established.
The backend rejects unsupported constructs rather than approximating their semantics.
See [the validation report](../../ocaml/transpiler/VALIDATION.md) for the full-CPU/full-brick
translation probes and their concrete blockers.

# OCaml SystemVerilog transpiler

`sv-transpile` is a small OCaml compiler for the bounded SystemVerilog subset used by this
repository. It lets the project derive alternative HDL sources—Veryl and Spade—from the authored
SystemVerilog RTL, so those implementations can be built and checked with their own toolchains
without maintaining a second hand-written design.

It is intentionally **not** a general-purpose SystemVerilog compiler. Parsing and lowering are
separate: `parse` reports the modules and packages it recognizes, while each backend accepts only
the constructs it knows how to translate. Unsupported syntax or semantics are reported as errors
instead of being silently approximated. A successful translation is not, by itself, proof of
functional equivalence; use the target HDL compiler and the project's simulation regressions too.

## Build and test

From the `ocaml/` directory:

```sh
DUNE_BUILD_DIR=../target/dune/ocaml dune build ./transpiler
DUNE_BUILD_DIR=../target/dune/ocaml dune runtest ./transpiler
```

The tests cover parsing, elaboration, emitted source, explicit rejection of unsupported constructs,
and selected Spade behavior. See [the verification notes](../../docs/verification.md#ocaml-systemverilog-transpiler)
for the currently supported subset and the limits of the project regressions.

## Command line

The Dune executable is `./transpiler/bin/main.exe`. Run it from `ocaml/`; pass all related input
files to one command so the backend can resolve packages and module references across them.

List the units parsed from SystemVerilog:

```sh
dune exec ./transpiler/bin/main.exe -- parse ../systemverilog/rtl/pe_pkg.sv ../systemverilog/rtl/pe_alu_slice.sv
```

Generate Veryl or Spade into an existing output directory:

```sh
mkdir -p ../target/transpiler/veryl ../target/transpiler/spade
dune exec ./transpiler/bin/main.exe -- veryl ../target/transpiler/veryl \
  ../systemverilog/rtl/pe_pkg.sv ../systemverilog/rtl/pe_alu_slice.sv
dune exec ./transpiler/bin/main.exe -- spade ../target/transpiler/spade \
  ../systemverilog/rtl/pe_pkg.sv ../systemverilog/rtl/pe_alu_slice.sv
```

The generated filenames are selected by the backend. The command overwrites files of the same
name in the output directory; it does not create that directory for you. With no valid command or
missing arguments, the executable prints its usage and exits with status 2. Input, parse, and
lowering errors are written to stderr and return a nonzero status.

## Working on generated HDL

Treat `systemverilog/rtl/` as the authored hardware source. When changing it, regenerate the relevant alternate
HDL with the repository's test/generation scripts and run the corresponding HDL checks. For
example, `scripts/test_spade_alu.sh` verifies the generated Spade ALU, while
`scripts/test_spade_memory.sh` regenerates and co-simulates the supported Spade leaf memories.
Veryl full-brick checking is described by `scripts/test_veryl_brick.sh` and
[`veryl/test/README.md`](../../veryl/test/README.md). These checks have different coverage; the
Spade backend does not currently translate the whole CPU or brick.

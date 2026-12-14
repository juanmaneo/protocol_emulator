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
for the supported subset, and [the Models/HDL validation report](VALIDATION.md) for current
full-CPU/full-brick blockers and measured checks.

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
example, `cargo xtask test-spade-memory` regenerates and co-simulates the supported Spade leaf
memories. `scripts/test_spade_alu.sh` (or `cargo xtask test-spade-alu`) regenerates and checks
the prefix-output ALU through the shared bench; see
[`spade/test/README.md`](../../spade/test/README.md).
Veryl target-brick checking is described in
[`veryl/test/README.md`](../../veryl/test/README.md). These checks have different coverage; the
Spade backend does not currently translate the whole CPU or brick.

The OCaml emitter writes unformatted Veryl and does not invoke external tools. The canonical
checked-in generation pipeline uses the already-required Veryl 0.23.0 formatter. From the
repository root, after building the transpiler:

```sh
ocaml/_build/default/transpiler/bin/main.exe veryl veryl/src systemverilog/rtl/*.sv
(cd veryl && veryl fmt && veryl fmt && veryl fmt --check && veryl build)
```

Use the executable in your selected Dune build directory if different from `ocaml/_build/`.
Two formatting passes are deliberate: Veryl 0.23.0 first wraps long grid index expressions,
then realigns their assignments. The final check must pass; there is no ignored failure or
unbounded retry. Both public generated-Veryl checks use this pipeline in scratch projects.
The prefix regression also checks the formatting of the entire checked-in project and
byte-compares all 25 freshly generated sources with their checked-in counterparts. The
legacy `pe_carry_hop.veryl` is retained and format-checked, but no current RTL input emits it.

Veryl wire declarations retain count-form unpacked dimensions, including initialized wire
aliases. Zero-based descending unpacked ranges such as `[PREFIX_LEVELS:0]` are supported
when fully indexed; whole-array reads, writes and initializers remain rejected because
reversing aggregate order is not safe. Ascending and nonzero-lower-bound ranges are rejected.
`scripts/test_veryl_checks.sh` checks parameter failures and compiled four-state/index
semantics, including production CPU/eTPU prefix networks at non-power-of-two widths.
Continuous four-state expressions use native nets, with whole-value variable bridges at
ports and instance boundaries; named generate branches retain their authored hierarchy.
The strict public gate passes without suppressing Icarus diagnostics; see
[the validation report](VALIDATION.md) for coverage and remaining limits.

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
dune build --build-dir "$PWD/../target/dune/ocaml" ./transpiler
dune runtest --build-dir "$PWD/../target/dune/ocaml" ./transpiler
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

## Spade packed views

The Spade backend accepts up to two zero-based, descending packed dimensions on
ports and wire aliases, with a maximum flattened width of 60 bits. Internal packed
register arrays retain word-array storage: reading the whole packed value concatenates
words from the highest index down to index zero, matching SystemVerilog bit order.
Larger register arrays remain usable through word reads without a whole-value view.
True unpacked arrays still cannot be read as aggregate integers.

Constant packed word/bit selects and trailing constant part selects are supported,
including `words[address][3:1]` after an existing supported array read. Truncated slices
carry explicit Spade result types, including inside concatenations, comparisons and
replications. Scalar rank is distinct from an explicit `[0:0]` vector: scalar selects
are rejected, while one-bit vector selects remain supported. Select widths, bounds and
driver dependencies remain checked. Signed types, nonzero/ascending ranges,
more than two packed dimensions, dynamic selects of flattened packed values, indexed
part selects, selects after a part select, and continuous packed-word writes remain
explicitly rejected. Boolean lowering retains its existing four-state limitations;
this increment does not establish unknown-control or one-bit Z equivalence.

The canonical `pe_nibble` probe now specializes its conditional generates and stops at
`always_comb blocks are not supported yet`. This is not a full nibble translation:
general generate loops, combinational cases and packed-word writes still need lowering. The [packed-view gate](../../spade/test/README.md#packed-nibble-views)
compiles a bounded projection using unchanged canonical declarations and shift wiring,
compares it with native RTL and the real nibble's public register view, and checks
existing leaf regeneration and a reversed-word-order mutation.

## Spade conditional generates

Constant `if`/`else` generate branches and explicit generate blocks specialize to the
selected scope. Local declarations can shadow parent names; sibling locals and register
drivers stay distinct. Parameters and local parameters capture their defining scope.
Only selected branches contribute drivers and clocks. The existing bounded clocked
`for` subset may occur inside them; general generate loops remain unsupported.

Conditions accept a checked subset of known nonnegative constants: logical negation,
positive literals, parameters, comparisons, logical/bitwise binary operators, checked
`+`, `-`, `*`, `/`, `%`, `$clog2`, and restricted size casts and ternaries. Arithmetic
that overflows, wraps, divides by zero, or requires unsupported signed, X/Z or
context-dependent semantics is rejected. Constant division and remainder are also
available in ordinary dimension expressions for nonnegative operands. Parameter
overrides and hierarchical references to generated scopes are not supported. Generate
label collisions are checked conservatively, including labels of inactive alternatives.

[The conditional-generate gate](../../spade/test/README.md#conditional-generates)
checks both choices through the public CLI and real Spade, with native RTL and independent
sequential expectations; it is not a full CPU or brick equivalence test. The current
`br_brick` probe stops at `continuous packed word writes are not supported`; this precedes
its child-parameter and composition blockers.

The shared parser accepts only the single-statement `initial $fatal(...)` form for the
Veryl diagnostic path. Spade still rejects an active initial fatal or elaboration task,
including inside a selected generate scope. A constant-inactive supported guard can be
eliminated, but unknown initial forms (assignments, blocks, delays or other tasks) are
rejected during parsing even in inactive branches. The AST retains explicit system items;
it does not silently discard initial behavior.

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

# OCaml SystemVerilog transpiler

`sv-transpile` is a small OCaml compiler for the bounded SystemVerilog subset used by this
repository. It lets the project derive alternative HDL sources—Veryl and Spade—from the authored
SystemVerilog RTL, so those implementations can be built and checked with their own toolchains
without maintaining a second hand-written design.

It is intentionally **not** a general-purpose SystemVerilog compiler. Parsing and lowering are
separate: `parse` reports the modules and packages it recognizes, while each backend accepts only
the constructs it knows how to translate. Constructs outside the documented lowering contract
are reported as errors. Accepted constructs can still have explicit semantic limits: Spade
combinational procedural `if`/`case` unknown-control selection can lower to an ordinary mux rather
than preserve native four-state control flow. The dedicated fixture does not characterize sequential
control flow. A successful translation is not, by itself, proof of functional equivalence; use the
target HDL compiler and the project's simulation regressions too.

## Build and test

From the `ocaml/` directory:

```sh
dune build --build-dir "$PWD/../target/dune/ocaml" ./transpiler
dune runtest --build-dir "$PWD/../target/dune/ocaml" ./transpiler
```

The tests cover parsing, elaboration, emitted source, explicit rejection of unsupported constructs,
and selected Spade behavior. See [the verification notes](../../docs/verification.md#ocaml-systemverilog-transpiler)
for the supported subset, and [the Models/HDL validation report](VALIDATION.md) for current
full-CPU/full-brick scope and measured checks.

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

The Spade backend accepts zero-based, descending packed dimensions on
ports and wire aliases, with a maximum flattened width of **4096 bits**. Internal packed
register arrays retain word-array storage: reading the whole packed value concatenates
words from the highest index down to index zero, matching SystemVerilog bit order.
Larger register arrays remain usable through word reads without a whole-value view.
True unpacked arrays still cannot be read as aggregate integers. Zero-based unpacked
storage ranges may descend (`[DEPTH-1:0]`) or ascend (`[0:DEPTH-1]`); both retain
native numeric element indices and old-state nonblocking reads. This does not
enable ascending packed ranges or nonzero-based unpacked ranges.

Constant packed word/bit selects and trailing constant part selects are supported,
including `words[address][3:1]` after an existing supported array read. Indexed part-select
reads (`+:` and `-:`) also work when both the start and width are constant. They select
elements of the remaining packed dimension, with the same bounds and bit order as
ordinary part selects; runtime starts and widths remain rejected. Truncated slices
carry explicit Spade result types, including inside concatenations, comparisons and
replications. Scalar rank is distinct from an explicit `[0:0]` vector: scalar selects
are rejected, while one-bit vector selects remain supported. Select widths, bounds and
driver dependencies remain checked.

Continuous writes to constant outer words of packed ports, wire nets and internal
two-dimensional packed storage arrays are supported. Each word has a checked, independent driver; the whole value concatenates
highest-index words first. Reads of sibling words retain element-level dependencies,
so acyclic forwarding is accepted and real cycles are rejected. Every word must be
driven exactly once, with no simultaneous whole-value driver. Single-word packed
vectors work too. Standalone RHS fill literals `'0` and `'1` are sized to the checked
target (also for register assignments and instance inputs). Fills also obtain checked
widths from conditional branches, bitwise operands and comparison peers. Wide all-ones
values use typed complement rather than a host integer. Explicit sized numeric literals
and constant casts remain limited to 60 bits; wide ports, fills, concatenations,
replications, reductions and unsigned runtime size casts do not have that restriction.
Size casts inherit their operand's signedness in SystemVerilog. Explicit runtime
signed casts and signed internal signals support sign extension; inherited signed
constant casts and signed conditional/bitwise widening remain rejected, never
zero-extended. Narrowing casts do not establish general signed-expression support.

Signed public ports, nonzero/ascending packed ranges, selects after a part select and
continuous unpacked-array writes remain explicitly rejected. Dynamic outer-word reads
of flattened packed values require a power-of-two dimension and an exactly sized
unsigned index; checked muxes preserve packed order. Runtime bit reads accept a power-of-two single packed dimension and an exactly
sized unsigned index; storage-array runtime indices must also be unsigned. Signed dynamic
indices are conservatively rejected even when their values happen to be nonnegative:
matching width alone cannot rule out a negative SystemVerilog index. Constant index
validation and signed-widening restrictions remain unchanged.
Constant nested/part-select net writes and child output connections have
bit-level overlap, completeness and dependency checks. Procedural dynamic packed
writes support the same checked unsigned indices as reads. Internal storage, ports
and wires support higher packed rank (aggregate values remain bounded to 4096 bits). Child outputs can drive constant
outer packed words or bits, with the same bounds, completeness and driver checks.
Boolean lowering retains its existing four-state limitations; these checks do not establish
unknown-control or one-bit Z equivalence. The [packed-connectivity gate](../../spade/test/README.md#constant-packed-connectivity)
checks the supported increment against native RTL and independent expectations.

The full canonical **`pe_nibble` and `pe_instruction_memory` now translate and compile**.
The [canonical gate](../../spade/test/README.md#full-canonical-nibble-and-instruction-memory)
co-simulates all four nibble parameter combinations through a sequential parent instance,
and all eight instruction banks, against native RTL and independent public-port scoreboards.
It also compiles/co-simulates the 4096-bit boundary. The older
[packed-view gate](../../spade/test/README.md#packed-nibble-views) remains a separate
projection regression; its leaf checks are not CPU equivalence.

## Spade combinational processes and hierarchy

`always_comb` accepts blocking assignments to scalar/vector variables, nested
blocks without declarations, one-bit `if` conditions, and ordinary constant-label
`case` statements (including comma labels and defaults). Source-order substitution
preserves read-after-write behavior. Every target must be definitely assigned on every
paths, and reads before definite assignment, duplicate case labels/defaults, latches,
nonblocking writes, local declarations and tasks reject. Packed partial writes
require a prior whole-value assignment and update the current source-order value,
including when an earlier blocking statement changes a dynamic index.
Nested procedural loops accept nonnegative constant bounds, `<`, unit increments,
at most 1024 iterations per loop and 4096 expanded iterations per process. Constant
conditions select only their active branch. `always_ff` accepts the same bounded
loop expansion, constant-label `case`, whole packed-array resets/copies and checked
packed partial writes. RHS reads retain old-state values, later writes win within
one process, and separate processes may own disjoint bits but never overlapping bits.
Separate processes still participate in the global driver and cycle checks.
Mux-based control lowering is checked with known selectors, not general four-state
`if`/`case` equivalence.

Named child parameter overrides are evaluated in the parent's constant scope and
captured in cached, hygienically named entities. Duplicate/unknown/runtime/negative or
out-of-range overrides reject. At most 1024 variants are allowed. Selected child clocks
propagate through sequential hierarchy, must connect to plain one-bit input clocks,
and cannot be used as data. Recursive hierarchy and multiple clocks reject. Specialized
entities are appended to the first emitted source, so compile **all emitted files**.
Authored default modules must also be lowerable. Omitted child inputs may use an
explicit matching-width constant or fill default; clocks cannot have defaults. Child output dependencies are derived
recursively from their checked IR; registers break combinational paths, not arbitrary
child outputs. Genuine cycles and undriven reads still reject. Valid feedback between
independent outputs uses Spade forward declarations, preserving the instantiated
hierarchy rather than flattening or duplicating state.

## Spade conditional generates

Constant `if`/`else` generate branches and explicit generate blocks specialize to the
selected scope. Local declarations can shadow parent names; sibling locals and register
drivers stay distinct. Parameters and local parameters capture their defining scope.
Only selected branches contribute drivers and clocks. Generate `for` loops accept
constant nonnegative start/stop bounds, `<`, a unit increment, and at most 1024 ascending
iterations. Each iteration has a separate lexical scope and constant genvar; declarations,
assignments, processes, child instances and nested selected generates work inside it.

Conditions accept a checked subset of known nonnegative constants: logical negation,
positive literals, parameters, comparisons, logical/bitwise binary operators, checked
`+`, `-`, `*`, `/`, `%`, `$clog2`, and restricted size casts and ternaries. Arithmetic
that overflows, wraps, divides by zero, or requires unsupported signed, X/Z or
context-dependent semantics is rejected. Constant division and remainder are also
available in ordinary dimension expressions for nonnegative operands. Parameter
overrides use this same checked constant subset, retaining declaration checks through
lexical scopes, captured aliases and package constants. Ordinary binary constant
folding uses the checked table too; a signed `int` initialized above `2147483647`
cannot become an unsigned comparison operand. Hierarchical references to generated
scopes are not supported. Generate label collisions are checked conservatively,
including labels of inactive alternatives.

[The conditional-generate gate](../../spade/test/README.md#conditional-generates)
checks both choices through the public CLI and real Spade, with native RTL and independent
sequential expectations; it is not a full CPU or brick equivalence test. The CPU dependency-closure probes now translate `protocol_emulator` and `pe_cpu32`.
The [full CPU gate](../../spade/test/README.md#full-canonical-cpu) compiles and co-simulates
2-, 3- and 8-nibble cores with real Spade, including non-power-of-two prefix trees,
public memory requests, backpressure, pin conditions, delays and traps.
Runtime unsigned equal-width `+`, `-`, `<`, `<=`, `>` and `>=` are checked; addition and
subtraction explicitly truncate Spade's extra result bit to preserve SV wrapping.
Widening casts of arithmetic expressions reject rather than silently lose context-sized
carry bits. Sized literals and signed expressions retain their existing restrictions.
The default full-brick probe still rejects the unavailable external SRAM. The explicit
functional binding described below enables the real production hierarchy without
changing that default or replacing its clients.

The shared parser accepts only the single-statement `initial $fatal(...)` form for the
Veryl diagnostic path. Spade still rejects an active initial fatal or elaboration task,
including inside a selected generate scope. A constant-inactive supported guard can be
eliminated, but unknown initial forms (assignments, blocks, delays or other tasks) are
rejected during parsing even in inactive branches. The AST retains explicit system items;
it does not silently discard initial behavior.

## Production Spade brick and SRAM binding

`spade --ihp-sram OUTPUT INPUT...` (API: `Transpiler.to_spade ~ihp_sram:true`)
adds an explicit functional binding for `RM_IHPSG13_1P_64x16_c2`. Every instantiated
binding must have `A_DLY` tied to constant one. Storage and held output remain
uninitialized: MEN/WEN writes, REN enables write-through or a read, and inactive
controls hold the output. There is no reset, extra memory, black-box client or
zero-filled surrogate. This models the repository's functional macro contract,
not SRAM timing, physical implementation or analog behavior.

The production `br_brick` dependency closure now lowers with its actual CPU,
enum/sequential-case SRAM clients, dynamic round-robin arbiter, serial eFPGA and
signed eTPU hierarchy. Local unsigned logic/bit enums become checked constants;
duplicate values and overflow reject. Signed internal bitvectors support explicit
runtime sign extension, equal-width truncated multiplication and constant logical
shifts, sufficient for the real eTPU. General signed arithmetic/relations, implicit
width changes and context-dependent arithmetic widening remain unsupported.
Constant concatenated plain-net destinations support the cascade edge adapter;
bit-level overlap and output-sensitive cycle checks still apply.

Run [the brick gate](../../spade/test/README.md#production-brick-and-coordinated-cascade)
for unchanged directed/seeded public-port traces, independent signed-MAC and SRAM
contract checks, mutation sensitivity and hierarchy counts. Its optional `--cascade`
uses the actual coordinated two-brick chain, not a flattened equivalent. Known-control
co-simulation and selected unknown-memory checks do not prove general X/Z-control
or metastability behavior.

## Veryl clock domains

Veryl 0.23 requires explicit domains for multi-clock modules. The backend assigns
hygienic domain labels to independent clocks, their data/control signals, ports and
continuous-net bridges. For example, a source-domain input is emitted as
`src_clk: input 'sv_domain_src_clk clock` and its data as
`src_data: input 'sv_domain_src_clk logic<WIDTH>`. Child interfaces constrain the
parent's domains, including the fixed implicit domain of unannotated child ports.
Direct, unconditional continuous clock aliases may share a domain; a conditional or
zero-trip generated alias is not proof of clock identity. Ordinary single-clock
modules keep their existing emitted text.

This is conservative domain inference, **not CDC protocol recognition**. Unannotated
value/control paths joining distinct clocks still fail with `clock-domain inference
would merge clocks ...; explicit CDC intent is required`. Intentional crossings need
explicit, reviewed SystemVerilog attributes:

```systemverilog
(* veryl_shared_sync_reset *) input logic rst_n,

// Immediately before a procedural or continuous assignment:
(* veryl_cdc = "src_clk -> dst_clk : source_q" *)
meta_q <= source_q;

(* veryl_cdc = "phy_clk -> sys_clk : overflow, error, ready" *)
status_meta_q <= {overflow, error, ready};
```

`veryl_cdc` names existing inferred clocks and the exact source signals permitted to
cross on that assignment's RHS. Unknown/duplicate sources, same-clock annotations,
wrong enclosing clocks, clocks or resets used as crossing data, and misplaced or
unknown attributes reject. Unlisted RHS operands, LHS indices and enclosing control
conditions remain checked; an annotation on one assignment does not authorize later
reads. Unpacked crossing arrays and procedure-local crossing sources are unsupported.

`veryl_shared_sync_reset` applies only to an unsigned scalar input used as reset
predicates/Boolean gates or forwarded to a validated reset input. It is not a general
shared-data exemption. The emitter makes a typed domain-local copy for each needed
reset/source crossing inside a module-scope `unsafe(cdc)` block containing exactly
one typed `let ...: 'domain tri ... = source` identity net. The `tri` modifier is
required for Veryl 0.23 to emit a continuous assignment rather than an `always_comb`
copy that can introduce a reset-edge scheduling race. Only approved reads use those
copies; whole processes, clock identities and unrelated expressions are never waived.
Copies retain the source width/signedness and declaration ordering. Cast aliases
are rediscovered in source order after CDC discovery, so a localparam-sized cast
cannot precede its width declaration. A shared-reset
copy forwarded to a child input uses the scalar identity `$unsigned(copy)` to
preserve X/Z and prevent Icarus from collapsing the net into the child's variable
input. This avoids inout coercion without adding a procedural buffer or changing
port types. Spade explicitly rejects this metadata until its multi-clock semantics
are supported.

These contracts record design intent; they do **not** prove metastability safety,
reset sequencing, synchronizer constraints or bundled-data stability. The actual
mailbox/link compile with the four reviewed crossing annotations and their two
shared-reset annotations; missing any of those contracts still rejects. The ULPI
owner maintains those source annotations and regenerates checked-in Veryl. Domain
inference remains whole-signal: disjoint slices, scope-shadowed names and external
modules in multi-clock scopes are not resolved independently. Generate alternatives
are checked conservatively together, not specialized.

`test_veryl_domains` and `test_veryl_cdc` exercise the public API. Either executable
accepts `--emit EXISTING_DIRECTORY` to emit its positive fixtures for the normal
Veryl format/check/build pipeline in a scratch project. `test_veryl_cdc` also accepts
`--emit-sv EXISTING_DIRECTORY` to write the same eight SystemVerilog fixtures for
public CLI testing, including unsigned and signed/chained localparam-sized casts.
Pass those `.sv` files to the CLI's `veryl` command and run the normal Veryl
pipeline on that scratch output. See [the validation report](VALIDATION.md#explicit-cdc-intent-2026-12-16)
for full-production scratch compilation, native/generated mailbox/link trace checks
and negative-mutation evidence.

## Working on generated HDL

Treat `systemverilog/rtl/` as the authored hardware source. When changing it, regenerate the relevant alternate
HDL with the repository's test/generation scripts and run the corresponding HDL checks. For
example, `cargo xtask test-spade-memory` regenerates and co-simulates the supported Spade leaf
memories. `scripts/test_spade_alu.sh` (or `cargo xtask test-spade-alu`) regenerates and checks
the prefix-output ALU through the shared bench; see
[`spade/test/README.md`](../../spade/test/README.md).
Veryl target-brick checking is described in
[`veryl/test/README.md`](../../veryl/test/README.md). These checks have different coverage; the
Spade backend's CPU and explicit-SRAM brick gates exercise different full hierarchies;
see their local validation scopes rather than treating a leaf pass as brick proof.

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
aliases. Zero-based unpacked ranges in either direction, such as `[PREFIX_LEVELS:0]`
and `[0:DEPTH-1]`, are supported when fully indexed. Whole-array reads, writes and
initializers of ranged arrays remain rejected because normalizing their declaration
order is not safe for aggregate values. Nonzero-based ranges remain rejected.
`scripts/test_veryl_checks.sh` checks parameter failures and compiled four-state/index
semantics, including production CPU/eTPU prefix networks at non-power-of-two widths.
Continuous four-state expressions use native nets, with whole-value variable bridges at
ports and instance boundaries; named generate branches retain their authored hierarchy.
When alternative generate branches drive a whole four-state scalar/packed variable
procedurally or continuously, the variable keeps its type. The continuous branch uses
an assignment-local `tri` source with the destination's exact width and signedness,
then copies that net to the variable. This avoids constant `always_comb` processes with
empty sensitivity lists without adding a driver to the procedural branch. Names are
hygienic and stable across CDC discovery renders. This does not extend mixed partial
writes, unpacked aggregate assignments, two-state types or inout support. The public
prefix gate also checks constant/registered branches at widths 3, 8 and 17, including
signed extension, X/Z fills, child inputs and wire initializers.
The strict public gate does not suppress Icarus diagnostics. The current coordinated
CPU-control bench exposes an additional Icarus/Veryl `input var` interoperability
blocker; see [the validation report](VALIDATION.md) for exact evidence and limits.

# Verification

The reference is the trace format in [isa.md](isa.md#6-trace-format). The checks run in the dev
container (see [development.md](development.md)), in the order a change should pass them.

| Check | Command | Covers | Gate |
| --- | --- | --- | --- |
| Rust tests | `cargo test` | ISA, pipeline, CLI, examples, protocol models, brick model | all pass |
| Workspace Rust tests | `cargo test --locked --workspace --exclude hw_marlin` | all non-hardware Rust crates | all pass |
| Rust coverage | `cargo xtask coverage` | `crates/protocol_emulator/src/` | 100% lines, regions and functions |
| Partitioner tests | `cargo test -p partitioner` | placement, cost and search in the software grid model | all pass, clippy clean |
| OCaml tests | `cd ocaml && DUNE_BUILD_DIR=../target/dune/ocaml dune test --force` | ISA, slices, pipeline, CLI | all pass |
| OCaml coverage | `cargo xtask coverage-ocaml` (or `scripts/coverage_ocaml.sh`) | `src/`, `bin/`, `hardcaml/src/` and `hardcaml/bin/`, except `hardcaml/src/ports.ml` | 100% of every file and the project, no zero-count point |
| Cross-model traces | `cargo xtask diff-traces [cycles]` (or `scripts/diff_traces.sh [cycles]`) | Rust, OCaml, Hardcaml and SystemC, for programs without LD or ST | stdout, stderr and exit status identical to Rust |
| Hardcaml brick | `scripts/test_hardcaml_brick.sh` | canonical and four seeded full-brick RTL traces, SRAM contention and old-state behavior | exact eight-field comparisons, diagnostic-free compilation, three RTL mutations detected |
| xtask tests | `cargo test -p xtask` | command dispatch, generated files, coverage policy and trace comparisons on scratch repositories | all pass |
| SystemC format | `cargo xtask systemc format-check` | `systemc/` C++, not `third_party/` | clang-format reports no change |
| SystemC headers | `cargo xtask systemc header-guards` | project headers | `#pragma once` in every header, no `#ifndef` guards |
| SystemC lint | `cargo xtask systemc lint` | `systemc/` C++, not `third_party/` | clang-tidy, every warning is an error |
| SystemC tests | `cargo xtask systemc test` | unit tests and scenario traces | all pass |
| SystemC compilers | `cargo xtask systemc test-compilers` | tests with g++ and clang++ | both pass at or above the supported compiler versions |
| Compiler matrix | `cargo xtask compiler-matrix [row...]` | the version gate against gcc 13 to 16 and clang 17 to 19 | the gate, the build and the tests agree in every row |
| eTPU Rust model | `cargo test --locked -p etpu` | cycle model, operation parser and signed/wrap boundary cases | all pass |
| eTPU RTL with Marlin | `cargo test --locked -p hw_marlin --test etpu --target x86_64-unknown-linux-gnu` | eTPU RTL versus Rust model through Marlin and Verilator | every cycle matches |
| RTL | `cargo xtask sv-check [cycles]` | every RTL module and testbench, see [SystemVerilog](#systemverilog) | lint, synthesis check, identical traces, and all testbenches pass |
| QDF/1 | `cargo test -p protocol_emulator --test qdf_publisher --test qdf_codec --test qdf_receiver --test qdf_firmware --test qdf_preloaded -- --include-ignored` and `sh tiny_tapeout/test/run_qdf.sh` | host codec/receiver, Brick firmware, manifest-driven production TT preload/live refill, abort/reset and width guards | exact bytes/CRCs/timing through public pins, warning-fatal lint/synthesis and expected invalid-parameter rejection |
| USB FS CPU capture | `cargo test -p protocol_emulator --test usb_firmware_capture --test usb_firmware_tt_capture -- --include-ignored` | register-staged capture on the Rust Brick and 29 pin-only production TT/PDK vectors | exact raw slots/publication and host packet/error validation |
| USB FS streaming experiment | `cargo test -p protocol_emulator --test usb_firmware_stream_tx` | live-refill DATA0/DATA1 on the uncached Rust Brick | six tests pass; exact five-EX-clock memory service required, not production RTL |
| USB3 Polling | `cargo test -p protocol_emulator --test usb_superspeed_host_polling_model` | bounded downstream Gen1x1 state/timer/coding-state recovery model | public-API cases pass; not a full LTSSM |
| USB4 host transport | `cargo test -p protocol_emulator --test usb4_routing --test usb4_packet --test usb4_transport` | HopID lifecycle, HEC, bounded payloads, queues and receiver-slot receipts | public-API cases pass; no wire-credit/controller/PHY claim |
| Cascade edge | `sh scripts/check_multi_brick_edge.sh` | connectors, 1/2/3 real bricks, memory/reset/trap and fail-stop supervisor | RTL/netlist/generated equivalence; divergence detection is not coordinated lockstep |
| Cascade board inventory | `sh fpga/check_cascade_board.sh tools` | explicit Vivado/part/JTAG target prerequisites | read-only availability check; no board implementation/programming claim |
| ULPI FS/LS transport | `sh scripts/check_usb_ulpi_fs_frontend.sh` | standalone RTL and synthesized netlist; see [interface](usb_ulpi.md) | warning-free lint/synthesis and identical public-port scoreboard |
| ULPI packet buffer | `sh scripts/check_usb_ulpi_fs_packet_buffer.sh` | two same-clock slots per direction at capacities 1, 2, 3, 5 and 128 | RTL/netlist public-port scoreboard; generated Veryl also checked when its tools are available |
| Configured ULPI CDC | `sh scripts/check_usb_ulpi_integration.sh` | FS/LS PHY configuration, dual-clock mailboxes, configured link | RTL/netlist/generated comparisons, ten config/mailbox formal checks; not physical CDC or whole-wrapper formal signoff |
| FPGA loader/OLED simulation | `sh fpga/check_arty_a7_reload.sh` | loader RTL/netlist and full Arty/OLED bench with Verilator >= 5.054 | six loader scenarios, two OLED images and reload interlock; `cargo xtask fpga-test` is the slower Icarus alternative |
| FPGA synthesis | `cargo xtask fpga-synth` (or `scripts/fpga_synth.sh`) | SystemVerilog for the Arty A7-35T | Verilator lint and Yosys `check -assert` pass |
| FPGA implementation | `VIVADO_ROOT=... cargo xtask fpga-vivado` (or `scripts/fpga_vivado.sh`) | hierarchical Yosys netlist for the Arty A7-35T | Vivado: DRC report written, 100 MHz setup timing met, bitstream written only then |
| HDL compile/lint | `cargo xtask hdl-check` (or `scripts/hdl_check.sh`) | generated Veryl and supported Spade modules | warning-free build and lint |
| Veryl generation/prefixes | `scripts/test_veryl_checks.sh` | formatted source parity, four-state prefixes, parameter guards and named hierarchy | exact public-port results, diagnostic-free compilation and mutation detection |
| Veryl simulation | `scripts/test_veryl_brick.sh` | eight directed comparisons of the checked-in RTL and generated Veryl | exact four-state traces, independent expected results, 3/3 mutants detected |
| SRAM flow contract | `python3 -B -m unittest discover -s test -p test_physical_config.py` | checked-in macro views, placements and supplies; optional PDK consistency | all core tests pass; optional PDK test explicitly skips if absent |
| Single-brick physical contract | `python3 -B -m unittest scripts.librelane.staged.test_physical_config` | U-region ownership, macro views/supplies, immutable configuration and fail-closed physical gates | all tests pass; static checks alone do not qualify a layout |
| Tiny Tapeout | `scripts/tt_precheck.sh` | `tiny_tapeout/` hardened by LibreLane, then the precheck | harden completes, every precheck check passes |
| Benchmark | `scripts/bench.sh` | Rust against OCaml speed | results in [benchmark.md](benchmark.md) |

## Rust model

```sh
cargo run -q -- examples/toggle.hex 20      # Rust CLI: cycle pc pins_out
```

The output follows the [trace format](isa.md#6-trace-format). `cargo xtask` lists the repository
tasks, and `cargo xtask examples` regenerates the `.hex` listings from the `.asm` sources.

- `crates/protocol_emulator/tests/cpu.rs`: the pipeline, forwarding from MEM, stalls for WAIT
  and DLY, the taken jump, flags, every ALU source and destination, traps and the precise-trap rule.
- `crates/protocol_emulator/tests/cli.rs`: the command line, the trace format, comments and
  prefixes, input pins, and the error messages and exit status.
- `crates/protocol_emulator/tests/examples.rs`: every `examples/*.hex` must equal the assembly of its `.asm`.
- `crates/protocol_emulator/tests/brick.rs`: the brick model (`src/brick.rs`): shared SRAM mapping, CPU
  loads and stores, the single eTPU job, and the eFPGA serial client.
- `crates/protocol_emulator/tests/brick_cli.rs`: the `--brick` path against `--slices 8`. A program
  without LD or ST gives the same trace. An in-range memory program gives the same ordered
  events; a separate test checks out-of-range accesses.
- `crates/protocol_emulator/tests/proto_*.rs`: one file per protocol, checked cycle by cycle
  (see [protocols.md](protocols.md)).
- Public-contract suites exercise defaults, arbitration, Full-Speed/High-Speed endpoints,
  firmware errors, Polling transitions and USB4 routing without private-item access or production hooks.

`cargo xtask coverage` still requires **100% lines, regions and functions**. Its independent
source-completeness check parses absent files with `syn`: truly non-executable declarations,
re-exports and constant tables need no LLVM record; functions, closures, async bodies, macros and
opaque attributes do. Parse errors retain their source context, and nested runtime bodies cannot
hide inside constant/type syntax. `cargo test -p xtask --test coverage` checks this public API.

The final GNU workspace run passes **1,069 cases**, including all six Marlin tests. Both normally
ignored QDF/production-TT USB capture cases also pass when run explicitly: **1,071 cases total**.
The unchanged `cargo xtask coverage` passes **9,684/9,684 lines, 9,110/9,110 regions and 1,015/1,015
functions**, with source completeness checked across 37 files. Runtime-source hashes remain
unchanged through the later xtask-only fix. This is not branch or MC/DC coverage.

Public-contract tests cover encoding boundaries, pending descriptor replacement, endpoint identity,
scheduling, FEC rejection and Polling transitions. Shared validated encoding and explicit internal
state invariants remove contradictory fallbacks without relaxing public validation, thresholds or
exclusions. Exact commands, coverage and source hashes are retained under
`target/rust-workspace-qdf-anchor-final-20261216/`; the final xtask follow-up and 905 stable input
hashes are in `target/rust-workspace-xtask-final-20261216/`. The GNU build uses isolated Flex 2.6.4 with unchanged
Verilator and Flex header pins; it does not use the host's incompatible Flex 2.6.10/header pair.

## Python and physical-tool integration

The full Python gate runs `ruff format --check .`, `ruff check .`, strict mypy with explicit
package bases, syntax compilation, and pytest across `fpga`, `ocaml/transpiler/test`, `scripts`,
`spade/test`, `test` and `veryl/test`. The final run passes **285 tests and 751 subtests**, with
no skips. This includes all 13 optional staged integrations, both rotatable inventory checks,
and the ten lower-metal helper tests. The fresh cocotb wrapper also passes its three cases.

Exact commands, tool versions and fixture environment are in
`target/python-precommit-20261216/COMMANDS.md`. The optional physical tests use actual restored
bridge states and freshly generated real-design pin abstracts, not historical hardened outputs;
passing them does not establish physical signoff. Their provenance and the compiler-matrix
results are retained in `target/workstream6-verification-20261215/HANDOFF.md`.

## Partitioner

- `crates/partitioner/src/`: the grid, the task graph, the cost rules, the greedy placement, the
  local search and the text output. Unit tests sit beside each module.
- `crates/partitioner/tests/grid.rs`: whole programs on the grid. It checks the 64-word limit and
  the CPU-0 pin rule, and that the listing runs on the core model the same as `examples/uart_tx.hex`.
- `crates/partitioner/tests/cli.rs`: the `partitioner` binary on the graph files in
  `tests/fixtures/`. It checks the files written and the failure messages.
- The binary takes a graph file and writes `placement.txt`, `routes.txt`, `cost.txt` and one
  `cpu<N>.hex` per CPU: `cargo run -p partitioner -- <graph> [out-dir]`. The default output
  directory is `target/partitioner`.

## OCaml model

The OCaml tests are in `ocaml/test/`, using public model APIs and subprocess CLI entry points.
The custom harness covers CPU behavior, shared SRAM, fabric routing, matrix jobs, invalid inputs
and command failures. `test_brick_contract.ml` includes 600 ALU cases; `test_brick_cli.ml` exercises
CLI error paths without production hooks.

The unchanged full `cargo xtask coverage-ocaml` passes **1,885/1,885 points across all 24 measured
files**, with no zero-count points. The model run includes 54 software-model groups and 58
Hardcaml groups; the separate transpiler regression now has ten suites. Coverage/source hashes
are retained in `target/python-precommit-20261216/`, with the latest transpiler checks in
`target/veryl-cdc-cast-review-20261216/`. The measured scope is the software model and
Hardcaml, not 100% instrumentation of the transpiler.

Coverage uses bisect_ppx, which counts points: each branch of an `if`, each `match` arm and each
sequence element. It has no line counter, so a point that is never hit fails the gate. Coverage
is enabled with `BISECT_ENABLE=yes`, so the benchmark and the cross-model script build without it.

A raising or non-returning expression never records a point, even when it runs. Five such
expressions are excluded with `[@coverage off]`, and each is tested through its effect:

| Site | Exclusion | Tested by |
| --- | --- | --- |
| `src/cpu.ml`, `load` | `invalid_arg "program too long"` | `load_rejects_oversized_program` |
| `src/isa.ml`, `field` | `invalid_arg` for an out-of-range field | `out_of_range_fields_are_rejected`, `rejects` |
| `src/slice.ml`, `create` | `invalid_arg` for a slice count outside 1..4 | `slice_count_is_checked` |
| `bin/main.ml`, final `exit` | `exit status` | the CLI tests, which check each status |
| `hardcaml/bin/hardcaml_emulator.ml`, final `exit` | `exit status` | the exit status compared in `scripts/diff_traces.sh`, where `trap.hex` exits 1 |

No other point is excluded. A new raising path needs a test and an exclusion with the same
justification.

### Hardcaml full-brick regression

Run `scripts/test_hardcaml_brick.sh` from the repository root with Dune, Hardcaml, Icarus and
`vvp` available. It builds in a fresh `target/hardcaml-brick.*` directory and retains all logs,
stimuli and traces. It rejects any compiler diagnostic, even with a successful compiler exit.

The canonical 493-cycle RTL trace and four seeded 2,434-cycle scenarios compare eight common
public outputs: **10,229 paired cycles / 81,832 field comparisons**. Scenarios include CPU/eFPGA/
eTPU SRAM contention, invalid addresses, reset and configuration, instruction-write/fetch
old-state behavior, and a serial read overlapping a CPU overwrite. The adapter issues each
16-bit half separately after accepting the CPU request; an uncontended 32-bit access occupies
seven clocks. Separate public-interface tests exercise delayed SRAM responses and reset retention.

Three scratch-only RTL mutations change a CPU store, serial store and eTPU stream count. Each
must finish simulation and cause a concrete known-bit output mismatch; a compilation failure or
incomplete trace does not count as detection. The final recorded run is
`target/hardcaml-brick.D9vg3P/`, with provenance in
`target/hardcaml-resume-provenance-20261214-v3/`. RTL-only link observations and Hardcaml-only
event outputs are outside the eight-field comparison; this is finite functional validation,
not formal equivalence or physical timing validation.

### OCaml SystemVerilog transpiler

The transpiler in `ocaml/transpiler` parses a bounded SystemVerilog subset and emits Veryl or
Spade through separate backends; see [README](../README.md#implementations) for why those HDLs
are used. Unsupported constructs return explicit errors rather than silently changing semantics.
Edit the RTL, not the generated HDL sources.

Spade translates the unsigned ALU, SRAM/instruction-bank leaves, full canonical `pe_nibble`,
all eight banks of `pe_instruction_memory`, and the CPU at 2, 3 and 8 nibbles. It is **not a
full-brick translation**. `python3 spade/test/check_cpu.py --help` describes **42,246 public-port
comparisons and 288 independent arithmetic programs**, including memory backpressure, WAIT/DLY,
pin jumps, traps and PC mutation detection. `python3 spade/test/check_canonical.py --help`
describes **65,752 nibble, 30,454 instruction-memory and 2,048 wide/process comparisons**, with
independent public-port expectations and mutation detection.

Supported lowering includes bounded whole-value blocking `always_comb`/`if`/`case`, sequential
whole-value/whole-word writes, parameter-specialized child hierarchy with clock forwarding,
lexical generate loops and packed values up to 4,096 bits. It preserves blocking source order,
old-state sequential reads, bounds and independent word drivers. Checks reject incomplete
assignments, conflicting drivers, cycles, unsupported signed widening and unchecked signed
constant dependencies. No general X/Z control or one-bit Z equivalence is claimed.

Separate public CLI gates cover **5,513 packed-view comparisons**, **65,537 packed connections**,
**131,073 indexed-storage comparisons** and **1,025 comparisons per conditional-generate branch**.
The exact supported subset and rejection contracts are in the
[transpiler guide](../ocaml/transpiler/README.md#spade-packed-views).

CPU lowering now supports checked unsigned runtime arithmetic/comparisons, dynamic bit reads,
constant procedural partial writes, bounded nested loops and output-sensitive child scheduling.
Signed dynamic indices are explicitly rejected rather than reinterpreted as unsigned. Full-brick
composition still needs the external SRAM contract, enum/sequential-case clients, dynamic arbiter
writes and remaining eFPGA/eTPU hierarchy. The [current blocker probes](../ocaml/transpiler/VALIDATION.md#current-first-lowering-blockers)
record those limits; finite CPU comparisons are not full-brick equivalence.

`scripts/test_spade_alu.sh` regenerates the prefix ALU and exhaustively compares its result and
group-generate/group-propagate outputs over 4,096 input combinations. The separate
`scripts/test_spade_memory.sh` regenerates **only** `spade/src/br_sram.spade` and
`spade/src/pe_instruction_memory_bank.spade`, builds/tests the transpiler in an isolated Dune
directory, compiles Spade 0.21 and Icarus, and requires a warning-free, explicit PASS from every
simulation. It runs seven size configurations across three seeds (330,000 random cycles plus
directed checks), including write/read/hold, uninitialized and explicitly unknown data, and
asynchronous bank reads. Controls
and addresses are known bits; X/Z control/address equivalence is not claimed. See
[`spade/test/README.md`](../spade/test/README.md) for sizes, supported/rejected constructs and logs.
From the repository root, with the tools on `PATH` (or `SPADE` set to the compiler executable):

```sh
scripts/test_spade_memory.sh
# Local compiler alternative:
SPADE=target/tools/bin/spade scripts/test_spade_memory.sh
```

For standalone transpiler tests, from `ocaml/` in the dev container:

```sh
DUNE_BUILD_DIR=../target/dune/ocaml opam exec -- dune build ./transpiler
DUNE_BUILD_DIR=../target/dune/ocaml opam exec -- dune runtest ./transpiler
```

The Veryl backend also generates the ALU and these memory modules, independently of the Spade
lowering. The memory runner does not touch Veryl output or invoke `hdl_check.sh`. To check the
existing Veryl project separately, from `veryl/`, run `veryl fmt --check`, `veryl check` and
`veryl build`. Regeneration uses the OCaml emitter followed by two `veryl fmt` passes and
`veryl fmt --check`; Veryl 0.23.0 needs the second pass to stabilize wrapped grid expressions.
The public `scripts/test_veryl_checks.sh` runner enforces this formatted-source parity for
all 34 production inputs, including the TT wrapper outside `systemverilog/rtl/`. Literal
`initial $fatal(0|1|2, "literal")` guards preserve generate scope using the existing simulation-only
embed path; unsupported initial forms/arguments and unsafe embed text are rejected. These guards
do not synthesize runtime hardware.

Multi-clock lowering keeps independent domains and accepts only explicit, validated source CDC
intent for synchronizer/bundled-data reads and common synchronous reset. Narrow continuous
identity nets preserve four-state behavior; no whole-module CDC waiver is used. Unannotated
crossings still fail. Real-Veryl regressions cover localparam-dependent casts with CDC, reset
fanout and source/target mutation rejection; these checks do not prove physical CDC safety.

The runner includes 6,144 array/prefix fixture cases with X/Z and out-of-range reads, plus
2,048 public-port CPU/eTPU checks across multiple widths against independent expected values.
It also checks parameter failures and preserved named generate hierarchy. See the
[transpiler validation record](../ocaml/transpiler/VALIDATION.md) for exact tools, commands,
mutation coverage and remaining Spade limitations.

### Veryl simulation regression

`scripts/test_veryl_brick.sh` compares the checked-in SystemVerilog and generated Veryl in
separate Icarus simulations. It requires exact four-state traces and independent expected-result
checks on eight directed cases, and tests detection of CPU, fabric and MAC mutations. The test
validates the source sets it compiles, not conformance to the target architecture. See the
[regression documentation](../veryl/test/README.md) for scenarios and limits. You can select
Veryl with `VERYL=target/tools/bin/veryl`.

## Cross-model traces

`cargo xtask diff-traces` runs the Rust, OCaml, Hardcaml and SystemC CLIs on every
`examples/*.hex` without LD or ST for 200 cycles with the input pins 00, 02, A5 and FF. Rust is
the reference. The traps in `trap.hex` are included, so the trap message and status are compared too.
An optional cycle count overrides 200 (`cargo xtask diff-traces 400`). The existing
`scripts/diff_traces.sh` remains available while real OCaml/Hardcaml parity is verified in an
environment with their dependencies. The Rust port has scratch-model tests for stdout, stderr,
exit status, missing executables, pin inputs and skipped memory programs. It fails immediately
when a model cannot be started; mismatch details are line-based rather than shell `diff` output.

Compare programs with LD or ST by [events](isa.md#61-events), not absolute cycles. The
cross-model script focuses on programs without LD or ST. For brick memory tests, check the
[shared SRAM map](architecture.md#shared-sram-interface); a bare CPU's ideal memory does not
have the brick's 32-word limit.

## SystemVerilog

Run `cargo xtask sv-check [cycles]` from the repository root in the dev container (default:
200 cycles). `scripts/sv_check.sh` remains a compatibility wrapper. The xtask runs fatal-warning
Verilator lint and Yosys synthesis/check, Icarus testbenches, and reference comparisons for
CPU traces and memory events. The PDK model is needed for the SRAM wrapper and ASIC top
simulations (see [development](development.md)). These regressions exercise the checked-in RTL;
target-brick integration status is tracked in [status](STATUS.md).

The four QDF listings and `usb_fs_capture` are explicitly classified as prerequisite-dependent,
not run against uninitialized SRAM/constant input or silently omitted. `usb_fs_stream_tx` is
separately classified as a model-only live-refill experiment: its dedicated Rust Brick suite
must pass, but no cached RTL trace equivalence is claimed. `sv-check` and both cocotb
wrapper variants require their dedicated suites, including normally opt-in real-PDK RTL tests.
The [QDF pin gate](../tiny_tapeout/test/run_qdf.sh) derives sources from the actual TT manifest,
checks preload and 512-byte live refill without hierarchical memory injection/readback, and covers
cancellation, committed-write retention, contention, output-direction changes and legacy isolation.
It also checks reset on the first/final IMEM low-byte edge, six legal width configurations and three
invalid host-width rejections. The USB capture suite loads firmware through the byte loader and
reads results through the serial host. Missing Icarus/PDK prerequisites fail these required gates.
The original three self-contained memory fixtures retain their instruction-derived event
expectations and exhaustive discovery guard. See [QDF](qdf.md) and the
[USB capture guide](../examples/usb_fs_capture.md).

The final full run passed **313 trace/event comparisons** at 200 cycles; the dedicated
prerequisite and model-only suites run in addition. The one-cycle smoke also passes. The cascade
and configured-ULPI focused runners remain explicit commands, not silently registered as general
trace comparisons. Configured ULPI passes 21 RTL/netlist/generated cases and ten config/mailbox
formal checks; eight mailbox X/Z variants and six cascade generated-equivalence pairs also pass.
The whole configured wrapper is not proven by those block-level formal checks. Supplementary
lint across all 33 standalone module tops passes 32; the existing diagnostic `br_etpu1` in
`br_etpu_corner.sv` still reports filename mismatch and a missing final newline. This is separate
from the passing standard production RTL gate.

Use `tb/tb_br_sram_arbiter.sv` for simultaneous requests, round-robin progress and tagged
responses. For target integration, check low/high CPU access order, invalid addresses, fabric
and eTPU access to the same SRAM, and contention. Functional benches do not establish physical
timing, connectivity or signoff.

## SRAM

`systemverilog/rtl/br_sram.sv` is a behavioral 64 × 16 single-port memory with registered read data.
`systemverilog/rtl/br_sram_macro.sv` wraps the IHP `RM_IHPSG13_1P_64x16_c2` macro; it maps `ce` to `A_MEN`
and `A_REN`, `we` to `A_WEN` and ties `A_DLY` high. The pinned CMOS5L LEF measures
236.8 × 64.36 µm. The arbiter returns the tagged response two clocks after the grant.

`tb/tb_br_sram_macro.sv` compares the wrapper using the PDK functional model against the
behavioral memory on randomized reads and writes. `cargo xtask lint-stubs` copies the tracked,
port-only template to `target/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv`; HDL checks invoke this task
before using it. The stub is not a functional or timing model.

## Tiny Tapeout

`scripts/tt_precheck.sh` stages `tiny_tapeout/` and `LICENSE` into `target/tt-build` by default,
following the RTL symlinks. It refuses to overwrite an existing build directory; use a fresh
`TT_BUILD_DIR` for a new build. `CONTAINER_ENGINE` selects Docker (default) or Podman.
See [development](development.md#tiny-tapeout-flow) for the commands and [physical
validation](STATUS.md#physical) for the required reports. Run precheck on the final streamout;
passing static config tests is not evidence of timing closure or precheck.

The current single-brick U flow is separate from the legacy `br_stage` capacity experiment:

```sh
python3 -B -m scripts.librelane.staged.physical_config all --pdk-root target/pdk
python3 -B -m unittest scripts.librelane.staged.test_physical_config
```

The generator creates four cascade variants with one SRAM, separate paired-nibble U regions and
hashed, immutable configuration. Use its `PhysicalClassic` factory rather than plain Classic;
run the process in a detached container without a container timeout. Fresh PDN, capacity,
legalization and outline checks gate progress. The [staged flow guide](../scripts/librelane/staged/README.md)
documents the factory and retained run evidence. Current-wrapper integration adds independent
first-origin displacement checks, connectivity-based helper ownership, fresh supply-grid checks
and optional actual-row whitespace reservation before CTS. None widens the 500/100 µm displacement
bounds or the 85% regional capacity limit.

Fresh production synthesis for the final host-enabled wrapper passes both enabled Yosys checkers
with **20,410 instances**, **316,647.9918 µm²** reported cell area, zero unmapped cells/check errors,
and no lint warnings or inferred latches. That area is not macro-inclusive physical occupancy.
Three-corner linked audits find the exact single SRAM and check **40,821 logical PG terminals**
with zero bad connections and zero warnings. These are synthesis/library/logical-power checks,
not physical PDN or STA. Their immutable source/tool/PDK/config evidence is in
`target/physical-audit/current-host-y-20261215/` and `current-host-z-20261215/`; the
[physical record](../scripts/librelane/staged/RESULTS.md) distinguishes them from historical runs.
The current-wrapper BK candidate completes routing and fill but fails integrated signoff: four
Magic markers, slow setup **−3.313411 ns**, and antenna/electrical violations. The separate BL
terminal export passes the **real pinned Tiny Tapeout precheck, 10/10 applicable checks**. Its
PDN/export changes are target-only; precheck success does not certify timing or production defaults.

Later candidates remove the four Magic markers in filled diagnostic geometry and retain native
routing DRC0, but do not obtain an accepted outer route because antenna repair still fails. CK
proves actual lower-metal protection for all five former CI offenders, then reports **six different
antenna violations** (five Metal3, one Metal2). Fresh extraction on that unfilled route has
**−0.801379 ns slow setup across five paths**, SRAM DIN7 slew **0.598861 > 0.595200 ns**, DOUT11
capacitance **0.068925 > 0.064 pF**, and clock fanout **9 > 8**. The separate sizing experiment's
improved estimates still need routing/extraction. Neither has accepted filled signoff or a
replacement precheck. Separate diagnostic results must not be combined into a signoff claim.
Exact source, tool, PDK, configuration, insertion-history and report evidence for each candidate is
indexed in the [physical record](../scripts/librelane/staged/RESULTS.md). Tool pins and acceptance
guards remain unchanged.

## SystemC model

`systemc/tests/brick_unit.h` covers the shared SRAM map, round robin, CPU loads and stores,
fabric configuration and a single-client eTPU job.

`cargo xtask systemc check` runs formatting, header-guard, lint and compiler gates.
`cargo xtask systemc test-compilers` builds and tests with g++ and clang++, each in its own build
tree, after checking the minimum versions (GCC 14 and Clang 19). The style is set by
`systemc/.clang-format`, and the checks by `systemc/.clang-tidy`. Neither tool runs on
`third_party/`, which holds vendored code.

The final native check passes Clang 23.1.5 formatting and warning-fatal lint, plus complete GCC
16.2.1 and Clang 23.1.5 builds/tests: 41 unit tests and 33 scenario configurations per compiler.
Clang 19.1.7 formatting/lint also pass. The full eight-row compiler matrix subsequently passed:
five accepted rows each execute all 74 cases (370 results), while Clang 17/18 and GCC 13 fail
both the version policy and actual compilation as expected. The restored image is explicitly
matrix-only, not the full development image. Exact compiler versions, commands, image/source
hashes and logs are in `target/workstream6-verification-20261215/HANDOFF.md`.

`cargo xtask compiler-matrix [row...]` checks that the version gate accepts exactly the compilers
that build the code. Run it on the host after the dev image is built. The optional row names are
`dev-gcc14`, `dev-clang19`, `clang17`, `clang18`, and `gcc13` through `gcc16`; the default runs all
rows. `scripts/compiler_matrix.sh` remains a compatibility wrapper. Each row runs in its own
container and reports three results: the version gate, the build without the gate, and the tests on
the built executables. A run fails when the three disagree, or when a row prints no result, so a
wrong minimum cannot pass silently. A run passes with either verdict, because a rejected compiler
is correct when it also fails to build.

| Row | Compiler | Verdict |
| --- | --- | --- |
| `dev-gcc14`, `dev-clang19` | the compilers of the dev image | accepted |
| `gcc14`, `gcc15`, `gcc16` | the official gcc images | accepted |
| `clang17`, `clang18` | clang installed into the dev image | rejected |
| `gcc13` | the official gcc 13 image | rejected |

The gcc rows download the gcc sources from ftp.gnu.org, and gcc 14 and later build the
`std::stacktrace` archive from them. The clang rows install packages with apt. Logs and
downloads go to `target/compiler-matrix`, which `cargo clean` removes.

### C++ conventions

The coding rules for the SystemC model are in [C++ and SystemC rules](../coding_rules/systemc_cpp23_rules.md).
The gates above check the parts that have a tool.

## Not covered

These checks do not cover board tests (see [Arty A7](arty_a7.md)). Other gaps:

- The SRAM macro itself. Simulation uses the PDK's functional core and lint uses a stub (see
  [SRAM](#sram)).
- Timing beyond the cycle checks. The worst path is known only after place and route (see
  [SRAM](#sram)).

Open items are listed in [STATUS.md](STATUS.md).

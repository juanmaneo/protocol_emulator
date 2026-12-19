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
| QDF/1 | `cargo test -p protocol_emulator --test qdf_host --test qdf_publisher --test qdf_codec --test qdf_receiver --test qdf_firmware --test qdf_preloaded -- --include-ignored` and `sh tiny_tapeout/test/run_qdf.sh` | host codec/receiver/driver, Brick firmware and production TT preload/live refill | exact bytes/CRCs/timing through public pins and typed uncertain-session errors |
| QDF board driver | `bash fpga/check_qdf_host.sh` | 1 Mbaud UART bridge, 10 MHz TT clock, actual manifest/IHP SRAM | native/mapped checks, 512 bytes/57 refills; no bitstream or real-board claim |
| USB FS CPU capture | `cargo test -p protocol_emulator --test usb_firmware_capture --test usb_firmware_tt_capture -- --include-ignored` | register-staged capture on the Rust Brick and 29 pin-only production TT/PDK vectors | exact raw slots/publication and host packet/error validation |
| USB FS streaming experiment | `cargo test -p protocol_emulator --test usb_firmware_stream_tx` | live-refill DATA0/DATA1 on the uncached Rust Brick | six tests pass; exact five-EX-clock memory service required, not production RTL |
| USB FS peripheral TX | `cargo test -p protocol_emulator --test usb_firmware_peripheral_tx -- --include-ignored` | CPU GPIO feeder plus explicit external serializer/FIFO | production TT/PDK pins, safe underrun/abort and native/mapped/generated comparisons |
| USB3 operation | `cargo test -p protocol_emulator --test usb_superspeed_port --test usb_superspeed_endpoint --test usb_superspeed_power` | downstream Gen1 packet/header/burst processing, retries and power deadlines | public API and actual-completion accounting; not complete LTSSM/PHY |
| USB4 host operation | `cargo test -p protocol_emulator --test usb4_wire --test usb4_wire_credits --test usb4_configuration --test usb4_discovery --test usb4_notifications --test usb4_path --test usb4_management` | wire integrity/credits, observed topology, request ownership and bounded lifecycle | public response-driven checks; no physical-controller/compliance claim |
| USB4 sideband symbols | `cargo test -p protocol_emulator --test proto_usb4_sb` | TX/RX symbol framing, bit order, exact timing, idle gaps and bad-Stop recovery | four tests pass; logic-level symbols only, not transactions, PHY or electrical compliance ([scope](usb4_sideband.md)) |
| Cascade edge | `sh scripts/check_multi_brick_edge.sh` | connectors, 1/2/3 real bricks, coordinated stalls/traps and supervisor | exact-once retirement, held responses, RTL/netlist/generated equivalence; no rollback of committed halfwords |
| Cascade board inventory | `sh fpga/check_cascade_board.sh tools` | explicit Vivado/part/JTAG target prerequisites | read-only availability check; no board implementation/programming claim |
| ULPI FS/LS transport | `sh scripts/check_usb_ulpi_fs_frontend.sh` | standalone RTL and synthesized netlist; see [interface](usb_ulpi.md) | warning-free lint/synthesis and identical public-port scoreboard |
| ULPI packet buffer | `sh scripts/check_usb_ulpi_fs_packet_buffer.sh` | two same-clock slots per direction at capacities 1, 2, 3, 5 and 128 | RTL/netlist public-port scoreboard; generated Veryl also checked when its tools are available |
| Configured ULPI CDC | `sh scripts/check_usb_ulpi_integration.sh` | FS/LS PHY configuration, dual-clock mailboxes, configured link | RTL/netlist/generated comparisons, ten config/mailbox formal checks; not physical CDC or whole-wrapper formal signoff |
| ULPI FS bulk | `sh scripts/check_usb_ulpi_bulk.sh` | CRC-checked transactions, retries and packet ownership | native/mapped/generated comparisons at all supported packet sizes |
| ULPI enumerating FS device | `sh scripts/check_usb_ulpi_device.sh full` and `sh scripts/check_usb_ulpi_device.sh reset` | EP0, VBUS attachment, valid reset detection and ordered cancellation | native/mapped/generated public records and parameter rejection; no electrical/suspend-current claim |
| Spade brick/cascade | `python3 spade/test/check_brick.py --help` | full production clients, functional IHP SRAM, signed eTPU and actual coordinated chain | native/Spade plus independent Hardcaml replay and mutations |
| Spade linear-chain matrix | `scripts/check_spade_topology.sh` | real production chains at BRICKS=1,2,3 by default | exact 705,390/1,135,950/1,566,510 aggregate known-output comparisons; missing, zero, duplicate, malformed or aggregate-drifted counts at default widths fail; no arbitrary-topology claim |
| Spade four-state characterization | `scripts/test_spade_four_state.sh` | 128 fully known control cases and 896 not-fully-known control/select cases with binary data | known cases match; combinational procedural if/case mismatches (384/576) remain explicit limitations; sequential control flow and general equivalence are not established |
| FPGA loader/OLED simulation | `sh fpga/check_arty_a7_reload.sh` | loader RTL/netlist and full Arty/OLED bench with Verilator >= 5.054 | six loader scenarios, two OLED images and reload interlock; `cargo xtask fpga-test` is the slower Icarus alternative |
| FPGA synthesis | `cargo xtask fpga-synth` (or `scripts/fpga_synth.sh`) | SystemVerilog for the Arty A7-35T | Verilator lint and Yosys `check -assert` pass |
| FPGA implementation | `VIVADO_ROOT=... cargo xtask fpga-vivado` (or `scripts/fpga_vivado.sh`) | hierarchical Yosys netlist for the Arty A7-35T | Vivado: DRC report written, 100 MHz setup timing met, bitstream written only then |
| HDL compile/lint | `cargo xtask hdl-check` (or `scripts/hdl_check.sh`) | generated Veryl and supported Spade modules | warning-free build and lint |
| Veryl generation/prefixes | `scripts/test_veryl_checks.sh` | formatted source parity, four-state prefixes, parameter guards and named hierarchy | exact public-port results, diagnostic-free compilation and mutation detection |
| Veryl simulation | `scripts/test_veryl_brick.sh` | eight directed comparisons of the checked-in RTL and generated Veryl | exact four-state traces, independent expected results, 3/3 mutants detected |
| Physical flow contracts | `python3 -B -m unittest discover -s test -p 'test_*physical_config.py'` | checked-in macro views, placements, supplies and focused harnesses; optional PDK consistency | all core tests pass; optional PDK test explicitly skips if absent |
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
- `crates/protocol_emulator/tests/bit_rates.rs`: the UART, SPI, I2C and USB examples give the same
  trace at 2, 4 and 8 slices, with the cycles per bit listed in [rate_ceiling.md](rate_ceiling.md).
- Public-contract suites exercise defaults, arbitration, Full-Speed/High-Speed endpoints,
  firmware errors, Polling transitions and USB4 routing without private-item access or production hooks.

`cargo xtask coverage` still requires **100% lines, regions and functions**. Its independent
source-completeness check parses absent files with `syn`: truly non-executable declarations,
re-exports and constant tables need no LLVM record; functions, closures, async bodies, macros and
opaque attributes do. Parse errors retain their source context, and nested runtime bodies cannot
hide inside constant/type syntax. `cargo test -p xtask --test coverage` checks this public API.

The complete workspace gate passes on the committed tree with the carry-independent zero path:
`cargo fmt --check`, warning-fatal `cargo clippy --all-targets`, **1,207 host tests**, the six Marlin
tests on the GNU target, and the three normally ignored production integrations run explicitly
(QDF preload, USB TT capture and peripheral TX). Total: **1,216 passed, zero failed**. The
unchanged `cargo xtask coverage` measures **100% lines, regions and functions in 56 source files**.
This is line, region and function coverage, not branch or MC/DC coverage.

Clippy and the Marlin tests run in the dev image, because Marlin builds its pinned Verilator with
the pinned Flex C++ header, which matches Debian's Flex 2.6.4 and not Flex 2.6.10 (the host's
scanner defines a one-argument `yyunput` that the pinned header declares with two). The other
gates run on the host as well as in the image.

The USB3 scheduling fixes from independent review (unsent LGO rechecks current readiness and
drains new work; the pending-header timer starts only for connector-completed headers; LBAD
suspends it until an eligible replay of the oldest retained header completes) and the USB4
corrections (Lane IFC/EFC matching, paired-DW v2 path teardown and pending accesses, reserved
priority zero) are covered by public regressions in this gate.

## Python and physical-tool integration

The full Python gate runs `ruff format --check .`, `ruff check .`, strict mypy with explicit
package bases, syntax compilation, and pytest across `fpga`, `ocaml/transpiler/test`, `scripts`,
`spade/test`, `test` and `veryl/test`. The fresh 2026-12-19 run with the pinned requirements passes
**372 tests and 1,806 subtests**, with **15 skips**, Ruff on all 87 Python files and strict mypy on
39 source files. The skips remain explicit and are not physical validation. The QDF script's
supplementary ShellCheck finding was subsequently fixed by explicitly requiring Bash for its
resource-limit builtins; Bash syntax, ShellCheck and its pin-level runner pass.

The optional physical tests use actual restored bridge states and freshly generated real-design
pin abstracts, not historical hardened outputs; passing them does not establish physical signoff.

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
Hardcaml groups; the separate transpiler regression now has **11 suites**. These counts were
recorded on an earlier run whose artifacts were removed on 2026-12-16. The measured scope is the
software model and Hardcaml, not 100% instrumentation of the transpiler.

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
incomplete trace does not count as detection. These results were recorded on an earlier run
whose artifacts were removed on 2026-12-16; `scripts/test_hardcaml_brick.sh` reproduces them.
RTL-only link observations and Hardcaml-only event outputs are outside the eight-field
comparison; this is finite functional validation, not formal equivalence or physical timing
validation.

### OCaml SystemVerilog transpiler

The transpiler in `ocaml/transpiler` parses a bounded SystemVerilog subset and emits Veryl or
Spade through separate backends; see [README](../README.md#implementations) for why those HDLs
are used. Constructs outside the documented lowering contract return explicit errors. Accepted
constructs can still have measured semantic limits: in particular, Spade combinational procedural
`if`/`case` unknown-control selection can lower to a mux instead of native four-state control flow.
Edit the RTL, not the generated HDL sources.

Spade translates the full production CPU/eFPGA/eTPU/arbiter brick and bounded coordinated
linear chains. The explicit CLI `--ihp-sram` binding implements the functional IHP 64 × 16
contract; warning-fatal hierarchy checks require one actual SRAM and all real clients per brick.
The final single-brick run covers **201,900 public-output comparisons** across directed and four
seeded scenarios with independent Hardcaml replay. The separate chain matrix retains exact
one/two/three-brick counts, including no-NOP OUT-to-WAIT feedback, asymmetric contention,
traps/reset and halfword assertions, as detailed below. Three CPU/fabric/eTPU mutations must be
detected in the full-brick gate.

`python3 spade/test/check_brick.py --help` describes the gate and tool arguments. Separate SRAM
contract tests perform **1,090 comparisons**; signed eTPU checks run **256 jobs**, **4,353 native
comparisons** and **512 independent results**. `check_cpu.py` retains **42,246 comparisons and
288 arithmetic programs** at 2/3/8 nibbles. `check_canonical.py` retains **65,752 nibble, 30,454
instruction-memory and 2,048 wide/process comparisons**. All 11 transpiler suites and emitted
19-file production closure pass. The brick, cascade, mutation, SRAM and eTPU results, and passing
`check_cpu.py`/`check_canonical.py`, were rerun on commit `32cb1ef`; the `check_cpu.py`/
`check_canonical.py` counts, suite count and closure were recorded on an earlier run whose
artifacts were removed on 2026-12-16.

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

Production lowering includes enum/sequential-case clients, bounded dynamic packed writes/loops,
signed eTPU arithmetic, ascending unpacked storage and cascade output concatenations. General
signed dynamic indices/widening remain fail-closed. X/Z-control equivalence is outside the
measured contract, with explicit combinational procedural `if`/`case` mismatches characterized
below; production integration is not arbitrary-language or arbitrary-topology proof.
See the [validation limits](../ocaml/transpiler/VALIDATION.md#current-first-lowering-blockers).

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

The focused four-state and linear-chain runners extend that evidence without turning it into a
general equivalence claim. `scripts/test_spade_four_state.sh` checks 128 fully known control
cases and characterizes 896 cases where `control` or `select` is unknown; data stays binary.
Its `always_comb` procedural `if`/`case` respectively retain **384/576** native-versus-Spade
mismatches, while the fixture observes zero ternary/direct-single-bit mismatches. Sequential
control flow is not characterized. `scripts/check_spade_topology.sh` checks real linear chains
at one, two and three bricks with exactly **705,390**, **1,135,950** and **1,566,510** aggregate
known public-output comparisons. It rejects zero, missing, duplicate, malformed or
aggregate-drifted default counts; custom widths are positive-count smoke checks, not retained
coverage proofs. Neither gate
establishes arbitrary-topology or general X/Z equivalence. See
[`spade/test/README.md`](../spade/test/README.md#bounded-linear-chain-matrix) for commands,
provenance and artifacts.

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
all production inputs, including the TT wrapper outside `systemverilog/rtl/`. Literal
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

### Simulator provenance

The generated variable-input control tests expose upstream Icarus issue **#1730** in the pinned
13.0 release: an `input var` is incorrectly coerced to inout. Validation uses the paired compiler/
runtime built from exact release commit `dfeee909ed9f20b4870dd93423156c0170c0e1ff`, with upstream
fix `708c77e540732adcef08506aee97e9005902c7bf` backported and explicitly labeled
`v13_0+input-var-708c77e54073`. No HDL warning policy was changed. Do not describe this as an
unmodified 13.0 pass.

The dev image and CI build this pair with the same installer,
[`scripts/iverilog/install.sh`](../scripts/iverilog/README.md); the image puts it in
`/opt/iverilog`, ahead of LibreLane's unpatched copy. `check.sh` runs on every install: the
unchanged upstream #1730 regression, 40 four-state/signed/two-state input checks, the genuine
net-coercion warning and a freshly built VPI module. CI also loads cocotb through the installed
pair. Upstream validation of the same patch passed **3,013** compiler/runtime cases, **284**
Python cases and **76** configured VPI cases. Nine unsupported optional legacy PLI-1 tests are not
claimed passing. Both clean release and backport retain an existing negative-diagnostic gap for
an invalid procedural write to an input variable; no valid production design relies on that.

Before the reset-only update, `test-veryl-checks`, `hdl-check`, full `sv-check` and the 493-cycle
brick/mutation gate passed on the final coordinated core. After reset regeneration, `hdl-check`
and affected native/generated/mapped tests pass: **180,763 public records per implementation**
across device/PHY cases and **28** native/generated invalid-threshold rejection cases. Mapped
device binaries were hash-verified and rerun, not rebuilt in this last generated comparison;
the native owner separately rebuilt its complete native/mapped gate. Only the two expected
counterparts changed; other production sources/outputs match the previous audit. These results
were recorded on an earlier run whose artifacts were removed on 2026-12-16. On commit `32cb1ef`,
full `cargo xtask sv-check` (321 runs match Rust), `test-veryl-checks` (42 sources) and
`test-veryl-brick` (493 cycles, 3/3 mutants) pass.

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

The four QDF listings, `usb_fs_capture` and peripheral-assisted `usb_cpu_tx` are explicitly classified as prerequisite-dependent,
not run against uninitialized SRAM/constant input or silently omitted. `usb_fs_stream_tx` is
separately classified as a model-only live-refill experiment: its dedicated Rust Brick suite
must pass, but no cached RTL trace equivalence is claimed. `sv-check` and both cocotb
wrapper variants require their dedicated suites, including normally opt-in real-PDK RTL tests.
The [QDF pin gate](../tiny_tapeout/test/run_qdf.sh) derives behavioral sources from
`tiny_tapeout/behavioral_sources.f`; physical builds use the soft `info.yaml` list plus `MACROS.vh`
views. It checks preload and 512-byte live refill without hierarchical memory injection/readback, and covers
cancellation, committed-write retention, contention, output-direction changes and legacy isolation.
It also checks reset on the first/final IMEM low-byte edge, six legal width configurations and three
invalid host-width rejections. The USB capture suite loads firmware through the byte loader and
reads results through the serial host. Missing Icarus/PDK prerequisites fail these required gates.
The original three self-contained memory fixtures retain their instruction-derived event
expectations and exhaustive discovery guard. See [QDF](qdf.md) and the
[USB capture guide](../examples/usb_fs_capture.md).

The last completed full run passed **321 trace/event comparisons** at 200 cycles on the final
coordinated core, with dedicated prerequisite/model-only suites in addition. One-cycle smoke
passed. The reset-only follow-up has fresh affected-device and `hdl-check` results, but the last
full RTL rerun stopped at the disk guard; see [simulator provenance](#simulator-provenance).

Cascade tests include no-NOP OUT-to-WAIT at 1/2/3 ranks, asymmetric memory/eTPU/eFPGA stalls,
retained responses, exact request counts and a 24-offset partial-halfword abort sweep. Older
MEM/WB/OUT retire once during an EX stall; shared trap/reset veto remains. Abort does not undo
an SRAM halfword already granted. Generated comparisons and the Spade chain exercise the same
public stimulus. Configured ULPI retains its ten config/mailbox formal checks; these do not
prove whole-wrapper or physical CDC safety. The autonomous device's full native/mapped runner
passes 11 device variants and 13 matching trace pairs (**181,146 rows**) plus 28 reset-parameter
rejections. Four required device mutations are detected.

Standalone-top lint now passes all **41** native tops. The diagnostic `br_etpu_corner` module
matches its filename and has a final newline; a thin `br_etpu1.sv` compatibility wrapper preserves
the old top. Public-port and blackbox-flattening checks verify compatibility, not physical
qualification of that diagnostic.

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

Current candidate D, 2026-12-19: the hardened snapshot records source commit
`919814f4f6c18f204e4b9d58df544a212323b3da` (Tiny Tapeout tools `53ac72e4`, LibreLane 3.1.0.dev8,
PDK `e73adb4045731ddec21634146d536380057f6a26`). The pinned submission precheck passes 10/10
applicable checks.

| Check | Result |
| --- | --- |
| Setup WNS, slow / typical / fast corner | +0.120300 / +3.008232 / +4.707256 ns at 10.4 ns; TNS 0 |
| Hold WNS, slow / typical / fast corner | +0.470778 / +0.206432 / +0.047413 ns; TNS 0 |
| Routing DRC, Magic DRC, standard KLayout DRC | 0, 0, 0 |
| LVS, antenna, power grid | clean, 0 violating nets, 0 violations |
| Max slew, max capacitance, max fanout | 0, 0, 0 |
| Tiny Tapeout precheck | 10/10 applicable checks pass |
| IHP maximal KLayout DRC | Deep: **11 `NW.d` errors**; controlled `NW.d`-only flat: 0; unresolved |
| Detailed-route unsupported enclosure warnings | 7 `DRT-0349`; unresolved |
| Gate-level cocotb on candidate D | 2 passed, 0 failed, 1 prerequisite skipped in the isolated run |

Using the same candidate-D GDS, top cell and `NW.d`-only deck, KLayout reported **11 errors in deep
mode** (`target/maximal-drc-deep-20261219i/`) and **zero in flat mode**
(`target/maximal-drc-flat-20261219i/`). Only `NW.d` was run in this controlled comparison; a full
all-rule flat maximal run has not been performed. This mode/hierarchy-dependent discrepancy is
unresolved, and flat zero is neither a signoff pass nor a waiver. The odd-polygon diagnostic was
inconclusive: deep mode rejected `odd_polygons` and requested `deep_reject_odd_polygons`, so that
check did not execute. The official deep-mode report remains open for KLayout/IHP/foundry
disposition.

The 11 maximal-deck markers occur at six `N`/`FS` row-coverage mismatches around macro halo cuts,
but exact GDS inspection also identifies fill, decap and functional-cell adjacency. Row mismatch is
not a proven root cause. Coordinates and the row-pair report are recorded in
[RESULTS.md](../scripts/librelane/staged/RESULTS.md). An isolated diagnostic trims those six ODB row
pairs to common coverage, removing 4,217 empty sites without moving placed instances. It does not
update the GDS or prove the errors fixed. Bounded ±1/±2-row macro shifts found no zero-mismatch
variant; SRAM ±1 row reduced the report to four pairs and 1,509.600 µm, but was not run through
maximal DRC. PDK-only flat-DRC matrices under `target/nw-d-align-20261219i/` reproduced every
original marker and eight additional errors from truncated local context. Because full-chip flat mode
reports zero, these local reproductions are context-dependent and do not prove a physical root cause.
Bounded X shifts and single-spacer substitutions gave no general correction, and all 314 non-baseline
width-preserving sequences of up to three spacers retained the original marker error. The trim is not
in the pinned Tiny Tapeout flow: its `tt_tool.py` calls stock LibreLane from JSON, and the reviewed
configuration path has no supported post-`CutRows` Tcl hook. Therefore no production geometry change
is presently justified and no maximal-deck pass is claimed. Any future supported geometry/flow
correction must be carried through a fresh complete implementation and rerun against the maximal deck.

The top places the eight nibbles, the instruction memory, the eFPGA and the eTPU as hardened
blocks at fixed origins next to the SRAM ([physical placement](architecture.md#physical-placement)).
The candidate's small positive slow-corner margin remains sensitive to critical-path changes. A
fresh isolated candidate-D run used the matching submission/final netlist (SHA-256
`248b7bca1baae0b35890b4f4734d9a8e3e19a0a1bff7cf8f130d219678fdc8b1`), pinned Icarus and the project
PDK. Explicit `make -B sim GATES=yes` completed with two passes, no failures and one skipped
prerequisite test. The isolated tree omitted unrelated SRAM tests, so a default recursive `make`
was not a valid completion criterion and is not claimed as a pass.

The gate-level run needs the PDK SRAM models and the blocks' `.nl.v` netlists; `test/Makefile`
adds both. The paragraphs below are earlier candidates, kept as history.

The seven detailed-route `DRT-0349` warnings occur while OpenROAD reads the technology LEF, before
design data. They correspond one-for-one with the legacy `ENCLOSURE` statements for `Cont` (one),
`Via1` (two), `Via2` (one), `Via3` (one) and `TopVia1` (two). OpenROAD reports that it skips the
resulting no-`CUTCLASS` `LEF58_ENCLOSURE` rules. These are tool/rule coverage limitations, not
net-specific violations attributable to a placement change. They remain an open verification gate,
not a waiver or a clean routing-rule result.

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
not physical PDN or STA. They were recorded on an earlier run whose artifacts were removed on
2026-12-16; the [physical record](../scripts/librelane/staged/RESULTS.md) distinguishes them
from historical runs.
The current-wrapper BK candidate completes routing and fill but fails integrated signoff: four
Magic markers, slow setup **−3.313411 ns**, and antenna/electrical violations. The separate BL
terminal export passes the **real pinned Tiny Tapeout precheck, 10/10 applicable checks**. Its
PDN/export changes are target-only; precheck success does not certify timing or production defaults.

The latest **CO four-helper** candidate preserves the repaired local geometry and qualifies the
same exact ODB with **native routing DRC0, antenna0, connected VPWR/VGND and complete-history
origin/ownership/capacity/placement audits**. Fresh extraction/three-corner STA has **zero slew,
capacitance, fanout, hold or partial-annotation violations**. Setup still fails: slow WNS
**−0.513560 ns**, at the CPU zero flag plus four wrapper outputs. Three former failing output
paths now pass. Original displacement remains **30.24/37.8 µm**, within unchanged 500/100 µm
bounds. Default-mode sequential equivalence to the frozen physical RTL proves **8,731 points,
zero unproven**, with all 17 canonical source hashes checked.

This is **not filled signoff or precheck**: fill, foundry DRC/LVS and fresh precheck were not run
on this candidate because setup fails. Pin-swap diagnostics that failed restoration are explicitly
disqualified. The experimental route planner was never promoted into production hooks because
of its lint issues, and its copy under `target/` was removed. Further exports stopped at the 30 GiB disk floor. These CO
results were recorded on an earlier run whose artifacts, including the candidate receipt, were
removed on 2026-12-16.
The [physical record](../scripts/librelane/staged/RESULTS.md) preserves separate source/tool/PDK/
configuration/history evidence. No old BL precheck or unrelated ECO estimate is combined with
this candidate; acceptance guards remain unchanged.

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
matrix-only, not the full development image. These results were recorded on an earlier run
whose artifacts were removed on 2026-12-16; `cargo xtask systemc test-compilers` and
`cargo xtask compiler-matrix` reproduce them.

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

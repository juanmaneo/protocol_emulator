# Verification

The reference is the trace format in [isa.md](isa.md#6-trace-format). The checks run in the dev
container (see [development.md](development.md)), in the order a change should pass them.

| Check | Command | Covers | Gate |
| --- | --- | --- | --- |
| Rust tests | `cargo test` | ISA, pipeline, CLI, examples, protocol models, brick model | all pass |
| Workspace Rust tests | `cargo test --locked --workspace --exclude hw_marlin` | all non-hardware Rust crates | all pass |
| Rust coverage | `cargo xtask coverage` | `crates/protocol_emulator/src/` | 100% lines, regions and functions |
| Partitioner tests | `cargo test -p partitioner` | placement, cost and search on the grid in [architecture.md](architecture.md) | all pass, clippy clean |
| OCaml tests | `cd ocaml && dune test --force` | ISA, slices, pipeline, CLI | all pass |
| OCaml coverage | `scripts/coverage_ocaml.sh` | `src/`, `bin/`, `hardcaml/src/` and `hardcaml/bin/`, except `hardcaml/src/ports.ml` | 100% of every file and the project, no zero-count point |
| Cross-model traces | `cargo xtask diff-traces [cycles]` (or `scripts/diff_traces.sh`) | Rust, OCaml, Hardcaml and SystemC, for programs without LD or ST | stdout, stderr and exit status identical to Rust |
| xtask tests | `cargo test -p xtask` | command dispatch, generated files, coverage policy and trace comparisons on scratch repositories | all pass |
| SystemC format | `make -C systemc format-check` | `systemc/` C++, not `third_party/` | clang-format reports no change |
| SystemC headers | `make -C systemc header-guards` | project headers | `#pragma once` in every header, no `#ifndef` guards |
| SystemC lint | `make -C systemc lint` | `systemc/` C++, not `third_party/` | clang-tidy, every warning is an error |
| SystemC tests | `make -C systemc test` | unit tests and scenario traces | all pass |
| SystemC compilers | `make -C systemc test-compilers` | `test` with g++ and clang++ | both pass, at or above the minimum versions in `systemc/Makefile` |
| Compiler matrix | `scripts/compiler_matrix.sh` | the version gate against gcc 13 to 16 and clang 17 to 19 | the gate, the build and the tests agree in every row |
| eTPU Rust model | `cargo test --locked -p etpu` | cycle model, operation parser and signed/wrap boundary cases | all pass |
| eTPU RTL with Marlin | `cargo test --locked -p hw_marlin --test etpu --target x86_64-unknown-linux-gnu` | eTPU RTL versus Rust model through Marlin and Verilator | every cycle matches |
| RTL | `scripts/sv_check.sh` | every RTL module and testbench, see [SystemVerilog](#systemverilog) | lint, synthesis check, identical traces, and all testbenches pass |
| FPGA OLED simulation | `scripts/fpga_test.sh` | full SSD1331 command and pixel stream from the Arty top | Icarus decodes every OLED byte and both refreshes |
| FPGA synthesis | `scripts/fpga_synth.sh` | SystemVerilog for the Arty A7-35T | Verilator lint and Yosys `check -assert` pass |
| FPGA implementation | `VIVADO_ROOT=... scripts/fpga_vivado.sh` | hierarchical Yosys netlist for the Arty A7-35T | Vivado: DRC report written, 100 MHz setup timing met, bitstream written only then |
| HDL compile/lint | `scripts/hdl_check.sh` | generated Veryl and supported Spade modules | warning-free build and lint |
| Veryl full brick | `scripts/test_veryl_brick.sh` | eight full-brick RTL/Veryl simulation cases with caches, fabric and all eTPU ports | exact four-state traces, independent expected results, 3/3 mutants detected |
| SRAM flow contract | `python3 -B -m unittest discover -s test -p test_physical_config.py` | production SRAM views, placements, supplies and mutation checks; optional PDK consistency | all core tests pass; optional PDK test explicitly skips if absent |
| Rotation pin contracts | `python3 -B -m unittest discover -s scripts/librelane/rotatable -p 'test_*.py'` | exact-once pin coverage, rotated side classes, corner connectivity | tests pass; production mapping differences remain explicitly reported |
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
- `crates/protocol_emulator/tests/brick.rs`: the brick model (`src/brick.rs`): the CPU's data memory in
  bridge SRAM, eTPU jobs, and the eFPGA with its serial client.
- `crates/protocol_emulator/tests/brick_cli.rs`: the `--brick` path against `--slices 8`. A program
  without LD or ST gives the same trace; one with them gives the same events in the same order.
- `crates/protocol_emulator/tests/proto_*.rs`: one file per protocol, checked cycle by cycle
  (see [protocols.md](protocols.md)).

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

The OCaml tests are in `ocaml/test/test_cpu.ml`. The harness is custom, with no external
framework. They cover the same behaviour as the Rust tests, and the CLI through a subprocess run
of the native binary.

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

### OCaml SystemVerilog transpiler

The transpiler in `ocaml/transpiler` parses a bounded SystemVerilog subset and emits Veryl or
Spade through separate backends; see [README](../README.md#implementations) for why those HDLs
are used. Unsupported constructs return explicit errors rather than silently changing semantics.
Edit the RTL, not the generated HDL sources.

Spade covers the unsigned combinational ALU and the leaf memories `rtl/br_sram.sv` and
`rtl/pe_instruction_memory_bank.sv`; it is **not a full-core or full-brick translation**.
Sequential lowering supports default parameters, `$clog2`, constant size casts, one rising-edge
input clock, nonblocking whole-scalar/whole-word assignments and nested `if`/`else`. Old-state
reads, holds and last-assignment priority are preserved. Zero-based packed/unpacked word arrays
have 1–1024 entries and 1–60-bit words; dynamic indices must exactly address power-of-two depths
≥2. Bounded ascending generate loops may contain clocked processes owning disjoint words.
Parameter overrides, sequential hierarchy, multiple clocks/asynchronous resets, blocking/partial
writes, initialization, sequential `bit` signals, overlapping process drivers, whole-array
operations and unsupported operators/shapes fail explicitly.

`scripts/test_spade_alu.sh` regenerates and checks the ALU. The separate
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
opam exec -- dune build ./transpiler
opam exec -- dune runtest ./transpiler
```

The Veryl backend also generates the ALU and these memory modules, independently of the Spade
lowering. The memory runner does not touch Veryl output or invoke `hdl_check.sh`. To check the
existing Veryl project separately, from `veryl/`, run `veryl fmt --check`, `veryl check` and
`veryl build`.

### Veryl full-brick simulation regression

`scripts/test_veryl_brick.sh` builds the checked-in Veryl sources in an isolated scratch project
and runs the production RTL and generated SV in separate Icarus elaborations with identical
stimuli. The eight cases cover CPU loads/stores, L1/L2/L3 hits, eFPGA serial configuration and
routing/LUTs, every eTPU through both operand ports, repeated jobs, snoop invalidation and traps.
All 37 trace fields, including X/Z, must match across 11,712 paired cycles; both implementations
must independently satisfy expected-result and activity checks. Mutating a CPU read bit, an
eFPGA route and MAC arithmetic must each produce a public-output mismatch after successful
compilation and a complete simulation trace. The regression was rerun successfully on 2026-12-11.

This is directed simulation, not formal equivalence. It uses default standalone parameters and
a shared functional SRAM model; linked bricks, arbitrary programs, simultaneous-job contention,
PDK timing and physical signoff are not proven. See [`veryl/test/README.md`](../veryl/test/README.md)
for scenarios, four-state semantics, timeouts and retained artifacts. Veryl may be selected with
`VERYL=target/tools/bin/veryl`; the runner also discovers that repository-local compiler itself.

## Cross-model traces

`cargo xtask diff-traces` runs the Rust, OCaml, Hardcaml and SystemC CLIs on every
`examples/*.hex` without LD or ST for 200 cycles with the input pins 00, 02, A5 and FF. Rust is
the reference. The traps in `trap.hex` are included, so the trap message and status are compared too.
An optional cycle count overrides 200 (`cargo xtask diff-traces 400`). The existing
`scripts/diff_traces.sh` remains available while real OCaml/Hardcaml parity is verified in an
environment with their dependencies. The Rust port has scratch-model tests for stdout, stderr,
exit status, missing executables, pin inputs and skipped memory programs. It fails immediately
when a model cannot be started; mismatch details are line-based rather than shell `diff` output.

Programs with LD or ST (`mem_rw.hex`) are compared by events, not cycles ([isa.md section 6.1](isa.md#61-events)), and the rule is in [section 8](isa.md#8-not-modelled). The OCaml, Hardcaml and SystemC models do not model memory. They refuse any load or store word with exit status 1, and the message names the word. `scripts/diff_traces.sh` skips them. `scripts/sv_check.sh` compares the events that `tb/tb_pe_mem_run.sv` prints on the 32-bit CPU memory port with `protocol_emulator --slices 8 --events`, and runs the Tiny Tapeout top on them, which must write nothing to stderr.

## SystemVerilog

Run these from the repository root in the dev container:

- `scripts/sv_check.sh` runs the checks listed below on `rtl/`, `tb/` and `tiny_tapeout/`. It runs
  200 cycles by default. Every tool warning fails the run: Verilator and Yosys (`-e '.*'`) exit
  nonzero on a warning, and the output of `iverilog`, `vvp` and `cargo build` must not contain
  `warning` or `sorry`.
- `scripts/fpga_test.sh`: the Icarus test of the Arty top level. See
  [Build and test](arty_a7.md#build-and-test).
- `scripts/test_spade_alu.sh`: builds the OCaml transpiler, compiles the generated Spade and checks
  it against the SystemVerilog ALU for all 4096 input combinations in `spade/test/tb_alu.sv`. See
  [OCaml SystemVerilog transpiler](#ocaml-systemverilog-transpiler).
- `scripts/test_spade_memory.sh`: regenerates the two Spade leaf memories and compares them against
  parameterized RTL using the generic SRAM and instruction-bank benches in `spade/test/`. Every
  tool must be warning-free and each seeded simulation must print its explicit PASS; see
  [memory co-simulation](../spade/test/README.md).

Sources carry no `timescale`, to match the Tiny Tapeout template. Icarus gets its default time unit
from `scripts/timescale.f` through `iverilog -c`. The SRAM macro and bridge compiles put
`scripts/timeunit.sv` first, so the PDK models (`timescale 1ns/10ps`) come last. These compiles are
warning-free under `sv_check.sh`; the PDK files are not edited.

The checks that `sv_check.sh` runs:

1. No `negedge` in `rtl/`, `tb/` or `tiny_tapeout/`. Every state change is on the rising edge of
   `clk`, so the netlist matches the RTL without a falling-edge timing path.
2. Verilator lint with `-Wall`, for the core, wrapper and `pe_cpu32` (the core at eight slices),
   `br_efpga`, `br_sram`, `br_sram_arbiter`, `br_efpga_client`, `br_sram_macro` and `br_bridge`
   (bridge/macro modules against the macro lint stub), `br_cache`, `etpu` at accumulator widths
   32, 8 and 24, `etpu_port`, `etpu_dual`, `br_etpu_grid`, `pe_cache`, `pe_cache_bridge`,
   `pe_cache_hier` and `br_brick`.
3. Yosys `synth` followed by `check -assert`, which fails on structural problems such as
   multiple drivers or combinational loops. It runs on the linted RTL modules except `br_sram`,
   `br_sram_macro`, and the extra eTPU parameter configurations: those are linted only (`br_sram`
   is synthesized inside `br_efpga`); `etpu` is synthesized at its default `ACC_W = 32`.
4. Icarus Verilog simulation of the core testbench (`tb/tb_protocol_emulator.sv`) and the
   wrapper testbench, on every example without LD or ST and the same pin patterns as the
   cross-model traces. The core's stdout and stderr must match the Rust CLI byte for byte. The
   exit status is inferred from stderr, because `vvp` always exits 0. The wrapper, which wraps the
   full brick, loads the program through its byte loader, and its stdout must match
   `protocol_emulator --slices 8`. A program with LD or ST is only run, and must write nothing to
   stderr. The eight-slice `pe_cpu32` testbench must print `PASS`, and traces for every example
   without LD or ST and every pin pattern must match `protocol_emulator --slices 8`. Without
   `+HEX`, its directed checks exercise cross-byte carry/borrow and shifts, full-width zero flags,
   Q, branches, `IN`/`LDI` extension and low-byte `OUT`; trace comparisons check visible outputs,
   not internal state.
5. Icarus simulation of the bridge testbench (`tb/tb_bridge.sv`). It loads an XOR configuration
   into the fabric, checks all four input pairs, then loads a configuration that uses the
   fabric's internal ports (a registered LUT reading `int_in[0]`, `int_in[1]` routed to an
   external output, and LUTs and an internal input routed to all three `int_out`) and checks it
   over all 16 input combinations. It then writes and reads back one SRAM word. It must print
   `PASS`.

6. Icarus simulation of the eTPU testbench (`tb/tb_etpu.sv`) on every
   `crates/etpu/tests/vectors/*.ops` at `ACC_W = 32` and every
   `crates/etpu/tests/vectors/acc24/*.ops` at `ACC_W = 24`. The Rust CLI writes operations and
   expected `{valid, data}` words with `--hex`; the testbench must match every clock. These vector
   sets cover matmul, INT8 extremes, ReLU, and 24-bit wrap. The 32-bit accumulator wrap (133,200
   streams) remains checked by the Rust model and Marlin tests.

7. Icarus simulation of the wired bridge testbench (`tb/tb_br_bridge.sv`), with `-DFUNCTIONAL`
   and the PDK's macro models from `target/pdk`. It checks that reset blocks grants and
   responses, then loads a fabric configuration that computes an XOR and also drives the eFPGA
   client on arbiter client 3: pins feed the command bit, `shift` (gated by `busy`) and a
   registered `go`, and `busy` and `rsp_bit` are routed back to pins. Client 3's traffic is
   built bit by bit through the fabric. All four clients then write at once and read at once,
   one word each, checking the round-robin order, the one-hot grant, the response tag and data,
   and the snoop address and writer on each write. Each command shifts out the previous response
   on `rsp_bit`, which is checked too. Client 1 then reads a word that the eFPGA overwrites: the
   read sees the old word, and client 0 reads the new one. After a reset the fabric is reloaded,
   the client's response register reads back zero, and the eFPGA reads a word written before the
   reset. The fabric outputs must hold through the SRAM traffic. It must print `PASS`.
8. Icarus simulation of the bridge cache testbench (`tb/tb_br_cache.sv`). `br_cache` with
   `LINES = 4` is arbiter client 0, against `br_sram_arbiter` and `br_sram`; the bench drives
   client 1 as another writer. Latencies are counted from the acceptance edge: a read hit responds
   in 2 cycles, while an immediate-grant miss or write responds in 3. The bench also checks
   write-through on a write hit, its own snoop ignored, invalidation on another client's write,
   another client's write to a different word on the same line (the line stays valid), write misses
   that do not allocate, conflict eviction, a refill racing another client's write to the same
   word, and reset invalidating every line. It must print `PASS`.
9. Icarus simulation of the eTPU operand port testbench (`tb/tb_etpu_port.sv`). `etpu_port` is
   arbiter client 2, with `br_sram_arbiter`, `br_sram` and `etpu`. Client 0 is the bench's SRAM
   port, and clients 1 and 3 issue random background reads. A monitor checks one request
   outstanding, a stalled request held unchanged, no request or operation while idle, and `done`
   as a one-cycle pulse. The jobs cover mixed signs, contention, an empty stream, a base address
   wrapping from 63 to 0, a 20-word stream with a ReLU clamp, a start while busy, a held start,
   a reset mid-job and result addresses wrapping. Each job checks the `LOAD`, `STREAM` and `READ`
   sequence, the eTPU outputs and the four result words in SRAM against values the bench computes
   itself. It must print `PASS`.
10. Icarus simulation of the eFPGA SRAM client testbench (`tb/tb_br_efpga_client.sv`), after the
    lint and synthesis of `br_efpga_client` alone. The adapter is client 3 of `br_sram_arbiter`
    with `br_sram`; the bench's own SRAM port is client 0, and background readers are clients 1
    and 2. It checks 23-bit commands and MSB-first responses, `busy` for exactly three cycles
    without contention, `go` rising with the last command bit, random contended traffic, a held
    `go` issuing once, shifts and `go` edges ignored while busy, a repeated command, and a reset
    before the grant. It must print `PASS`.
11. Icarus simulation of the grid data cache hierarchy testbench (`tb/tb_pe_cache_hier.sv`), with
    `-DFUNCTIONAL` and the PDK's macro models, after the lint and synthesis of `pe_cache`,
    `pe_cache_bridge` and `pe_cache_hier`. `pe_cache_hier` with its default 1/2/4 lines drives
    client 0 of four real `br_bridge` instances, and the bench drives clients 1 and 2 as foreign
    writers. Latencies are counted from the CPU request acceptance edge. Directed tests check exact
    values and latencies (L1/L2/L3 hit 1/2/3 cycles; bridge-cache hit 7; low-hit/high-miss 8;
    low-miss/high-hit 9; cold miss and write 10), conflict eviction, write hits and misses, a
    foreign write racing a cold fill at every edge, four foreign writes in one cycle, and
    reset. A checker compares every L1 copy and every L2 copy each cycle; two forced disagreements
    check that a dropped slice stalls the hierarchy until reset and that a held L2 still
    completes. 4,000 random operations (seed `32'h5eed_cace`) with random foreign writes are
    checked against a reference model that allows a read to land before or after a concurrent
    foreign write, and a torn 32-bit read, but never stale data. A 400,000-cycle watchdog bounds
    the run, and the bench prints the hit count of each level. It must print `PASS`. The bench
    was run at the default 1/2/4 lines; other sizes were only synthesized (`pe_cache_hier` rejects
    1/1/1 and 2/2/2); the script runs the default.
12. Icarus simulation of the four-bridge, four-eTPU grid (`tb/tb_br_etpu_grid.sv`), with
    `-DFUNCTIONAL` and the PDK's macro models, after lint and synthesis of `etpu_dual` and
    `br_etpu_grid` (the latter against the macro lint stub). It checks solo jobs for each eTPU and
    each `sel`, with the exact latency derived by the bench as
    `2 + n + 2 × (read_lat + 1) + (6 + n) × (SRAM_LAT + 1)` cycles, where `SRAM_LAT = 2`, `n` is
    the stream count, and `read_lat` is measured from a `READ` operation to `out_valid`. Latency is
    counted from the job-start edge to `done`; the test also checks zero stalls, all four eTPUs
    running concurrently, and random CPU traffic on all four bridges. Cache coherence checks cover
    eTPU result writes, including a refill racing a write. It also runs 16 random rounds. It must
    print `PASS`.
13. Icarus simulation of the brick testbench (`tb/tb_br_brick.sv`), with `-DFUNCTIONAL` and the
    PDK's macro models, after lint and synthesis of `br_brick` (against the macro lint stub). The
    bench runs one stand-alone brick: a program that stores, loads and outputs through the cache
    hierarchy, with the pin sequence, the request windows on the cache's client-0 ports and one L3
    read hit checked. It also configures bridge 0's eFPGA while the CPU runs, and starts one eTPU job
    from the fabric whose result the CPU reads back. It must print `PASS`.

The RTL instruction memory has no reset, so the testbench writes all 64 words during reset,
as a hardware loader must (see [isa.md](isa.md), section 1). The one known difference between
the Rust and RTL trap behaviour is in [isa.md](isa.md), section 5.

## SRAM

The bridge SRAM model (`rtl/br_sram.sv`) is a 64 × 16 single-port memory with a registered read.
The arbiter's client interface returns data two cycles after grant (grant cycle `g`, response in
`g+2`); the bridge cache adds its own acceptance-to-response latency. The hardware version is
`rtl/br_sram_macro.sv`, a wrapper around the IHP macro
`RM_IHPSG13_1P_64x16_c2`. The wrapper maps `ce` onto `A_MEN` and `A_REN`, `we` onto `A_WEN`,
and ties `A_DLY` high.

What is checked:

- The 512 × 32 macro in the CMOS5L PDK (`RM_IHPSG13_1P_512x32_c2_bm_bist`) has a registered
  read, a `A_DLY` pin that must be tied high, and BIST pins that must be tied off. These come
  from the PDK datasheet and the walkthrough at
  [kdp1965.github.io/ihp-um-janestreet-prism](https://kdp1965.github.io/ihp-um-janestreet-prism/ihp_sram_macro.html).
  Its area is 79,720 µm² (416.64 × 191.34 µm in the LEF of the pinned PDK commit `e73adb40`).
  No RTL instantiates it.
- The 64 × 16 macro `RM_IHPSG13_1P_64x16_c2` is in the CMOS5L SRAM library. Its geometry is
  236.8 × 64.36 µm (15,240 µm²) in the LEF of the pinned PDK commit
  `e73adb4045731ddec21634146d536380057f6a26`, which matches the earlier check against the older
  snapshot `89d42ee6`. It has one port, 6 address bits, 16 data bits, `A_MEN`, `A_REN` and
  `A_WEN`, and a mandatory `A_DLY` tied to 1.
- The slow corner (1.08 V, 125 °C) gives clock to data out of about 4.9 to 5.1 ns (from the PDK
  datasheet and liberty; not re-checked here). The setup and hold arcs on the address, data and
  enable pins are small or negative. At the 20 ns period of the earlier runs the read took about
  a quarter of the cycle (derived: 4.9 to 5.1 ns is 24.5% to 25.5% of 20 ns). At the 10.4 ns
  target it takes about half (derived: 47% to 49% of 10.4 ns), which is why the bridge registers
  the SRAM read. The worst path is only known after place and route.
- `tb/tb_br_sram_macro.sv` runs random reads and writes through `br_sram` and through the
  wrapper, with the PDK's functional core in place of the macro. The outputs must match on every
  cycle. It prints `PASS` when they do. `scripts/sv_check.sh` runs it, and it needs the PDK in
  `target/pdk`.
- Verilator lints the wrapper against `scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv`. That
  stub only has the macro's ports, so the lint can resolve the module. It is not the macro, and
  its output is not a simulation or synthesis result.
- `rtl/br_sram_arbiter.sv` is linted and synthesized on its own. `tb/tb_br_sram_arbiter.sv`
  checks reset and idle behavior, simultaneous requests from all four clients, round-robin
  progress, SRAM reads and writes, and response tags on back-to-back cycles. The arbiter is now
  instantiated in `br_bridge`, and `tb/tb_br_bridge.sv` checks it there, including the write
  snoop. The bridge with the arbiter and cache is hardened on the current pins (see
  [the bridge section](#fabric-with-the-sram-macro)).

## Bridge fabric

`rtl/br_efpga.sv` with `N_EXT = 8`, `N_LUT = 8`, `N_OUT = 8` was hardened alone with
LibreLane 3.1.0.dev4 and the older CMOS5L PDK snapshot `89d42ee6`. This is historical run data
(see [Tiny Tapeout](#tiny-tapeout)). The run used 20 ns, and the config is
`scripts/librelane/br_efpga.json`, which now targets 10.4 ns and 85% density. The run has not been
redone. The run is in `target/librelane/runs/br_efpga`. The post-route check is
`scripts/librelane/br_efpga_sta.tcl`.

| Metric | Result |
| --- | ---: |
| Standard-cell area | 85,754 µm² |
| Sequential cells | 680, 33,312 µm² |
| Combinational cells | 2,874, 32,318 µm² |
| Core area | 173,239 µm² |
| Utilization (standard cells) | 49.5% |
| LVS, DRC, antenna | all passed |
| Setup slack, fallback SDC, slow corner | 5.25 ns |
| Hold slack, slow corner | 0.65 ns |
| Register-to-register worst arrival | about 4.6 ns (own STA run, no parasitics) |

The fabric is a single block, so the 85,754 µm² figure is the fabric alone. The core is 173,239 µm²;
the instance total also counts fill cells, which are not logic.

This run predates the fabric's internal ports for the SRAM client (two internal inputs and three
internal outputs). The fabric then had 17 bus lines and 336 configuration bits; it now has 19 and
351 (see [architecture.md](architecture.md#efpga-on-client-3)).

### Fabric with the SRAM macro

`scripts/librelane/br_bridge.json` hardens the whole bridge on one die: `br_efpga`, the eFPGA SRAM
client (`br_efpga_client`, arbiter client 3), the arbiter (`br_sram_arbiter`), the 2-line CPU cache
(`br_cache`, client 0) and `br_sram_macro` with the real CMOS5L 64 × 16 macro (its LEF, GDS and
liberty, not the stub). Run it with `scripts/librelane/br_bridge_harden.sh <tag>`; scratch goes under
`target/tmp`. Timing uses `scripts/librelane/br_bridge.sdc`: one clock, input and output
delay of 20% of the period, a 6 fF output load and the liberty max fanout of 8. The `A7` run
below used 20 ns. The config now targets 10.4 ns and 85% density, and the run has not been
redone. Its worst setup path was input to output (`ext_in[3]` to `ext_out[7]`, +5.93 ns at
20 ns). That path has 60% of the period less the 0.25 ns clock uncertainty, so with the same path
delay (5.82 ns, derived) its slack at 10.4 ns would be about +0.17 ns (derived: 5.93 − 0.6 × 9.6).
That is a thin margin. The flow re-places and repairs at each period, so it is not a prediction.
In the A7 slow-corner setup report, 911 of the 914 listed paths start at an input port, so the
report does not show the worst register-to-register setup slack at 20 ns, and none is derived for
10.4 ns. The input delay falls from 4.0 ns to 2.08 ns (derived: 0.2 × 10.4 ns), which cuts
input-to-register hold slack by about 1.9 ns (derived). The worst hold path at 20 ns (+0.116 ns,
fast corner) was register-to-register. The 20 ns hold reports list no path that starts at an input
port, so input-to-register hold slack is not in the record, and the rerun must check it.

Current result, run `br_bridge_A7` (LibreLane 3.1.0.dev8, PDK `e73adb40`):

| Metric | Result |
| --- | ---: |
| Macro `RM_IHPSG13_1P_64x16_c2` | 15,240 µm² |
| Standard-cell area, fill excluded | 120,649 µm² (7,680 cells) |
| Timing-repair buffers in that area | 1,457 cells, 19,893 µm² (967 hold buffers) |
| Die / core | 500 × 510 µm (255,000) / 232,501 µm² |
| Utilization (instances, core) | 58.4% |
| Magic DRC, KLayout DRC, LVS, antenna, illegal overlap | all 0 |
| Max slew, max fanout, max cap violations | all 0 |
| Setup worst slack, all corners | +5.93 ns, 0 violations |
| Hold worst slack, all corners | +0.116 ns, 0 violations |

Per block, from `scripts/librelane/br_bridge_block_map.py` (placed cells, area in µm²; the rest of
the standard-cell area is well-tap cells):

| Block | Cells | Area | Centroid (µm) |
| --- | ---: | ---: | --- |
| `br_efpga` | 5,256 | 89,336 | (275, 179) |
| `br_cache` | 704 | 11,088 | (152, 348) |
| `br_sram_arbiter` | 728 | 8,310 | (98, 337) |
| `br_bridge` glue | 332 | 5,255 | (99, 339) |
| SRAM macro | 1 | 15,240 | (250, 452) |

Magic DRC runs on an abstract view of the macro (`scripts/librelane/maglef/`, built by
`br_bridge_sram_maglef.tcl`), and KLayout DRC checks the real GDS with the PDK runset.

The flow log keeps two kinds of warning:

- `DRT-0349` (7) comes from the PDK technology LEF, not the design.
- `RSZ-0065` warns that the 150 µm `DESIGN_REPAIR_MAX_WIRE_LENGTH` and
  `GRT_DESIGN_REPAIR_MAX_WIRE_LENGTH` are below the 4,688 µm the resizer would choose. The cap is
  needed: the SRAM address and data pins span the macro's whole bottom edge, and run `br_bridge_A8`
  without it ended with 12 max-slew violations on those pins (up to 0.75 ns against 0.476 ns), one
  fanout violation, and a fatal long-wire error.


## eTPU hardening

`rtl/etpu.sv` was hardened alone with LibreLane 3.1.0.dev4 and the older CMOS5L PDK snapshot
`89d42ee6`. This is historical run data (see [Tiny Tapeout](#tiny-tapeout)). The config is
`scripts/librelane/etpu.json`. The run used 20 ns, 40% core utilization and 60% placement density,
with KLayout DRC on. The config now targets 10.4 ns and 85% density, and the run has not been
redone. The run is in `target/librelane/runs/etpu`, and the log is `target/librelane/etpu.log`.

| Metric | Result |
| --- | ---: |
| Standard-cell area | 54,013 µm² |
| Sequential cells | 130, 6,369 µm² |
| Multi-input combinational cells | 3,365, 34,303 µm² |
| Buffers, inverters and clock cells | 1,250, 13,341 µm² |
| Fill cells | 7,392, 64,867 µm² (not logic, counted in the instance total) |
| Core area | 118,879 µm² |
| LVS, antenna, KLayout DRC, Magic DRC | all passed, 0 errors |
| Setup slack, fallback SDC, slow corner | 4.41 ns |
| Hold slack, slow corner | 0.63 ns |

The fallback SDC gives every input a 4 ns delay, so the worst setup path is an input port to
the accumulator, not a register-to-register path. It runs `op_data`, the multiplier, the adder
and the accumulator in one cycle.

Since that run, the MAC in `rtl/etpu.sv` changed twice with complete `etpu_dual` hardening runs
recorded in [physical progress](physical_progress.md): the carry-save compression (six runs,
best slow-corner setup −0.989927 ns, all DRC/LVS/antenna clean, one also fully routed with 0
routing DRC and 0 LVS differences) and a two-stage form that registers the products and adds
them into the accumulators on the next clock. The two-stage form exists so no clock carries both
the multipliers and the accumulator adder; the models in `crates/etpu`, `ocaml/src/brick_etpu.ml`
and `systemc/include/pe/etpu.h` mirror it cycle for cycle, and a READ that lands on the
completing clock returns the completing value through one mux on `out_data`. The two-stage form
has no hardening run yet.

## Tiny Tapeout

The latest production-top partial runs (2026-12-11) and the corrected SRAM macro integration
are recorded in [physical progress](physical_progress.md). Power-grid and detailed-placement
checks pass; post-CTS timing repair/legalization does not. No new full-brick routing, DRC/LVS
or precheck pass is claimed. The new static SRAM and rotation contracts run in CI independently
of the heavyweight flow.

The `br_efpga` and eTPU hardening runs and the CMOS5L result used LibreLane 3.1.0.dev4 and PDK
`89d42ee6`. They were not yet rerun with the current image pins (LibreLane 3.1.0.dev8 and PDK
`e73adb4045731ddec21634146d536380057f6a26`).

`scripts/tt_precheck.sh` copies `tiny_tapeout/` and `LICENSE` from the working tree into
`target/tt-build`. It follows the RTL symlinks in `tiny_tapeout/src/`, and warns when
`tiny_tapeout/`, `rtl/` or `LICENSE` have uncommitted changes. It refuses to overwrite an existing
`target/tt-build`; move that directory aside before starting a new build. This checkout has no
precheck reports there (the directory holds only `.gitignore`).

`tt_precheck.sh` and `compiler_matrix.sh` run their containers with the engine named by
`CONTAINER_ENGINE`, which defaults to `docker`. `CONTAINER_ENGINE=podman` selects Podman.
Run time is not recorded in this repository.

### Recorded CMOS5L result (30 November 2026)

This result used the older LibreLane 3.1.0.dev4 and PDK snapshot `89d42ee6`, so it is historical
(see [Tiny Tapeout](#tiny-tapeout)). The `build` and `precheck` were reported as passing for the
8 × 4 IHP CMOS5L target, with a 20 ns clock period and 60% density from the resolved project
config. The config now targets 10.4 ns and 85%, and the run has not been redone; see the Clock
entry in [STATUS](STATUS.md#hardware-not-built) for what the 9.304 ns slack below implies at
10.4 ns. No log or report is in this checkout (`target/tt-support-tools/precheck/reports` is
empty). The values are recorded here so they stay available after a cleanup.

| Metric | Result |
| --- | ---: |
| Yosys mapped synthesis cell area | 120,692 µm² |
| Final standard-cell area | 147,467 µm² |
| Core area | 1,208,170 µm² |
| Standard-cell utilization | 12.2% |
| Worst setup slack (slow, 1.08 V / 125 °C) | 9.304 ns |
| Worst hold slack (fast, 1.32 V / −40 °C) | 0.120 ns |
| Tiny Tapeout precheck | reported passed (DRC, LVS, antenna and other checks); no log in this checkout |

The final netlist has no SRAM macros. The 64 × 16 instruction memory is 1,024 bits, built from
flip-flops. The mapped sequential cells total 59,178 µm² across 1,208 cells. A 64 × 16 macro of
15,240 µm² (see the SRAM section) would save roughly 35,000 µm² (an estimate) before the wrapper
and integration overhead.

**Decision: keep the flop instruction memory for this submission.** The utilization is 12.2% in
the fixed 8 × 4 core, so fitting is not a concern. The SRAM's one-cycle read would also change
the fetch timing, and the macro's LEF, GDS, timing model, power pins and wrapper all need
configuring. Revisit this if the tile budget or the design grows. Any port must keep Rust/RTL
cycle equivalence and pass `scripts/sv_check.sh`, `cargo test`, hardening and precheck.

## SystemC model

`make -C systemc check` runs the format, header-guard, lint and compiler gates above.
`test-compilers` runs `make test` with g++ and with clang++, each in its own build tree, after
`check-toolchain` has rejected any compiler older than `MIN_GCC` or `MIN_CLANG` (set in
`systemc/Makefile`, next to the reasons for the values). The style is set by
`systemc/.clang-format`, and the checks by `systemc/.clang-tidy`. Neither tool runs on
`third_party/`, which holds vendored code.

`scripts/compiler_matrix.sh` checks that the version gate accepts exactly the compilers that
build the code. Run it on the host after the dev image is built. Each row runs in its own
container and reports three results: the gate, the build without the gate, and `make test`. A
run fails when the three disagree, or when a row prints no result, so a wrong minimum cannot
pass silently. A run passes with either verdict, because a rejected compiler is correct when it
also fails to build.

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

Not all of these rules have a tool behind them. The checked ones are in the table above.

- C++23. The library is header-only in `systemc/include/pe`. `cli/` and `tests/` are the only
  translation units.
- A failing function returns `pe::Result<T, E>`, which wraps `std::expected` and adds no
  storage (checked by `static_assert` in `result.h`). Library code does not throw. An exception
  that reaches `sc_main` is a bug or an exhausted resource, and `pe::panic` (`panic.h`) reports
  it and exits with status 101, as a Rust panic does.
- `pe::Error` keeps its message in a `StaticString`, so building an error does not allocate.
  Constant text is a `std::string_view`, because a `std::string` cannot be `constexpr`.
- Error messages are tables in `DescribedError` (`described_error.h`). The compiler checks that
  each enumerator has exactly one non-blank message, and that no message is shared.
- No `operator[]` on containers, because it can insert an element. Use `find`, `contains`, `at`,
  `front` or `back`.
- Enumerations replace magic numbers, and `std::to_underlying` gives an enumerator's value.
- Environment variables go only through `pe::get_or_set_env<Set>` (`env.h`). Nothing else calls
  `getenv` or `setenv`. `Set` is a compile-time flag: `false` only reads, `true` also sets the
  variable if the environment does not define it.
- The one lint suppression is in `env.h`, around `get_or_set_env`. Any other suppression needs
  approval.

## Not covered

These checks do not cover board tests (see [Arty A7](arty_a7.md)). Other gaps:

- The SRAM macro itself. Simulation uses the PDK's functional core and lint uses a stub (see
  [SRAM](#sram)).
- Timing beyond the cycle checks. The worst path is known only after place and route (see
  [SRAM](#sram)).

Open items are listed in [STATUS.md](STATUS.md).

# Verification

The reference is the trace format in [isa.md](isa.md), section 6. The examples in `examples/`
are the conformance vectors. The checks below run inside the dev container (see the
[README](../README.md#development-environment)), in the order a change should pass them.

| Check | Command | Covers | Gate |
| --- | --- | --- | --- |
| Rust tests | `cargo test` | ISA, pipeline, CLI, examples, protocol models | all pass |
| Rust coverage | `cargo xtask coverage` | `crates/protocol_emulator/src/` | 100% lines, regions and functions |
| OCaml tests | `cd ocaml && dune test --force` | ISA, slices, pipeline, CLI | all pass |
| OCaml coverage | `scripts/coverage_ocaml.sh` | `src/`, `bin/`, `hardcaml/src/` and `hardcaml/bin/`, except `hardcaml/src/ports.ml` | 100% of every file and the project, no zero-count point |
| Cross-model traces | `scripts/diff_traces.sh` | Rust, OCaml, Hardcaml and SystemC | stdout, stderr and exit status identical to Rust |
| SystemC format | `make -C systemc format-check` | `systemc/` C++, not `third_party/` | clang-format reports no change |
| SystemC headers | `make -C systemc header-guards` | project headers | `#pragma once` in every header, no `#ifndef` guards |
| SystemC lint | `make -C systemc lint` | `systemc/` C++, not `third_party/` | clang-tidy, every warning is an error |
| SystemC tests | `make -C systemc test` | unit tests and scenario traces | all pass |
| SystemC compilers | `make -C systemc test-compilers` | `test` with g++ and with clang++ | both pass, at or above the minimum versions in `systemc/Makefile` |
| Compiler matrix | `scripts/compiler_matrix.sh` | the version gate against gcc 13 to 16 and clang 17 to 19 | the gate, the build and the tests agree in every row |
| RTL | `scripts/sv_check.sh` | SystemVerilog and Tiny Tapeout wrapper against Rust | lint, synthesis check, identical traces |
| FPGA OLED simulation | `scripts/fpga_test.sh` | Full SSD1331 command and pixel stream from the Arty top | Icarus decodes all 12,339 bytes |
| FPGA synthesis | `scripts/fpga_synth.sh` | SystemVerilog for the Arty A7-35T | Verilator lint and Yosys `check -assert` pass |
| FPGA implementation | `VIVADO_ROOT=... scripts/fpga_vivado.sh` | Hierarchical Yosys netlist for the Arty A7-35T | Vivado 2025.2: DRC clean, 100 MHz timing met, bitstream generated; see [arty_a7.md](arty_a7.md) |

| Tiny Tapeout | `scripts/tt_precheck.sh` | `tiny_tapeout/` hardened by LibreLane, then the TinyTapeout precheck | harden completes, every precheck check passes |
| Benchmark | `scripts/bench.sh` | Rust against OCaml speed | results in [benchmark.md](benchmark.md) |

## Rust model

- `crates/protocol_emulator/tests/cpu.rs`: the pipeline. Forwarding from MEM, stalls for WAIT and DLY, the taken
  jump, flags, every ALU source and destination, traps and the precise-trap rule.
- `crates/protocol_emulator/tests/cli.rs`: the command line, the trace format, comments and prefixes, input pins,
  and the error messages and exit status.
- `crates/protocol_emulator/tests/examples.rs`: every `examples/*.hex` must equal the assembly of its `.asm`.
- `crates/protocol_emulator/tests/proto_*.rs`: one file per protocol, checked cycle by cycle (see
  [protocols.md](protocols.md)).

## OCaml model

The OCaml tests are in `ocaml/test/test_cpu.ml` (custom harness, no external test
framework). They cover the same behaviour as the Rust tests, plus the CLI through a
subprocess run of the native binary.

Coverage uses bisect_ppx, which counts *points*: each branch of an `if`, each `match` arm
and each sequence element. It has no separate line counter, so a point that is never hit
fails the gate, and every line that contains code runs. Instrumentation is conditional
(`BISECT_ENABLE=yes`), so the benchmark and the cross-model script build without it.

A raising or non-returning expression never records a point, even when it runs. Five such
expressions are excluded with `[@coverage off]`. Each one is tested through its effect:

| Site | Exclusion | Tested by |
| --- | --- | --- |
| `src/cpu.ml`, `load` | `invalid_arg "program too long"` | `load_rejects_oversized_program` |
| `src/isa.ml`, `field` | `invalid_arg` for an out-of-range field | `out_of_range_fields_are_rejected`, `rejects` |
| `src/slice.ml`, `create` | `invalid_arg` for a slice count outside 1..4 | `slice_count_is_checked` |
| `bin/main.ml`, final `exit` | `exit status` | the CLI tests, which check each status |
| `hardcaml/bin/hardcaml_emulator.ml`, final `exit` | `exit status` | the exit status compared in `scripts/diff_traces.sh`, where `trap.hex` exits 1 |

No other point is excluded. A new raising path needs a test and an exclusion with the same
justification.

## Cross-model traces

`scripts/diff_traces.sh` runs the Rust, OCaml, Hardcaml and SystemC CLIs on every
`examples/*.hex` for 200 cycles with the input pins 00, 02, A5 and FF. Rust is the reference.
The traps in `trap.hex` are included, so the trap message and status are compared as well.


## SystemVerilog

`scripts/sv_check.sh` runs these checks on `rtl/`, `tb/` and `tiny_tapeout/`:

1. No `negedge` anywhere. Every state change is on the rising edge of `clk`, so the netlist
   matches the RTL without a falling-edge timing path.
2. Verilator lint with `-Wall`.
3. Yosys `synth` followed by `check -assert`, which fails on structural problems such as
   multiple drivers or combinational loops.
4. Icarus Verilog simulation of the core testbench (`tb/tb_protocol_emulator.sv`) and of
   the wrapper testbench, on the same programs and pin patterns as the cross-model traces. The core's stdout and stderr must match the Rust CLI byte for
   byte. The exit status is inferred from stderr, because `vvp` always exits 0. The
   wrapper loads the program through its byte loader, and its stdout must match too.

Notes that matter for the comparison:

- **IMEM reset.** The RTL instruction memory has no reset, which keeps the cells small.
  The testbench writes all 64 words through the write port during reset. A hardware
  loader must do the same (see [isa.md](isa.md), section 1).
- **Trap retirement.** [isa.md](isa.md), section 5, records the current Rust/RTL difference:
  Rust commits a register write pending in MEM when a trap fires, while the RTL discards it.
  The register file is not externally readable after the trap, and no trap-cycle trace line is
  emitted, so this internal difference is not observable in the current trace tests.

## Tiny Tapeout

`scripts/tt_precheck.sh` copies `tiny_tapeout/` and `LICENSE` from the working tree into
`target/tt-build`. It follows the RTL symlinks in `tiny_tapeout/src/`, and warns when
`tiny_tapeout/`, `rtl/` or `LICENSE` have uncommitted changes. The reports of the precheck are
in `target/tt-support-tools/precheck/reports`.

`tt_precheck.sh` and `compiler_matrix.sh` run their containers with the engine named by
`CONTAINER_ENGINE`, which defaults to `docker`. `CONTAINER_ENGINE=podman` selects Podman.
LibreLane takes about an hour to harden the design, most of it in the Magic DRC step.

### Recorded CMOS5L result (30 November 2026)

`build` and `precheck` passed for the 8x4 IHP CMOS5L target. LibreLane used a 20 ns clock
period from the resolved project config. The final reports are in the ignored `target/`
artifacts; the measurements are recorded here so they remain available after cleanup.

| Metric | Result |
| --- | ---: |
| Yosys mapped synthesis cell area | 120,692 µm² |
| Final standard-cell area | 147,467 µm² |
| Core area | 1,208,170 µm² |
| Standard-cell utilization | 12.2% |
| Worst setup slack (slow, 1.08 V / 125 °C) | 9.304 ns |
| Worst hold slack (fast, 1.32 V / −40 °C) | 0.120 ns |
| Tiny Tapeout precheck | Passed (DRC, LVS, antenna, and other checks) |

The final netlist contains no SRAM macros. The 64×16 instruction memory is 1,024 bits and
is currently synthesized from flip-flops. SRAM evaluation: the CMOS5L PDK exposes the
SG13G2 SRAM library through a symlink. Its `RM_IHPSG13_1P_64x16_c2` macro matches the
instruction-memory capacity, occupies 15,240 µm², and has one-cycle read latency; its `A_DLY`
pin must be tied high. The larger BIST-capable 512×32 candidate occupies 79,720 µm² and is
not a good capacity match. The mapped sequential cells total 59,178 µm² across 1,208 cells;
using the per-cell average, the IMEM storage flops are roughly 50,000 µm², so the 64×16 macro
could save on the order of 35,000 µm² before accounting for its wrapper and integration overhead.

**Decision: keep the flop IMEM for this submission.** The final standard-cell utilization is
only 12.2% in the fixed 8×4 core, so fitting is not a concern. The SRAM's one-cycle read would
also require fetch timing changes, plus LibreLane/Tiny Tapeout macro LEF, GDS, timing-model,
power-pin, and wrapper configuration. Revisit if the tile budget or design grows; any port
must preserve Rust/RTL cycle equivalence and pass `scripts/sv_check.sh`, `cargo test`, hardening,
and precheck.

## SystemC model

`make -C systemc check` runs the format, header-guard, lint and compiler gates in the table
above. `test-compilers` runs `make test` with g++ and with clang++, each in its own build
tree, after `check-toolchain` has rejected any compiler older than `MIN_GCC` or `MIN_CLANG`
(in `systemc/Makefile`, next to the reasons for the values). The style is set by
`systemc/.clang-format` and the checks by `systemc/.clang-tidy`. Neither tool runs on
`third_party/`, which holds vendored code.

`scripts/compiler_matrix.sh` checks that the version gate accepts exactly the compilers that
build the code. Run it on the host after the dev image is built, with the engine chosen as in the Tiny
Tapeout section. Each row runs in its own container and reports three results: the
gate, the build without the gate, and `make test`. A run fails when the three disagree or a row prints no result, so a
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

These rules are not all checked by a tool. The rules that are checked are in the table above.

- C++23. The library is header-only in `systemc/include/pe`. `cli/` and `tests/` are the
  only translation units.
- A failing function returns `pe::Result<T, E>`, which wraps `std::expected` and adds no
  storage (checked by `static_assert` in `result.h`). Library code does not throw. An exception
  that reaches `sc_main` is a bug or an exhausted resource, and `pe::panic` (`panic.h`) reports
  it and exits with status 101, as a Rust panic does.
- `pe::Error` keeps its message in a `StaticString`, so building an error does not allocate.
  Constant text is a `std::string_view`, because a `std::string` cannot be `constexpr`.
- Error messages are tables in `DescribedError` (`described_error.h`). The compiler checks that
  each enumerator has exactly one non-blank message, and that no message is shared.
- No `operator[]` on containers, because it can insert an element. Use `find`, `contains`,
  `at`, `front` or `back`.
- Enumerations replace magic numbers, and `std::to_underlying` gives an enumerator's value.
- Environment variables go only through `pe::get_or_set_env<Set>` (`env.h`). Nothing else calls
  `getenv` or `setenv`. `Set` is a compile-time flag: `false` only reads, `true` also sets the
  variable if the environment does not define it.
- The one lint suppression is in `env.h`, around `get_or_set_env`. Any other suppression needs
  approval.

## Not covered

These checks do not cover board tests. The open items are listed in the Status section of the
[README](../README.md).

# Sample testbench for a Tiny Tapeout project

This is a sample testbench for a Tiny Tapeout project. It uses [cocotb](https://docs.cocotb.org/en/stable/) to drive the DUT and check the outputs.
See below to get started or for more information, check the [website](https://tinytapeout.com/hdl/testing/).

## Setup

The design is `tt_um_protocol_emulator`, and [Makefile](Makefile) lists its sources in
`tiny_tapeout/info.yaml` order, from `src/`. [tb.v](tb.v) instantiates the same module.

[test.py](test.py) runs the wrapper on the Rust CLI, the reference model, with the four input patterns
00, 02, A5 and FF. The CLI runs with `--brick`, because the wrapper is one 32-bit brick. The test
builds the CLI with `cargo build --locked`, so only a Rust toolchain and the Python packages are
needed:

```sh
pip install -r requirements.txt
```

The programs are every `examples/*.hex` and every `programs/*.hex`:

- A program without LD or ST is checked cycle by cycle. Each cycle's `pc` and `pins_out` must equal
  the CLI's `cycle pc pins_out` line, and a trap must match.
- A program with LD or ST is checked by events, not cycles, because memory latency is not specified
  (`docs/isa.md` section 8). The wrapper shows only `pins_out` and the trap, so the check compares
  the sequence of pin changes that OUT makes, and whether the program traps, with the CLI's events.
  `MEMORY_PROGRAMS` in `test.py` lists the OUT values, the trap and the ld/st count that each
  memory program is expected to produce. The test fails if a memory program is added or dropped
  without an entry, or if the events differ from the entry. The wrapper sees only changes of
  `pins_out`, so the expected sequence drops an OUT that repeats the value already on the pins. Such
  an OUT cannot be observed at the wrapper.

`programs/mem_bridges.asm` and `programs/mem_repeat.asm` are the memory programs added for this
check. Their `.hex` listings are assembled with the same `protocol_emulator::asm::assemble` that
`cargo xtask examples` uses. Nothing in the repo regenerates them: `cargo xtask examples` and the
freshness test in `crates/protocol_emulator/tests/examples.rs` cover only `examples/`. Edit the
`.asm`, reassemble, and check that the `.hex` still gives the expected OUT values.

The SRAM macro has its own tests in [test_sram_macro.py](test_sram_macro.py). They write and read
the 64 x 16 macro cycle by cycle against `ReferenceSram`, which follows the PDK model, including
disabled REN, writes without REN, unwritten words and a 2000-cycle seeded random run. The random
run logs its seed. To replay a run, set `COCOTB_RANDOM_SEED` to the value on its `Seeding Python
random module with` log line.

The Python checks for `test.py` and `test_sram_macro.py` run with the pinned tools in
`requirements-dev.txt`:

```sh
ruff format --check test.py test_sram_macro.py
ruff check test.py test_sram_macro.py
mypy --strict test.py test_sram_macro.py
```

## How to run

To run the cocotb suites (wrapper on the stand-in, SRAM stand-in, and, when the PDK is installed
under `target/pdk`, the SRAM PDK model and the wrapper on it), run `make` in this directory. It runs
the targets below in order and stops at the first failing suite:

```sh
make -B
```

The targets are:

| Target | Runs | Results file |
| --- | --- | --- |
| `make sim` (run first by `make`) | `test.py` on the wrapper with the stand-in | `results.xml` |
| `make sram` | `test_sram_macro.py` on `RM_IHPSG13_1P_64x16_c2_sim.sv` | `results_sram_stub.xml` |
| `make sram-pdk` | `test_sram_macro.py` on the PDK model, if the PDK is present | `results_sram_pdk.xml` |
| `make wrapper-pdk` | `test.py` on the wrapper with the PDK model, if the PDK is present | `results_pdk_wrapper.xml` |

A failed test fails make, because cocotb's icarus rule runs `check_results` on the results file. Each
target has its own build directory under `sim_build/`. To use another
build directory for all of them, pass `SIM_BUILD=sim_build/<name>`; the SRAM and PDK targets set
their own, so that override does not reach them.

The Rust tests run first in CI (`.github/workflows/test.yaml`), and this cocotb run second.

To run gatelevel simulation, first harden your project and copy `tt_submission/tt_um_protocol_emulator.v` from the build to `gate_level_netlist.v`.

Then run:

```sh
make -B GATES=yes PDK_ROOT=<pdk root>
```

The netlist keeps the data SRAM as a hard macro, so the gate-level run also compiles the PDK models
`RM_IHPSG13_1P_64x16_c2.v` and `RM_IHPSG13_1P_core_behavioral.v` from `$PDK_ROOT`. The prerequisite
test is skipped at gate level.

If you wish to save the waveform in VCD format instead of FST format, edit tb.v to use `$dumpfile("tb.vcd");` and then run:

```sh
make -B FST=
```

This will generate `tb.vcd` instead of `tb.fst`.

## How to view the waveform file

Using GTKWave

```sh
gtkwave tb.fst tb.gtkw
```

Using Surfer

```sh
surfer tb.fst
```

# Sample testbench for a Tiny Tapeout project

This is a sample testbench for a Tiny Tapeout project. It uses [cocotb](https://docs.cocotb.org/en/stable/) to drive the DUT and check the outputs.
See below to get started or for more information, check the [website](https://tinytapeout.com/hdl/testing/).

## Setup

The design is `tt_um_protocol_emulator`, and [Makefile](Makefile) lists its sources in
`tiny_tapeout/info.yaml` order, from `src/`. [tb.v](tb.v) instantiates the same module.

[test.py](test.py) checks every `examples/*.hex` with the four input patterns 00, 02, A5 and FF,
cycle by cycle, against the Rust CLI, which is the reference model. The test builds the CLI
with `cargo build --locked`, so only a Rust toolchain and the Python packages are needed:

```sh
pip install -r requirements.txt
```

The Python checks for `test.py` run with the pinned tools in `requirements-dev.txt`:

```sh
ruff format --check test.py
ruff check test.py
mypy --strict test.py
```

## How to run

To run the RTL simulation:

```sh
make -B
```

The Rust tests run first in CI (`.github/workflows/test.yaml`), and this cocotb run second.

To run gatelevel simulation, first harden your project and copy `../runs/wokwi/results/final/verilog/gl/{your_module_name}.v` to `gate_level_netlist.v`.

Then run:

```sh
make -B GATES=yes
```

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

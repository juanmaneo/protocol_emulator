# protocol_emulator

Software model of the protocol emulator CPU, written in Rust. It runs an assembled program and
prints one line per cycle, so you can check a protocol without hardware. The instruction set and
trace format are specified in `docs/isa.md`.

The crate has the bit-sliced datapath, the pipeline, the 32-bit brick model and the assembler. Its
`usb` module encodes and decodes USB 2.0 packet formats, models packet-level full-speed host/device
transactions, and supports the standard GET_DESCRIPTOR, SET_ADDRESS, GET_CONFIGURATION and
SET_CONFIGURATION requests. It also includes USB 3.2 Gen 1 8b/10b/scrambler, Gen 2 128b/132b
data/control-block coding, and USB4 Gen 4 480-symbol block encoding/decoding. Full host enumeration,
scheduling, high-speed link behavior and PHYs are outside the model.
The `protocol_emulator` binary
is the command-line front end.

## Run

```sh
cargo run -q -p protocol_emulator -- examples/toggle.hex 20
```

Each output line is `cycle pc pins_out`. The usage is:

```text
protocol_emulator [--slices N] [--events] [--brick] <program.hex> <cycles> [pins-in hex]
```

- `--slices N`: datapath width in 4-bit slices, 1 to 8. The default is 2, the 8-bit tiny CPU.
- `--slices 8`: the 32-bit CPU.
- `--events`: print `out`, `ld`, `st` and `trap` events instead of the cycle trace.
- `--brick`: run a whole brick with its SRAM and accelerators. It needs 8 slices or no `--slices`.

## Run the tests

```sh
cargo test -p protocol_emulator
```

`cargo xtask coverage` measures this crate and fails below 100% line, region and function coverage.

# Matriochki: A protocol emulator

My entry to the [Jane Street protocol emulator ASIC
competition](https://blog.janestreet.com/protocol-emulator-asic-competition/): an
open-source, reprogrammable protocol emulator (bit-banging engine). A program reads and writes
pins with cycle counting and precise timing, so UART, SPI and I2C run as firmware rather than
fixed logic.

## Design goal

Matriochki takes its name from Russian nesting dolls (матрёшки). Four-bit slices form byte lanes;
four lanes share fetch and control in one 32-bit CPU. One ASIC is one brick. Multiple bricks could
connect at their edges on a PCB or on a die; the edge interface is not yet specified.

## Architecture

The target brick places a 32-bit CPU in the center, a separate eFPGA and 64 × 16 data SRAM to its
west, and one eTPU to its east. The CPU, fabric and eTPU share the SRAM through an arbiter. A
perimeter I/O corridor connects the brick to the Tiny Tapeout harness. See [architecture](docs/architecture.md)
for the memory map, component interfaces and floorplan, and [status](docs/STATUS.md) for the
implementation and signoff gates.

![Placement reference snapshot](docs/brick_layout.png) [3D view of the GDS](https://gds-viewer.tinytapeout.com/?model=https://juanmaneo.github.io/protocol_emulator/tinytapeout.oas&pdk=ihp-sg13cmos5l) · [Tiny Tapeout Explorer](https://gds-explorer.tinytapeout.com/viewer?file=https://juanmaneo.github.io/protocol_emulator/tinytapeout.oas&pdk=ihp-sg13cmos5l)

The snapshot and published streamout are reference artifacts, not evidence of fit or signoff for
this target.

## Implementations

| Role | Language | Purpose | Target brick |
| --- | --- | --- | --- |
| Software prototype | OCaml | First model. The Rust model is based on it | Yes (`main.exe --brick`) |
| Software prototype | Rust | Reference model for the tests and scripts | Yes (`protocol_emulator --brick`) |
| Transaction-level model | SystemC | C++23 model and testbench on SystemC | Yes (`--brick`) |
| Production RTL | SystemVerilog | Target for the ASIC flow | Integration pending |
| Alternate RTL | Veryl | Generated brick; directed cycle-accurate comparison with SystemVerilog | Target translation pending |
| Alternate RTL | Spade | Generated ALU slice, SRAM and instruction memory bank; incomplete | No |
| Verification / experiments | Hardcaml (OCaml) | Typed hardware description, fun and extra checks | Target validation pending |

The Rust, OCaml, Hardcaml and SystemC models and the SystemVerilog core implement the spec in
[docs/isa.md](docs/isa.md) and print the same traces. [docs/verification.md](docs/verification.md)
lists the checks.

The [OCaml transpiler](ocaml/transpiler/README.md) generates Veryl and Spade from a bounded
SystemVerilog subset. The Veryl regression compares generated RTL against the source RTL in
simulation; Spade coverage is limited to the ALU slice and two leaf memories. See
[verification](docs/verification.md#ocaml-systemverilog-transpiler) for commands and scope.

## Competition

- Target: Tiny Tapeout IHP CMOS5L shuttle (PDK `ihp-sg13cmos5l`), 8x4 tiles
  (per the competition rules)
- Deadline: January 18, 2027
- Submission checklist:
  - [x] Architecture and instruction set documentation
  - [x] Assembler/toolchain with example programs (UART, SPI, I2C, USB 1.1 low-speed ACK)
  - [x] SystemVerilog RTL and tests
  - [x] Verification write-up
  - [ ] Tiny Tapeout CMOS5L precheck and hardening passing: not yet. The full-brick flow is in
    progress and has not passed place and route, DRC or LVS (see [Status](#status)).
  - [x] Public repository

## Quick start

From the repository root, run the example (cargo builds the Rust CLI first):

```sh
cargo run -q -- examples/toggle.hex 20      # Rust CLI: cycle pc pins_out
```

The Docker image and toolchain are described in [docs/development.md](docs/development.md),
and every check is listed in [docs/verification.md](docs/verification.md).

## Documentation

- [docs/isa.md](docs/isa.md): instruction set, pipeline, trace format and assembly syntax.
- [docs/protocols.md](docs/protocols.md): pin maps and timing for each protocol example.
- [docs/verification.md](docs/verification.md): every check, its gate and its command, including
  the `crates/partitioner` tests that place software on the grid.
- [docs/arty_a7.md](docs/arty_a7.md): the Arty A7-35T test board and FPGA flow.
- [docs/benchmark.md](docs/benchmark.md): speed of the Rust and OCaml models.
- [docs/architecture.md](docs/architecture.md): brick topology, interfaces and floorplan.
  - [docs/brick_model.md](docs/brick_model.md): cycle-stepped brick model and its test scope.
- [docs/development.md](docs/development.md): dev image, pinned tool versions and the Tiny Tapeout flow.
- [docs/physical_progress.md](docs/physical_progress.md): component validation and full-chip signoff gates.
- [tiny_tapeout/docs/info.md](tiny_tapeout/docs/info.md): the Tiny Tapeout datasheet.

## Status

What is built, what is verified, what is open and what is deferred: [docs/STATUS.md](docs/STATUS.md).

## License

Apache License 2.0 ([LICENSE](LICENSE)). The attribution in [NOTICE](NOTICE) must be kept
in any copy or derivative work (section 4(d) of the license).

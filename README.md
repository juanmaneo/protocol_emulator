# protocol_emulator

My entry to the [Jane Street protocol emulator ASIC
competition](https://blog.janestreet.com/protocol-emulator-asic-competition/): an
open-source, reprogrammable protocol emulator (bit-banging engine). It is a tiny CPU with
pin read/write, cycle counting and precise timing, so UART, SPI and I2C can be implemented
in firmware rather than fixed logic.

## Design goal

The core is deliberately tiny: a bit-sliced datapath of 4-bit slices, 8 registers and
64 instruction words. The aim is that many instances fit on one die, can be cascaded
for wider or more complex protocols, or sit on a network-on-chip. New features must
justify the area they add, because every instance pays for them.

## Implementations

| Role | Language | Purpose |
| --- | --- | --- |
| Software prototype | OCaml | First model. The Rust model is based on it |
| Software model | Rust | Reference model for the tests and scripts |
| Transaction-level model | SystemC | C++23 model and testbench on SystemC |
| Production RTL | SystemVerilog | Target for the ASIC flow |
| Alternate RTL | Veryl and Spade | Independently checked ALU slice; rest of the core is not translated yet |
| Verification / experiments | Hardcaml (OCaml) | Typed hardware description, fun and extra checks |

The Rust, OCaml, Hardcaml and SystemC models and the SystemVerilog core implement the spec in
[docs/isa.md](docs/isa.md) and print the same traces. [docs/verification.md](docs/verification.md)
lists the checks.

## Competition

- Target: Tiny Tapeout IHP CMOS5L shuttle (PDK `ihp-sg13cmos5l`), 8x4 tiles
  (per the competition rules)
- Deadline: January 18, 2027
- Submission checklist:
  - [x] Architecture and instruction set documentation
  - [x] Assembler/toolchain with example programs (UART, SPI, I2C, USB 1.1 low-speed ACK)
  - [x] SystemVerilog RTL and tests
  - [x] Verification write-up
  - [x] Tiny Tapeout CMOS5L precheck passing (reported by the author from the latest
    GitHub Actions run; not verified here)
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
- [docs/verification.md](docs/verification.md): every check, its gate and its command.
- [docs/arty_a7.md](docs/arty_a7.md): the Arty A7-35T test board and FPGA flow.
- [docs/benchmark.md](docs/benchmark.md): speed of the Rust and OCaml models.
- [docs/architecture.md](docs/architecture.md): proposal for a 32-bit grid of four tiny
  CPUs with eFPGA bridges and eTPUs.
- [docs/development.md](docs/development.md): dev image, pinned tool versions and the Tiny Tapeout flow.

- `crates/partitioner`: places software on the grid; its checks are in
  [verification.md](docs/verification.md#partitioner).
- [tiny_tapeout/docs/info.md](tiny_tapeout/docs/info.md): the Tiny Tapeout datasheet.

## Status

What is built, what is verified, what is open and what is deferred: [docs/STATUS.md](docs/STATUS.md).

## License

Apache License 2.0 ([LICENSE](LICENSE)). The attribution in [NOTICE](NOTICE) must be kept
in any copy or derivative work (section 4(d) of the license).

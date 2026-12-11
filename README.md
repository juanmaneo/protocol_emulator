# Matriochki: A protocol emulator

My entry to the [Jane Street protocol emulator ASIC
competition](https://blog.janestreet.com/protocol-emulator-asic-competition/): an
open-source, reprogrammable protocol emulator (bit-banging engine). A program reads and writes
pins with cycle counting and precise timing, so UART, SPI and I2C run as firmware rather than
fixed logic.

## Design goal

The name comes from Russian nesting dolls (матрёшки, "Matriochki"). The architecture grows in
layers: 4-bit slices form 8-bit tiny CPUs; four tiny CPUs form a 32-bit CPU; four bridges and four
eTPUs join that CPU to make a brick. Bricks are intended to connect into wider systems, though the
inter-brick interface is still open. New features must justify the area they add, because every
copy pays for them.

## Architecture

| Level | Unit | Width |
| ---: | --- | ---: |
| 0 | 4-bit CPU (nibble): 8 registers and an ALU slice | 4 |
| 1 | Tiny CPU: 2 nibbles and a nibble link; 64 instruction words | 8 |
| 2 | 32-bit CPU: 4 tiny CPUs in lock-step, in a U, joined by carry, shift, zero and flag links | 32 |
| 3 | Brick: the 32-bit CPU with 4 bridges and 4 eTPUs | 32 |
| 4 | Matriochki: N bricks plugged together | 32 × N |

In a brick, the four bridges sit on the north, east, west and south sides of the CPU and the four
eTPUs at the corners.

- **Bridge.** An eFPGA, a 64 × 16 SRAM, a four-client round-robin arbiter and a 2-line cache on the
  CPU's client. The SRAM is local to its bridge.
- **eTPU.** A 2 × 2 INT8 multiply-accumulate array with configurable 8–32-bit accumulators
  (32-bit default) and ReLU for inference. It has no memory of its own: it streams operands from the
  SRAM of either of the two
  bridges next to its corner (a job uses one bridge).
- **Caches.** The CPU reaches a bridge through three levels: 8 L1 lines of 4 bits (one per slice, 32
  data bits), 4 L2s of 2 lines of 8 bits (64 bits) and one L3 of 4 lines of 32 bits (128 bits), then
  the bridge cache. The line counts must satisfy L1 < L2 < L3, and `pe_cache_hier` checks it.
- **Matriochki.** Each added brick brings its own 4 eTPUs, 4 bridges and 256 SRAM words. The join
  between bricks is at the brick edge. One ASIC is one brick, and a PCB can carry several to scale.
  A many-core array of bricks, on a technology that joins them on silicon, could be used as an
  inference GPU. This is an idea, not designed. The edge signals are not designed yet.

The detail is in [docs/architecture.md](docs/architecture.md): [levels](docs/architecture.md#levels),
[the brick](docs/architecture.md#target), [Matriochki](docs/architecture.md#matriochki),
[bridge](docs/architecture.md#bridge-block), [eTPU](docs/architecture.md#etpu),
[caches](docs/architecture.md#cache-hierarchy) and [area](docs/architecture.md#area).

![Brick placement snapshot](docs/brick_layout.png) [3D view of the GDS](https://gds-viewer.tinytapeout.com/?model=https://juanmaneo.github.io/protocol_emulator/tinytapeout.oas&pdk=ihp-sg13cmos5l) · [Tiny Tapeout Explorer](https://gds-explorer.tinytapeout.com/viewer?file=https://juanmaneo.github.io/protocol_emulator/tinytapeout.oas&pdk=ihp-sg13cmos5l)

The image is a placement snapshot of the brick from an unfinished place-and-route run, not a
passing one: the flow did not reach DRC or LVS. The two links open the GDS published for the Tiny
Tapeout submission (`tinytapeout.oas`) in a 3D viewer and in the Tiny Tapeout Explorer. See
[Status](#status).

The Tiny Tapeout submission wraps the full brick (`tt_um_protocol_emulator`), not only the core. Whether
it passes the flow checks at 85% placement density is not yet established; see [Status](#status).

## Implementations

| Role | Language | Purpose | Full brick |
| --- | --- | --- | --- |
| Software prototype | OCaml | First model. The Rust model is based on it | Yes (`main.exe --brick`) |
| Software model | Rust | Reference model for the tests and scripts | Yes (`protocol_emulator --brick`) |
| Transaction-level model | SystemC | C++23 model and testbench on SystemC | Yes (`--brick`) |
| Production RTL | SystemVerilog | Target for the ASIC flow | Yes (`rtl/br_brick.sv`) |
| Alternate RTL | Veryl | Generated brick; directed cycle-accurate comparison with SystemVerilog | Yes (`veryl/src/br_brick.veryl`) |
| Alternate RTL | Spade | Generated ALU slice, SRAM and instruction memory bank; incomplete | No |
| Verification / experiments | Hardcaml (OCaml) | Typed hardware description, fun and extra checks | Yes (`hardcaml_emulator --brick`) |

The Rust, OCaml, Hardcaml and SystemC models and the SystemVerilog core implement the spec in
[docs/isa.md](docs/isa.md) and print the same traces. [docs/verification.md](docs/verification.md)
lists the checks.

Veryl and Spade are HDLs written in Rust. The OCaml transpiler (`ocaml/transpiler`) emits them
from a bounded SystemVerilog subset. The Veryl sources cover the full brick.
`scripts/test_veryl_brick.sh` compares eight directed full-brick cases with SystemVerilog,
including caches, eFPGA configuration and every eTPU operand port: 11,712 paired cycles, with
three injected mutations detected. This is simulation regression, not formal equivalence or
physical signoff; see [the limits](veryl/test/README.md#limits). Spade is incomplete: it
covers the ALU slice and two leaf memories, not the full core or brick. The verification write-up
reports an exhaustive 4,096-input comparison of the Spade ALU with SystemVerilog, and directed and
randomized simulations of the memories with known controls and addresses.
See [docs/verification.md](docs/verification.md#ocaml-systemverilog-transpiler) for the checks and
their limits. The dev stage of the `Dockerfile` installs both toolchains.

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
- [docs/architecture.md](docs/architecture.md): the Matriochki brick (a 32-bit CPU with four eTPUs
  and four eFPGA bridges) and how bricks join.
  - [docs/brick_model.md](docs/brick_model.md): the Rust model of the full brick, and its differences from the RTL (section 9).
- [docs/development.md](docs/development.md): dev image, pinned tool versions and the Tiny Tapeout flow.
- [docs/physical_progress.md](docs/physical_progress.md): current production-top PDN/placement evidence,
  failed CTS/repair trials and remaining signoff blockers.
- [tiny_tapeout/docs/info.md](tiny_tapeout/docs/info.md): the Tiny Tapeout datasheet.

## Status

What is built, what is verified, what is open and what is deferred: [docs/STATUS.md](docs/STATUS.md).

## License

Apache License 2.0 ([LICENSE](LICENSE)). The attribution in [NOTICE](NOTICE) must be kept
in any copy or derivative work (section 4(d) of the license).

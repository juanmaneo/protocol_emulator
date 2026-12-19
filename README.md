# Matriochki: a protocol emulator

Matriochki is my entry to the [Jane Street protocol emulator ASIC
competition](https://blog.janestreet.com/protocol-emulator-asic-competition/). It is an
open-source, reprogrammable bit-banging engine. A program reads and writes pins with cycle
counting and precise timing, so protocols such as UART, SPI and I2C run as firmware instead of
fixed logic.

## Design

The name comes from Russian nesting dolls (матрёшки). Four-bit slices form byte lanes, four lanes
form a 32-bit CPU, and the CPU is one *brick*. One Tiny Tapeout ASIC is one brick. A digital
[cascade connector](docs/multi_brick_edge.md) joins bricks with coordinated stalls and pre-commit
trap handling; electrical pin allocation and board timing still need qualification.

A brick has a 32-bit CPU in the center, an eFPGA and a 64 × 16 data SRAM on the west side, and an
eTPU (a small matrix unit) on the east side. The CPU, the fabric and the eTPU share the SRAM
through an arbiter. A perimeter I/O corridor connects the brick to the Tiny Tapeout harness.

- [Architecture](docs/architecture.md): memory map, interfaces and floorplan.
- [Status](docs/STATUS.md): what is built, verified and still open.

![Routed brick: eFPGA over SRAM, instruction memory, the four tiny CPUs in a 2 x 2 U, eTPU](docs/brick_layout.png)

The snapshot is the routed production layout: every block is a hardened rectangle, placed west to
east as eFPGA over SRAM, instruction memory, the four tiny CPUs in a U, then the eTPU
([physical placement](docs/architecture.md#physical-placement)). The [3D GDS view](https://gds-viewer.tinytapeout.com/?model=https://juanmaneo.github.io/protocol_emulator/tinytapeout.oas&pdk=ihp-sg13cmos5l)
and [Tiny Tapeout Explorer](https://gds-explorer.tinytapeout.com/viewer?file=https://juanmaneo.github.io/protocol_emulator/tinytapeout.oas&pdk=ihp-sg13cmos5l)
show the latest CI streamout.

## Implementations

The same design is written in several languages. The models run the same programs, and the
hardware descriptions are checked against the SystemVerilog reference.

| Implementation | Language | Role |
| --- | --- | --- |
| Software model | Rust | Reference model; the tests and scripts compare against it |
| Software model | OCaml | First model; the Rust model was based on it |
| Transaction-level model | SystemC (C++23) | Model and testbench; full-brick topology |
| RTL (reference) | SystemVerilog | The hardware the Tiny Tapeout top wires together |
| Generated RTL | Veryl | Generated from the SystemVerilog; matches it cycle by cycle in simulation |
| Generated RTL | Spade | Full production brick and coordinated two-brick cascade co-simulated against SystemVerilog |
| Hardware model | Hardcaml (OCaml) | Full-brick model checked against directed and seeded RTL traces |

All the software models and the SystemVerilog core implement the [instruction set](docs/isa.md)
and print the same trace format. `scripts/test_hardcaml_brick.sh` also compares the full Hardcaml
brick against RTL, including shared-memory contention and concurrent instruction writes.

### Spade co-simulation

[Spade](https://spade-lang.org) generates the datapath and memory modules in `spade/src/`:
the ALU slice `pe_alu_slice`, and the SRAM and instruction memory bank. Icarus runs each
Spade module next to the SystemVerilog original and requires their outputs to match:

```sh
scripts/test_spade_alu.sh       # ALU: all 4096 input combinations
scripts/test_spade_memory.sh    # SRAM and instruction bank: 330,000 random cycles and directed checks
```

The memory runner regenerates `spade/src/br_sram.spade` and
`spade/src/pe_instruction_memory_bank.spade` from `systemverilog/rtl/`, so edit the
SystemVerilog, not the generated files. It needs Spade 0.21, Icarus Verilog and OCaml/Dune. To
use a local compiler, set `SPADE` to its path. Details are in [spade/test/README.md](spade/test/README.md).

`python3 spade/test/check_canonical.py --help` describes the full-nibble and eight-bank
instruction-memory co-simulation. `python3 spade/test/check_cpu.py --help` describes CPU checks
at 2, 3 and 8 nibbles. `python3 spade/test/check_brick.py --help` covers the production brick
and optional coordinated two-brick cascade, with independent Hardcaml replay, signed eTPU jobs
and one functional IHP SRAM binding per brick. These are finite functional checks, not general
X/Z-control or physical SRAM equivalence. The [OCaml transpiler](ocaml/transpiler/README.md)
generates both HDLs from a bounded SystemVerilog subset. See
[verification](docs/verification.md#ocaml-systemverilog-transpiler), including simulator provenance.

## Competition

- Target: Tiny Tapeout IHP CMOS5L shuttle (PDK `ihp-sg13cmos5l`), 8 × 4 tiles.
- Deadline: January 18, 2027.

Checklist:

- [x] Architecture and instruction set documentation
- [x] Assembler and toolchain, with examples: UART, SPI, I2C and USB 1.1 low-speed ACK
- [x] SystemVerilog RTL and tests
- [x] Verification write-up
- [x] Tiny Tapeout CMOS5L hardening and precheck: hardened blocks in the U floorplan, 10.4 ns
  met on all corners, DRC, LVS and antenna clean, precheck and gate-level tests passed.
- [x] Public repository

## Quick start

From the repository root, run the example. Cargo builds the Rust model first:

```sh
cargo run -q -- examples/toggle.hex 20      # cycle, pc, pins_out
```

Build and test the SystemC model with `cargo xtask systemc test`. Run its full style,
lint and compiler gate with `cargo xtask systemc check`. The development container and
pinned tools are described in [docs/development.md](docs/development.md), and the complete
check list is in [docs/verification.md](docs/verification.md).

## Documentation

- [Instruction set](docs/isa.md): instructions, pipeline, trace format and assembly syntax.
- [Protocols](docs/protocols.md): pin maps and timing for each example.
- [Bit-banging rates](docs/rate_ceiling.md): cycles per bit and maximum line rate per example.
- [QDF/1 depth feed](docs/qdf.md): bit-banged examples, host publisher and Arty pin driver.
- [Standalone ULPI USB device](docs/usb_ulpi.md): FS enumeration, bulk transfers and integration limits.
- [CPU-fed USB serializer](examples/usb_cpu_tx.md): production-wrapper pin tests and safe underrun.
- [Verification](docs/verification.md): every check, its gate and its command.
- [Architecture](docs/architecture.md) and [brick model](docs/brick_model.md).
- [Development](docs/development.md): container, pinned versions and the Tiny Tapeout flow.
- [Coding rules](coding_rules/): rules for every language in the repository, applied to all changes.
- [Status](docs/STATUS.md): open work, including component validation and signoff gates.
- [Arty A7-35T](docs/arty_a7.md) test board and [benchmark](docs/benchmark.md).
- [Tiny Tapeout datasheet](docs/info.md).

## Status

See [docs/STATUS.md](docs/STATUS.md). In short: the software models and the SystemVerilog implement
the single-brick topology, and Veryl and Spade translations are checked against SystemVerilog,
including coordinated cascades. Standalone USB peripherals and host-side USB3/USB4 processing
are implemented, not a physically qualified USB4 controller. The last full Rust snapshot passed
1,204 tests; final reviewed corrections pass focused tests, while fresh aggregate coverage and
full acceptance reruns are disk-blocked. The committed Tiny Tapeout wrapper places its blocks as
hardened rectangles, routes at 10.4 ns with setup and hold met on all three corners, clean DRC,
LVS and antenna, and passes the pinned Tiny Tapeout precheck and the gate-level tests.
See [verification](docs/verification.md) for exact scopes and tools.

## AI usage

I used AI, mainly through OpenRouter and my own tool
[ai-router-rs](https://github.com/juanmaneo/ai-router-rs), because I work alone and do not have
infinite time to work on this while having a day job. Most SystemC C++23 code was written by hand and
then completed with autocomplete.
All Rust and OCaml code is AI-generated and checked against the coding rules I wrote. The HDL was
produced with this repository's transpiler and refined with AI. Verification and VLSI work for Tiny
Tapeout were bootstrapped using Alliance and Coriolis from LIP6 together with Tiny Tapeout tooling.
For cost reasons, I used inexpensive models such as Luna and Haiku.

## License

Apache License 2.0 ([LICENSE](LICENSE)). Keep the attribution in [NOTICE](NOTICE) in any copy or
derivative work, as section 4(d) of the license requires.

# protocol_emulator

My entry to the [Jane Street protocol emulator ASIC
competition](https://blog.janestreet.com/protocol-emulator-asic-competition/):
an open-source, reprogrammable protocol emulator (bit-banging engine). It is a tiny CPU
with pin read/write, cycle counting and precise timing, so UART, SPI and I2C can be
implemented in firmware rather than fixed logic.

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
| Transaction-level model | SystemC | C++23 model and testbench on SystemC 3.0.3 |
| Production RTL | SystemVerilog | Target for the ASIC flow |
| Verification / experiments | Hardcaml (OCaml) | Typed hardware description, fun and extra checks |

The Rust, OCaml, Hardcaml and SystemC models and the SystemVerilog core implement the spec in
[docs/isa.md](docs/isa.md) and print the same traces. [docs/verification.md](docs/verification.md)
lists the checks.

## Competition

- Target: Tiny Tapeout IHP SG13G2 130 nm shuttle (PDK `ihp-sg13g2`), 8x4 tiles
  (per the competition rules)
- Deadline: January 18, 2027
- Submission checklist:
  - [x] Architecture and instruction set documentation
  - [x] Assembler/toolchain with example programs (UART, SPI, I2C)
  - [x] SystemVerilog RTL and tests
  - [x] Verification write-up
  - [x] Tiny Tapeout precheck passing
  - [ ] Public repository

## Development environment

The [Dockerfile](Dockerfile) builds the dev image with every toolchain: Rust (pinned in
`rust-toolchain.toml`, with the musl target), OCaml 5.3 with dune and Hardcaml, SystemC 3.0.3,
g++, clang++, clang-format, clang-tidy, Verilator, Icarus Verilog, Yosys, hyperfine, and the
Alliance and Coriolis EDA tools (v5.1.1 and v2.5.4, installed under `$ALLIANCE_TOP`).

Build from the repository root. The UID and GID must match the host so bind mounts stay
writable. `buildah bud` and `docker build` take the same arguments:

```sh
podman build -t protocol-emulator-dev --build-arg USER_UID=$(id -u) --build-arg USER_GID=$(id -g) .
```

Run with the project mounted at `/work`. On SELinux hosts (Fedora, RHEL), add `:Z` to the
volume option:

```sh
podman run --rm -it --userns=keep-id -v "$PWD":/work protocol-emulator-dev
```

Build output from both languages goes under `target/`, so `cargo clean` removes it. The image
sets `DUNE_BUILD_DIR` to `target/ocaml`. A `dune build` run outside the image must set it too.

## Software models

```sh
cargo run -q -- examples/toggle.hex 20      # Rust CLI: cycle pc pins_out
```

Every check and its command is in [docs/verification.md](docs/verification.md). `cargo xtask`
lists the repository tasks, and `cargo xtask examples` regenerates the `.hex` listings from the
`.asm` sources.

## Documentation

- [docs/isa.md](docs/isa.md): instruction set, pipeline, trace format and assembly syntax.
- [docs/protocols.md](docs/protocols.md): pin maps and timing for each protocol example.
- [docs/verification.md](docs/verification.md): every check, its gate and its command.
- [docs/arty_a7.md](docs/arty_a7.md): the Arty A7-35T test board and the FPGA flow.
- [docs/benchmark.md](docs/benchmark.md): speed of the Rust and OCaml models.
- [vlsi/README.md](vlsi/README.md): the Alliance and Coriolis flow and its results.
- [tiny_tapeout/docs/info.md](tiny_tapeout/docs/info.md): the Tiny Tapeout datasheet, including
  how a program is loaded.

## Status

Verified:

- The dev image builds with Podman and with Buildah. Both images pass the tool smoke test:
  every toolchain starts, `cgt` and `asimut` run, and `python3 -c 'import coriolis'` succeeds.
  The Docker build was verified in an earlier session.
- The Tiny Tapeout precheck passes (see [docs/verification.md](docs/verification.md#tiny-tapeout)).
- The core maps onto the Alliance sxlib cells with Yosys, and the netlist matches the RTL.
- Alliance place and route is done, and DRC passes on the layout. Extraction works. See
  [vlsi/README.md](vlsi/README.md).
- The Arty A7 OLED design synthesizes, meets 100 MHz timing, passes DRC and produces a bitstream;
  its complete OLED stream passes simulation. The previous bitstream was programmed, but the OLED
  stayed dark; the updated power-save fix awaits a board retest (see
  [docs/arty_a7.md](docs/arty_a7.md)).

Not done or not verified:

- LVS is blocked by a crash in `lvx`, and `graal` has not been run. See
  [vlsi/README.md](vlsi/README.md).
- Reflash the updated Arty A7 bitstream and verify the OLED on hardware; the NIC100 Ethernet demo
  remains future work (see [docs/arty_a7.md](docs/arty_a7.md)).
- The public repository is the author's remaining step.

## License

Apache License 2.0 ([LICENSE](LICENSE)). The attribution in [NOTICE](NOTICE) must be kept
in any copy or derivative work (section 4(d) of the license).

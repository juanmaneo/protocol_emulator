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

- Target: Tiny Tapeout IHP CMOS5L shuttle (PDK `ihp-sg13cmos5l`), 8x4 tiles
  (per the competition rules)
- Deadline: January 18, 2027
- Submission checklist:
  - [x] Architecture and instruction set documentation
  - [x] Assembler/toolchain with example programs (UART, SPI, I2C, USB 1.1 low-speed ACK)
  - [x] SystemVerilog RTL and tests
  - [x] Verification write-up
  - [x] Tiny Tapeout CMOS5L precheck passing
  - [x] Public repository

## Development environment

The [Dockerfile](Dockerfile) builds the dev image with Rust (pinned in `rust-toolchain.toml`,
with musl as the default target and GNU for Marlin's dynamic Verilator backend), OCaml 5.3 with
dune and Hardcaml, SystemC 3.0.3, Veryl, Spade, g++, clang++,
clang-format, clang-tidy, Verilator, Icarus Verilog, Yosys, shellcheck, shfmt, dash, zsh,
hyperfine, `uv` and Python test tools.
Marlin is a Rust dependency used to drive Verilated hardware from tests. The image also includes
LibreLane 3.1.0.dev4 with its matching EDA tools. The Tiny Tapeout flow script
(`scripts/tt_precheck.sh`) uses the same pinned LibreLane version and its own precheck environment.
Run LibreLane's built-in smoke test with `librelane --smoke-test` inside the image.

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
- [docs/architecture.md](docs/architecture.md): proposal for a 32-bit grid of four tiny CPUs with eFPGA bridges and eTPUs. Not implemented.
- `crates/partitioner`: places software on that grid and writes the placement, routes and per-CPU listings. The checks are in [docs/verification.md](docs/verification.md#partitioner).
- [tiny_tapeout/docs/info.md](tiny_tapeout/docs/info.md): the Tiny Tapeout datasheet, including
  how a program is loaded.

## Status

Verified:

- The Tiny Tapeout IHP CMOS5L 8x4 design hardens and passes precheck. Area, timing and the SRAM
  evaluation are recorded in [docs/verification.md](docs/verification.md#recorded-cmos5l-result-30-november-2026).
- The Arty A7-35T bitstream was programmed and the OLED was verified on hardware. It displays
  `SPI DEMO` and continuously refreshed SPI traces that move from left to right; see
  [docs/arty_a7.md](docs/arty_a7.md).
- The Docker dev image builds with LibreLane 3.1.0.dev4, its EDA toolchain, and `uv`;
  `librelane --version` and `librelane --smoke-test` pass in the image. The LibreLane version
  matches `scripts/tt_precheck.sh`.

Not yet verified or implemented:

- The bridge (`rtl/br_bridge.sv`) with its eFPGA and SRAM macro has been hardened with LibreLane on
  CMOS5L. A standalone four-client SRAM arbiter is now in RTL and simulation, but is not wired into
  that hardened bridge yet. Neither is in the submitted design. See
  [docs/verification.md](docs/verification.md#bridge-fabric).
- The eTPU has a Rust model, SystemVerilog RTL, cycle-by-cycle Marlin checks, and standalone
  CMOS5L hardening. The 32-bit grid and the bridge-to-eTPU/CPU memory path are not in RTL yet.
- The partitioner places programs and buffers, but it is not tied to the RTL, so its cost figures are
  estimates until the grid is built.
- The clock is a working 50 MHz target (`config.json` sets a 20 ns period). The final value comes from the worst path after place and route.
- USB support currently stops at the USB 1.1 low-speed ACK waveform. Full-speed is not feasible at
  the current 50 MHz timing resolution; high-speed, SuperSpeed and USB4 need PHY/SerDes hardware.
  The timing analysis and USB-IF source are in
  [docs/protocols.md](docs/protocols.md#usb-11-low-speed-ack).
- The NIC100 Ethernet demo is not implemented; the current Arty top leaves JA/JB unused.

## License

Apache License 2.0 ([LICENSE](LICENSE)). The attribution in [NOTICE](NOTICE) must be kept
in any copy or derivative work (section 4(d) of the license).

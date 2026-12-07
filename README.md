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
  - [x] Tiny Tapeout CMOS5L precheck passing (latest GitHub Actions run passed the precheck)
  - [x] Public repository

## Development environment

The [Dockerfile](Dockerfile) builds the dev image with Rust (pinned in `rust-toolchain.toml`,
with musl as the default target and GNU for Marlin's dynamic Verilator backend), OCaml 5.3 with
dune and Hardcaml, SystemC 3.0.3, Veryl, Spade, g++, clang++,
clang-format, clang-tidy, Verilator, Icarus Verilog, Yosys, shellcheck, shfmt, dash, zsh,
hyperfine, the Docker CLI, `uv` and Python test tools.
Marlin is a Rust dependency used to drive Verilated hardware from tests. The `hw_marlin` Cargo
build compiles pinned Verilator v5.054 from source, so its tests do not rely on a runner-installed
Verilator. It uses Mozilla sccache for Verilator's C++ build when available and compiles directly
when it is not; the dev image includes pinned sccache and the source-build prerequisites. The image
follows the Tiny Tapeout
`ttihp27a` toolchain for the IHP CMOS5L target: LibreLane 3.1.0.dev8, Icarus Verilog
13.0, Python 3.11.14, `tt-support-tools` commit `53ac72e47ea11d042505263ca35e0a7683d12a86`,
and PDK commit `e73adb4045731ddec21634146d536380057f6a26`. These pins are defined in the root
[Dockerfile](Dockerfile) and shared with `scripts/tt_precheck.sh` through environment variables.
Tiny Tapeout hardening and precheck launch pinned containers through the Docker CLI. When running
those commands inside the dev image, mount the host Docker socket and mount the project at the same
absolute path used on the host; nested containers need to access those source and PDK paths.
Run LibreLane's built-in smoke test with `librelane --smoke-test` inside the image. Run
`scripts/tt_precheck.sh build` to harden locally, `scripts/tt_precheck.sh precheck` to run the
Tiny Tapeout precheck, or omit the argument to run both. If a build or venv setup is interrupted,
preserve its artifacts and retry with separate paths, for example:
`TT_BUILD_DIR=target/tt-build-retry TT_VENV_DIR=target/tt-venv-retry scripts/tt_precheck.sh build`.

Build from the repository root. Match the image UID and GID to the host so bind mounts stay
writable. The Dockerfile is designed for Docker, Podman and Buildah:

```sh
docker build -t protocol-emulator-dev --build-arg USER_UID=$(id -u) --build-arg USER_GID=$(id -g) .
podman build -t protocol-emulator-dev --build-arg USER_UID=$(id -u) --build-arg USER_GID=$(id -g) .
```

For normal development, mount the project at `/work`. On SELinux hosts (Fedora, RHEL), add `:Z`
to the volume option:

```sh
docker run --rm -it -v "$PWD":/work protocol-emulator-dev
podman run --rm -it --userns=keep-id -v "$PWD":/work protocol-emulator-dev
```

To run `scripts/tt_precheck.sh` from inside Docker, give the container access to the host Docker
socket and mount the repository at its absolute host path so LibreLane's nested container can read
it. The socket grants host-level control to the container:

```sh
docker run --rm -it --user "$(id -u):$(id -g)" \
  --group-add "$(stat -c '%g' /var/run/docker.sock)" \
  -e HOME="$PWD" -v /var/run/docker.sock:/var/run/docker.sock \
  -v "$PWD:$PWD" -w "$PWD" protocol-emulator-dev
```

Build output from both languages goes under `target/`, so `cargo clean` removes it. The image
sets `DUNE_BUILD_DIR` to `target/ocaml`. A `dune build` run outside the image must set it too.

## OCaml SystemVerilog transpiler

An experimental OCaml compiler lives in `ocaml/transpiler`. It parses a deliberately small
SystemVerilog subset and emits Veryl or Spade source; unsupported constructs return an explicit
error instead of being copied through with potentially changed semantics. The initial slice covers
simple modules with scalar/packed ports, logic declarations, and continuous assignments. It does not yet lower clocked processes, parameters, packages, signed ports, or signed arithmetic.

From the `ocaml/` directory in the dev container:

```sh
opam exec -- dune build @all
opam exec -- dune runtest
opam exec -- dune exec ./transpiler/bin/main.exe -- veryl ../rtl/pe_alu_slice.sv ../target/pe_alu_slice.veryl
```

Spade lowering supports the unsigned combinational subset used by `rtl/pe_alu_slice.sv`; it is
not a full-core transpiler. Unsupported operators, nonzero-based part-selects, signed values, and
sequential processes fail explicitly instead of being emitted with altered semantics. Run
`scripts/test_spade_alu.sh` from the repository root in the dev image to build and test the
transpiler, compile the generated Spade, and compare the emitted hardware with the SystemVerilog
ALU for all 4096 input combinations. The exhaustive bench is in `spade/test/tb_alu.sv`. The
Spade source `spade/src/pe_alu_slice.spade` is generated by the transpiler on every run of that
script; edit the SystemVerilog, not the generated file.

The first Veryl module, `veryl/src/pe_alu_slice.veryl`, is generated by this OCaml transpiler;
`veryl/src/pe_pkg.veryl` carries the constants used by that slice. The rest of the core is not
translated yet.

From the repository root in the dev container, check and build the Veryl project:

```sh
cd veryl
veryl fmt --check
veryl check
veryl build
```

## Software models

```sh
cargo run -q -- examples/toggle.hex 20      # Rust CLI: cycle pc pins_out
```

Every check and its command is in [docs/verification.md](docs/verification.md). `cargo xtask`
lists the repository tasks, and `cargo xtask examples` regenerates the `.hex` listings from the
`.asm` sources.

## SystemVerilog simulation

Run these from the repository root in the dev container:

- `scripts/sv_check.sh`: rejects `negedge` in `rtl/`, `tb/` and `tiny_tapeout/`; runs Verilator
  `-Wall` lint and Yosys synthesis (`check -assert`) on the core, wrapper, `br_efpga`, `br_sram`,
  `br_sram_arbiter`, `br_efpga_client`, `br_sram_macro`, `br_bridge`, `br_cache`, `etpu`,
  `etpu_port`, `br_etpu_tile`, `pe_cache`, `pe_cache_bridge` and `pe_cache_hier`; runs each Icarus
  bench, which must print PASS; checks the core and wrapper against
  the Rust CLI on several pin inputs, and the eTPU RTL against the Rust vectors. It runs 200 cycles
  by default, and any warning fails the run.
- `scripts/fpga_test.sh`: Icarus test of the Arty A7 top. It decodes the OLED SPI stream to catch
  pin-map regressions.
- `scripts/test_spade_alu.sh`: builds the OCaml transpiler, compiles the generated Spade and checks
  it against the SystemVerilog ALU for all 4096 inputs.

Sources carry no `timescale`, to match the Tiny Tapeout template. Icarus gets its default time unit
from `scripts/timescale.f` through `iverilog -c`. The SRAM macro and bridge compiles put
`scripts/timeunit.sv` first, so the PDK models (`timescale 1ns/10ps`) come last. These compiles are
warning-free under `sv_check.sh`; the PDK files are not edited.

## Documentation

- [docs/isa.md](docs/isa.md): instruction set, pipeline, trace format and assembly syntax.
- [docs/protocols.md](docs/protocols.md): pin maps and timing for each protocol example.
- [docs/verification.md](docs/verification.md): every check, its gate and its command.
- [docs/arty_a7.md](docs/arty_a7.md): the Arty A7-35T test board and the FPGA flow.
- [docs/benchmark.md](docs/benchmark.md): speed of the Rust and OCaml models.
- [docs/architecture.md](docs/architecture.md): proposal for a 32-bit grid of four tiny CPUs with eFPGA bridges and eTPUs. The bridge, eTPU, bridge cache, eFPGA client, a bridge with two eTPUs (`br_etpu_tile`) and an L1/L2/L3 data cache hierarchy (`pe_cache_hier`) are in RTL; the grid itself is not built.
- `crates/partitioner`: places software on that grid and writes the placement, routes and per-CPU listings. The checks are in [docs/verification.md](docs/verification.md#partitioner).
- [tiny_tapeout/docs/info.md](tiny_tapeout/docs/info.md): the Tiny Tapeout datasheet, including
  how a program is loaded.

## Status

Reported by the author, not re-verified in this checkout:

- The Arty A7-35T OLED was reported to display `SPI DEMO` and continuously refreshed SPI traces
  that move from left to right. No hardware log, photo or bitstream record is in this repository;
  see [docs/arty_a7.md](docs/arty_a7.md).
- The Docker dev image was reported to build with LibreLane 3.1.0.dev8, its EDA toolchain, and
  `uv`, and `librelane --version` and `librelane --smoke-test` were reported to pass in the image.
  The image and `scripts/tt_precheck.sh` share the current Tiny Tapeout IHP CMOS5L tool and PDK pins.
- The latest GitHub Actions run passed the full test suite, including the Tiny Tapeout CMOS5L
  precheck. A newer local hardening with the block placement regions (`tiny_tapeout/src/pdn_regions.tcl`)
  completed with zero DRC, LVS, antenna, slew, fanout, or capacitance violations, and its local
  precheck passed. It has not been run on GitHub Actions yet.

Not yet verified or implemented:
- The bridge (`rtl/br_bridge.sv`) has four SRAM arbiter clients: client 0 is the CPU cache
  (`br_cache`, 2 lines) and client 3 is the eFPGA serial client (`br_efpga_client`). The arbiter
  broadcasts every accepted write for cache invalidation. It is hardened with LibreLane 3.1.0.dev8
  and PDK `e73adb40` (run `br_bridge_A7`, `scripts/librelane/br_bridge_harden.sh`) with a real SDC:
  DRC, LVS, antenna, slew, fanout and cap are all clean, setup slack +5.93 ns and hold +0.116 ns.
  The flow keeps one `RSZ-0065` advisory from the 150 µm wire-length cap that the SRAM pins need.
  None of this is in the submitted design. See
  [docs/verification.md](docs/verification.md#fabric-with-the-sram-macro).
- `rtl/br_cache.sv` is a direct-mapped, write-through, no-write-allocate cache of 16-bit SRAM words.
  It invalidates lines on other clients' writes. `br_bridge` instantiates it on client 0, with
  `CPU_CACHE_LINES = 2` by default. It is checked in simulation.
- The eTPU has a Rust model, SystemVerilog RTL, cycle-by-cycle Marlin checks, and standalone
  CMOS5L hardening (historical, LibreLane 3.1.0.dev4). `rtl/etpu_port.sv` feeds it weights and activations from the bridge SRAM
  and writes the results back. `rtl/br_etpu_tile.sv` puts an `etpu_port` and an `etpu` on each of
  arbiter clients 1 and 2 of one bridge; it is checked in simulation, not hardened, and not in the
  submitted design. One eTPU fed from its two bridges (a dual-port eTPU) is not in RTL, and neither
  is the 32-bit grid.
- `rtl/pe_cache_hier.sv` is the grid's L1/L2/L3 data cache hierarchy (8 L1s of 4 bits, 4 L2s of 8
  bits, one 32-bit L3) in front of client 0 of four bridges. It is checked in simulation against
  four real bridges. The ISA has no load or store, so it is not connected to the CPU, and it is not
  in the submitted design. See [docs/architecture.md](docs/architecture.md#cache-hierarchy).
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

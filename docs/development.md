# Development environment

The [Dockerfile](../Dockerfile) builds the dev image with Rust, OCaml with dune and Hardcaml,
SystemC, Veryl, Spade, g++, clang++, clang-format, clang-tidy, Verilator, Icarus Verilog, Yosys,
shellcheck, shfmt, dash, zsh, hyperfine, the Docker CLI, `uv` and Python test tools. Versions and
pins are in [Current pins](#current-pins).

Marlin is a Rust dependency used to drive Verilated hardware from tests. The `hw_marlin` Cargo
build compiles Verilator from source, so its tests do not rely on a runner-installed Verilator. It
uses Mozilla sccache for Verilator's C++ build when available and compiles directly when it is not;
the dev image includes pinned sccache and the source-build prerequisites.

## Current pins

| Component | Pin |
| --- | --- |
| Rust | Toolchain pinned in [`rust-toolchain.toml`](../rust-toolchain.toml). musl is the default target; GNU is used for Marlin's dynamic Verilator backend |
| Verilator | v5.054, built from source by the `hw_marlin` Cargo build; the image's `verilator` on PATH is LibreLane's 5.054 |
| OCaml | 5.3, with dune and Hardcaml |
| SystemC | 3.0.3 |
| LibreLane | 3.1.0.dev8 |
| Icarus Verilog | 13.0 with upstream #1730 backport, `v13_0+input-var-708c77e54073`; [shared installer, provenance and checks](../scripts/iverilog/README.md) |
| Python | 3.11.14 |
| tt-support-tools | commit `53ac72e47ea11d042505263ca35e0a7683d12a86` |
| PDK | commit `e73adb4045731ddec21634146d536380057f6a26` |
| Tiny Tapeout toolchain | `ttihp27a` for the IHP CMOS5L target; the rows above follow it |

The root [Dockerfile](../Dockerfile) defines the image pins and shares Tiny Tapeout pins with
`scripts/tt_precheck.sh` through environment variables. Icarus uses the exact source and patch
pins in [`scripts/iverilog/pins.sh`](../scripts/iverilog/pins.sh); Docker and CI call the same
installer. The image installs it under `/opt/iverilog`; its complete patched source, recipe
and upstream licenses are in `/opt/iverilog/share/doc/iverilog/`, including
`corresponding-source.tar.gz`.

## Build the image

Build from the repository root. Match the image UID and GID to the host so bind mounts stay
writable. The Dockerfile is designed for Docker, Podman and Buildah:

```sh
docker build -t protocol-emulator-dev --build-arg USER_UID=$(id -u) --build-arg USER_GID=$(id -g) .
podman build -t protocol-emulator-dev --build-arg USER_UID=$(id -u) --build-arg USER_GID=$(id -g) .
```

## Run the image

For normal development, mount the project at `/work`. On SELinux hosts (Fedora, RHEL), add `:Z`
to the volume option:

```sh
docker run --rm -it -v "$PWD":/work protocol-emulator-dev
podman run --rm -it --userns=keep-id -v "$PWD":/work protocol-emulator-dev
```

## Build `std::stacktrace` support

The development image builds `libstdc++_libbacktrace.a` automatically. To build
it separately, use a GCC source tree matching the selected GCC compilers:

```sh
CC=gcc-14 CXX=g++-14 cargo xtask build-libstdcxx-backtrace /path/to/gcc-source target/libbacktrace
```

## Tiny Tapeout flow

Tiny Tapeout hardening and precheck launch pinned containers through the Docker CLI. To run
`scripts/tt_precheck.sh` from inside Docker, give the container access to the host Docker socket and
mount the repository at its absolute host path so LibreLane's nested container can read it. The
socket grants host-level control to the container:

```sh
docker run --rm -it --user "$(id -u):$(id -g)" \
  --group-add "$(stat -c '%g' /var/run/docker.sock)" \
  -e HOME="$PWD" -v /var/run/docker.sock:/var/run/docker.sock \
  -v "$PWD:$PWD" -w "$PWD" protocol-emulator-dev
```

Run `scripts/tt_precheck.sh build` to harden locally, `scripts/tt_precheck.sh precheck` to run the
Tiny Tapeout precheck, or omit the argument to run both. `scripts/tt_precheck.sh pdk` only installs
the pinned PDK under `target/pdk`, with ciel in `target/ciel-venv`; the RTL tests that read its SRAM
models need it, and CI runs it before the cocotb suite. If a build or venv setup is interrupted,
preserve its artifacts and retry with separate paths, for example:

```sh
TT_BUILD_DIR=target/tt-build-retry TT_VENV_DIR=target/tt-venv-retry scripts/tt_precheck.sh build
```

Run LibreLane's built-in smoke test with `librelane --smoke-test` inside the image.

## Rust task runner

Repository workflows implemented in Rust are run through `cargo xtask`. For example,
`cargo xtask benchmark [cycles]` builds the Rust and OCaml models, runs hyperfine on
`examples/toggle.hex`, and refreshes `docs/benchmark.md` (default: 5,000,000 cycles). The
`scripts/bench.sh` entry point remains as a compatibility wrapper. Run `cargo xtask` without a
command to list available tasks.

## Python checks

Install `test/requirements-dev.txt` and `test/requirements.txt` in a virtual environment; reinstall
them in existing environments after dependency-pin changes. Ruff 0.17.5 supports the repository's
unchanged lint selectors; older Ruff 0.15.12 cannot parse them. Mypy remains pinned to 1.20.0.
The formatter also checks configured Markdown code blocks. For a whole-repository mypy invocation,
use `--strict --explicit-package-bases` and the environment containing the test dependencies.
Run the Python tests together from the repository root with:

```sh
python -m pytest -q fpga ocaml/transpiler/test scripts spade/test test veryl/test
```

The staged-flow package keeps its `test_physical_config` module distinct from the wrapper test
with the same basename. Optional physical integrations report skips unless their documented
images and saved inputs are supplied; a skip is not physical validation.

## Output directories

Build output from both languages goes under `target/`, so `cargo clean` removes it. The image
sets `DUNE_BUILD_DIR` to `target/dune/ocaml`. A `dune` command run outside the image must set it
too (from `ocaml/`, use `DUNE_BUILD_DIR=../target/dune/ocaml`).

## Scratch files

Use `target/tmp` for scratch files, not `/tmp`.

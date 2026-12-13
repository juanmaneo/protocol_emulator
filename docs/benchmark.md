# Software model benchmark

Written by `cargo xtask benchmark`. Re-run the task rather than editing this file.

Program: `examples/toggle.hex`, 5000000 cycles, trace to `/dev/null`.
Machine: AMD Ryzen 7 5800U with Radeon Graphics, 16 threads, Linux x86_64. Load average at start: 2.23 7.27 8.06.
Rust: `cargo build --release`. OCaml: `dune build --profile release` (ocamlopt, native).

| Command | Mean [ms] | Min [ms] | Max [ms] | Relative |
|:---|---:|---:|---:|---:|
| `/work/target/x86_64-unknown-linux-musl/release/protocol_emulator /work/examples/toggle.hex 5000000` | 751.5 ± 120.0 | 552.9 | 850.6 | 1.00 |
| `/work/target/dune/ocaml/default/bin/main.exe /work/examples/toggle.hex 5000000` | 1832.6 ± 96.1 | 1750.6 | 2054.1 | 2.44 ± 0.41 |

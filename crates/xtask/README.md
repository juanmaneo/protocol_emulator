# xtask

Repository automation. Run it from the repository root as `cargo xtask <task>`. Running it with no
task, or with an unknown one, prints the list of tasks.

The main tasks:

| Task | What it does |
| --- | --- |
| `coverage` | Measures the `protocol_emulator` crate; fails below 100% |
| `examples [name...]` | Assembles `examples/*.asm` into `.hex` files |
| `usb-fs-data <data0|data1> [hex-byte...]` | Generates a NOP-padded 64-word Full-Speed DATA packet image |
| `diff-traces [cycles]` | Checks the OCaml, Hardcaml and SystemC models match the Rust model |
| `sv-check [cycles]` | Lints, synthesizes and simulates the RTL against the Rust model |
| `systemc [action]` | Builds, tests, formats or lints the SystemC model |
| `librelane [--dry-run] <config> <run-tag>` | Runs LibreLane in its container |
| `tt-precheck [build\|precheck]` | Hardens the Tiny Tapeout project and runs its precheck |

Other tasks cover the FPGA flow, the HDL checks, the benchmark and the compiler matrix. The full
list is in `crates/xtask/src/lib.rs`.

For example, `cargo xtask usb-fs-data data0 FF 01` prints a complete 64-word image to standard
output. Payload bytes are hexadecimal; omitting them generates a zero-length DATA packet. The
packet must fit the CPU instruction memory before NOP padding.

## Run the tests

```sh
cargo test -p xtask
```

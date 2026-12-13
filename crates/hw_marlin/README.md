# hw_marlin

Checks the eTPU RTL against the `etpu` software model. It simulates `systemverilog/rtl/etpu.sv`
with Verilator, through the Marlin test harness, and compares every output with the model.

The build script downloads and builds the pinned Verilator. It needs network access, `curl`,
`tar`, `autoconf`, `make` and a C++ compiler. Cargo reruns the script only when `build.rs` or
`PATH` changes.

## Run the tests

```sh
cargo test -p hw_marlin
```

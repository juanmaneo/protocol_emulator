# SystemC model

The model follows the [generic rules](../coding_rules/generic_rules.md) and
[C++23/SystemC rules](../coding_rules/systemc_cpp23_rules.md). Library code is header-only in
`include/pe`; `cli` and `tests` contain executable entry points.

Run `cargo xtask systemc test-compilers` for GCC and Clang builds and tests, or
`cargo xtask systemc check` for the full format, header-guard, clang-tidy and two-compiler gate.
Use the project development container when the host lacks `libstdc++_libbacktrace`.

## Address and error contracts

- `Brick::word` returns zero outside the CPU data-memory map. `Brick::set_word` ignores writes
  outside that map. Its argument names the two different values:
  `brick.set_word({.address = address, .value = value})`.
- Direct SRAM access (`Bridge::word`, `Bridge::set_word`, `Brick::sram`, `Brick::set_sram`) and
  SRAM grants require an address below `kSramWords`. Violating this programmer precondition
  reports a panic and exits with `kPanicStatus` (101), without throwing `std::out_of_range`.
- Direct register access (`Datapath::read_reg`, `Datapath::write_reg`, `Machine::reg`) similarly
  requires an index below `kNumRegs` and panics otherwise.
- Recoverable errors remain typed `Result` values: invalid fabric settings, programs too long,
  and CPU traps. Invalid fabric settings leave the configuration unchanged. `Brick::load_config`
  finishes the scan and update even when the CPU traps, and returns the first trap. Subsequent
  brick clocks keep advancing the peripherals and return that same CPU trap.

## Checked-access audit

The library retains `.at()` rather than replacing checked accesses with unchecked indexing:

| Access | Why the index is in range |
| --- | --- |
| `Bridge` SRAM | Every caller-supplied address is checked before access, including read and write grants. |
| `Bridge` request array | The arbiter reduces its client index modulo `kClients`. |
| `Brick` requests/responses | The loop is bounded by `kClients`; fixed CPU/eTPU/eFPGA client indices are 0, 1 and 2. |
| `Datapath` slice array | The loop is bounded by the array's compile-time slice count. |
| `Datapath` register RAM | Public register indices are checked before entering the slice loop. Decoded register fields also fit the register file. |
| `Machine` instruction memory | The PC starts at zero; fetch increments wrap modulo `kImemWords`; decoded jump targets are six-bit addresses. |
| `MatrixUnit` rows | Private row counters start at zero and advance modulo `kMatrixDim`; row loops use the same bound. |
| `EtpuPort` operands/results | Operand slots are fixed. Result stores use pairs 0/1 and 2/3; the write index resets to zero and increments only before the last result half. |

`tests/bounds_unit.h` exercises all valid SRAM/register addresses and runs invalid public calls
in child processes, distinguishing a panic exit from a leaked exception, normal return or signal.
`tests/brick_unit.h` covers fabric errors and unchanged configuration, CPU out-of-map behavior,
SRAM arbitration/latency, and peripheral progress across CPU traps.

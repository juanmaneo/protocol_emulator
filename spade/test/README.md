# Spade memory co-simulation

Runs the Spade leaf memories next to their SystemVerilog originals in Icarus Verilog and
checks that every output matches.

## Run it

From the repository root, with Spade 0.21, Icarus Verilog (`iverilog`, `vvp`) and OCaml/Dune:

```sh
scripts/test_spade_memory.sh
```

To use a locally installed compiler, point `SPADE` at its executable:

```sh
SPADE=target/tools/bin/spade scripts/test_spade_memory.sh
```

The script regenerates `spade/src/br_sram.spade` and
`spade/src/pe_instruction_memory_bank.spade` from `systemverilog/rtl/` on every run. Edit the
SystemVerilog, not those files. Generated Verilog, simulation binaries and logs go under
`target/spade-memory/`.

## What it checks

- **SRAM** (`tb_sram.sv`): random reads and writes, plus directed checks for reset values,
  disabled writes, output hold and write-through.
- **Instruction memory bank** (`tb_instruction_memory_bank.sv`): random accesses, plus directed
  checks for unwritten words, same-address read and write, and asynchronous address changes.

Each bench runs at several memory sizes and with several random seeds. The sizes are built by
changing only the parameter defaults of a copy of the RTL, so the same design logic is tested
at each size.

A run passes only when every simulation exits cleanly and prints its `PASS:` line. Any
warning, error or failed assertion stops the run. The script prints
`PASS: Spade memory suite` at the end.

## Limits

- These are leaf memories. The Spade ALU is tested separately (`scripts/test_spade_alu.sh`).
- The checks do not cover the CPU, the brick or the full hierarchy.
- Control and address inputs are driven with known values only. Unknown (`X`/`Z`) controls
  or addresses are not checked for equivalence.
- The Spade transpiler supports a bounded subset of SystemVerilog. A construct outside it
  fails during generation with an explicit error, not silently.

# Spade leaf-memory co-simulation

From the repository root, with OCaml/Dune, **Spade 0.21**, Icarus (`iverilog` and
`vvp`) and standard POSIX utilities on `PATH`:

```sh
scripts/test_spade_memory.sh
```

For a locally installed compiler, override its executable (not a shell command):

```sh
SPADE=target/tools/bin/spade scripts/test_spade_memory.sh
```

The runner resolves the repository from its own path, so it also works from another
working directory. A relative `SPADE` path is relative to the invocation directory.
It uses an isolated Dune build under `target/spade-memory/dune`, runs the transpiler
unit tests, and **regenerates only** `spade/src/br_sram.spade` and
`spade/src/pe_instruction_memory_bank.spade` from `systemverilog/rtl/` on every run. Edit the RTL,
not those generated sources. It does not regenerate Veryl or the Spade ALU, and
does not invoke `hdl_check.sh`.

## What is checked

The persistent benches are parameterized; the original SystemVerilog reference is
renamed and instantiated with the tested dimensions. Since Spade elaborates module
defaults rather than parameter overrides, size variants are transpiled from scratch
copies of the RTL with **only the parameter defaults changed**. No alternative memory
implementation is used. Generated Verilog, variants, simulation binaries and per-tool
and per-seed logs stay under `target/spade-memory/`.

| Bench | Sizes | Seeds | Random cycles per seed and size |
| --- | --- | --- | --- |
| `tb_sram.sv` | 64×16, 2×1, 4×7, 8×13 | 1, 42, 999 | 20,000 |
| `tb_instruction_memory_bank.sv` | 8×16, 4×16, 2×16 | 1, 42, 999 | 10,000 |

That is 21 simulations and 330,000 random cycles, plus directed checks:

- SRAM: initially unknown output and every unwritten word, disabled writes, output
  hold before the rising edge and while disabled, write-through, and full-array reads.
- Instruction bank: unwritten words, disabled writes, synchronous writes, same-address
  read/write, and asynchronous read-address changes without another rising edge.
- Both: explicitly write unknown data, check it survives disabled writes, then overwrite
  it with known data. Comparisons use `!==`, so unknown-versus-known differences fail.

Controls and addresses are always known bits; these tests **do not claim equivalence
for X/Z controls or addresses**. Directed known-data expectations supplement the RTL
comparison, so two equally undriven outputs cannot accidentally pass. A simulation must
exit successfully and print its exact size/seed-specific `PASS:` line. Warnings, errors,
`fatal`/`sorry` diagnostics, `$stop`, nonzero exits, or a missing PASS fail the runner;
there is no warning suppression. Success ends with `PASS: Spade memory suite ...`.

## Transpiler boundary: not a full brick

These are leaf memories, alongside the separately tested combinational ALU. The
OCaml Spade lowering supports default parameters, `$clog2`, constant size casts,
one rising-edge input clock, nonblocking whole-scalar/whole-word writes, nested
`if`/`else`, old-state reads, holds and last-assignment priority. Internal word arrays
can be unpacked or two-dimensional packed, zero-based, with 1–1024 words and 1–60-bit
words. Dynamic addresses require exact-width indexing of power-of-two depths ≥2;
other depths, including one word, require constant indices. Bounded ascending generate
loops can contain clocked processes owning disjoint constant words.

Unsupported constructs fail explicitly: parameter overrides, sequential instances,
multiple clocks/asynchronous resets, blocking or partial writes, declaration
initialization, sequential modules containing `bit` signals, overlapping process
drivers, whole-array operations, procedural loops/cases and other unsupported
operators or array shapes. The Veryl backend is separate. Neither this suite nor
these generated Spade sources implement or verify the full core/brick hierarchy.

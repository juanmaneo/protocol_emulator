# Target-brick Veryl simulation equivalence

Follow the [coding rules](../../coding_rules/README.md). From the repository root:

```sh
cargo xtask test-veryl-brick --keep
# Or directly, without building the Rust runner:
python3 veryl/test/brick_equivalence.py --keep
```

Requires Python 3, Icarus (`iverilog`, `vvp`) and Veryl. `VERYL` selects the compiler;
otherwise the runner searches `PATH`, then `target/tools/bin/veryl`. The measured run used
Veryl 0.23.0. `--keep` retains scratch artifacts on success; failures always retain them.

The runner copies only `veryl/src/`, `Veryl.toml` and `Veryl.lock` to a unique directory under
`target/tmp/`, then runs `veryl build`. It neither trusts existing `veryl/sv/` outputs nor
regenerates Veryl from RTL. Production RTL and newly compiled Veryl SV run in separate Icarus
elaborations with the same `systemverilog/testbench/veryl/tb_brick_equivalence.sv` and functional
SRAM model. Thus this checks the **checked-in Veryl**, not fresh RTL-to-Veryl translation.

## Current measured coverage

The current `br_brick` target has one CPU, one shared SRAM, one eFPGA and one eTPU;
unused external lanes are tied off. It is not the former four-fabric/cache hierarchy.
The regression runs **one deterministic program**, not eight parameterized cache cases:

- Loads 64 instruction words under reset and scans 176 configuration bits into eFPGA lane 0.
- Exercises CPU stores/loads through shared SRAM, expecting the output sequence
  `5A C3 77 06`.
- Routes an external start through the eFPGA to the eTPU and observes the CPU read back
  result `06` from shared SRAM.
- Requires one completed eTPU job, nonzero busy time and no retrigger while start stays high.
  The measured busy time was 34 cycles.
- Compares **493 paired cycles, 18 fields** (excluding the cycle number), including inputs,
  CPU pins/PC/trap metadata, the packed link outputs, eFPGA outputs and eTPU status.
  It does not trace internal CPU/bridge/SRAM buses.

Trace comparison is exact, bitwise four-state comparison; X/Z are not wildcards. Reset-defined
outputs must be known and CPU link outputs must be known after cycle 75. The runner validates
row widths, contiguous cycle numbers and the final `END` marker. Independent testbench
assertions prevent two equally inactive designs from passing solely by trace agreement.

## Mutation sensitivity

Each mutant is compiled from its own generated-SV copy and must fail the bench, receive the
same input prefix and exhibit a public-output difference. The current bench fails early on
assertions, so mutant traces may be shorter than the unmutated run.

| Mutation | First public divergence in the measured run |
| --- | --- |
| Flip bit 0 of the CPU read response | Cycle 85, `pins_out`: `5A` vs `5B` |
| Clear eFPGA output bit 0 | Cycle 304, `ext_out`: `1` vs `0` |
| Feed `prod0` into the second MAC product slot instead of `prod1` | Cycle 413, `pins_out`: `06` vs `0C` |

One invocation builds Veryl once, compiles Icarus five times and runs five simulations
(two normal, three expected mutant failures). The measured run detected **3/3** mutations.
Two specific Icarus diagnostic classes are allowed by the existing runner: constant-select
sensitivity notices and constant-`always_comb` sensitivity warnings. Other compiler diagnostics
fail the run; this is not a claim of globally warning-free generated HDL.

## Limits and other checks

This is directed simulation, not formal equivalence, exhaustive ISA/arbitration coverage,
linked-brick validation, FPGA timing closure or physical-board validation. It does not cover
the old cache hit/invalidation scenarios, multiple eTPUs or alternate parameters.

Checked-in Veryl is generated with the [canonical formatting pipeline](../../ocaml/transpiler/README.md#working-on-generated-hdl):
transpile, `veryl fmt` twice, then mandatory `veryl fmt --check` and `veryl build`.
Veryl 0.23.0 needs the second pass to realign wrapped grid indices. The public prefix gate
checks formatting of the checked-in project and byte-identical regeneration of all 25 current
RTL outputs. The retained `pe_carry_hop.veryl` has no current RTL input and is format-checked
only. A fresh source-only project also passes `veryl check`, `veryl build` and warning-fatal
Verilator lint through `cargo xtask hdl-check`. Avoid copying path-dependent build metadata
into a new project.

`scripts/test_veryl_checks.sh` (or `cargo xtask test-veryl-checks`) regenerates all current
`systemverilog/rtl/` inputs and checks 12 generated plus 12 authored parameter-error tops,
compiler-failure rejection and a deliberately broken parameter guard. It also invokes the
compiled index/four-state fixture and production CPU/eTPU prefix regressions against both
authored and regenerated HDL. The CPU uses 2, 3, 5 and 8 slices; the eTPU uses accumulator
widths 8, 17, 24 and 32. Operands include X/Z and results use exact four-state comparison.
Unlike the existing brick runner, the prefix gate rejects all Icarus diagnostics.
**The public command passes**, including constant X/Z and signed assignment-context checks,
named generate hierarchy, mixed continuous/child-output slices and the final broken-guard
mutation. The emitter keeps continuous expression evaluation on native four-state nets
and bridges ports/instance connections with whole-value copies; no diagnostic filter was
added. See the report for exact commands and the remaining bounded-subset limitations.

See [the Models/HDL validation report](../../ocaml/transpiler/VALIDATION.md) for exact commands,
Spade translation blockers, Arty synthesis results and the remaining hardware/toolchain gates.

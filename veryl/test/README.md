# Full-brick Veryl simulation equivalence

From the repository root:

```sh
scripts/test_veryl_brick.sh
scripts/test_veryl_brick.sh --keep
```

Requires Python 3, `iverilog`, `vvp`, and Veryl. `VERYL` selects the compiler;
otherwise the runner uses `PATH`, then `target/tools/bin/veryl`. Validated with
Veryl 0.23.0 and Icarus 13.0. No Docker, LibreLane, PDK installation, Rust/OCaml
build, or third-party Python packages are needed.

The runner copies `veryl/src/`, `Veryl.toml`, and `Veryl.lock` into a unique
`target/tmp/veryl-brick.*` directory and runs `veryl build` there. It does **not**
regenerate Veryl from RTL: doing that could hide drift in the checked-in Veryl
sources. `veryl/sv/` and other existing build products are not modified or trusted.
The production `systemverilog/rtl/` and freshly generated SV are compiled in **separate** Icarus
elaborations with the identical `systemverilog/testbench/veryl/tb_brick_equivalence.sv`. There is no renaming,
collision between module/package names, rewriting of normal generated SV, or
replacement of the CPU/cache/eFPGA/eTPU implementations.

Both use the repository's functional SRAM model,
`systemverilog/testbench/macro/RM_IHPSG13_1P_64x16_c2_sim.sv`, rather than the lint stub. Unwritten SRAM and
unreset registers remain unknown. Scratch contains generated sources, all tool
logs, simulator binaries, and traces; failures always retain it, successful runs
remove it unless `--keep` is given. Every external command is printed with literal
resolved paths. Build/compile/simulation subprocess timeouts are 300/60/30 seconds;
the bench additionally has a 2,000-cycle watchdog.

## Stimulus and independent checks

All eight cases instantiate the **complete default standalone `br_brick`**.
The bench loads all 64 instruction words under reset, then shifts 176 configuration
bits into each eFPGA while the CPU is executing. Inputs change after the rising
edge, and the stimulus schedule never depends on DUT outputs. Each case lasts
exactly **1,464 rising-edge samples**.

| Case | eTPU | Operand port | SRAM bridge | Expected result byte |
| --- | --- | --- | --- | --- |
| 0 | 0 | a | 0 | `06` |
| 1 | 0 | b | 1 | `00` (negative MAC, ReLU) |
| 2 | 1 | a | 0 | `0c` (negative times negative) |
| 3 | 1 | b | 2 | `23` |
| 4 | 2 | a | 3 | `06` |
| 5 | 2 | b | 1 | `00` (negative MAC, ReLU) |
| 6 | 3 | a | 3 | `0c` (negative times negative) |
| 7 | 3 | b | 2 | `23` |

Every unmutated simulation must independently check and report:

- Nine CPU reads (including their complete 32-bit response values), six stores,
  eight CPU pin-output changes, and the exact expected output sequence. Cache
  traffic covers bridges 1/2/3 plus the job's selected bridge (bridge 0 is exercised
  in cases 0 and 2).
- Exactly one read hit at each of L1, L2, and L3. Bridge-request counters must
  increase for misses and not increase across the L2/L3 hit output windows.
- eFPGA active configuration remains zero throughout scanning. All four bridges
  then exercise direct routes, a combinational XOR LUT and a registered inversion
  LUT. Checks before and after an edge verify the register's latency as well as
  the combinational paths, over all 16 high-nibble input patterns per bridge.
- The CPU caches a sentinel at the eTPU result address before starting the job.
  The CPU must subsequently read the actual MAC result, and bridge traffic must
  prove it did not reuse the stale cache entry. Both jobs generate exactly eight
  foreign halfword writes total, exercising cache snoop invalidation.
- Only the selected eTPU becomes busy, exactly two jobs complete, a held-high
  start does not retrigger, and a low-to-high start runs the second job. The CPU
  reads the second result too. The observed busy count is 68 cycles total.
- Finally, an illegal instruction traps at PC `21` with word `f080`; the CPU
  output must hold through the rest of the fixed run.

Assertions accumulate failures until the fixed run ends with a nonzero `$fatal`.
This lets mutation runs expose public-output divergence rather than stopping at
an earlier internal-data assertion. Normal runs require exit zero, exactly one
`PASS`, a coverage summary, and no runtime diagnostics/stderr.

## Four-state comparison

The trace captures **37 fields** on every edge at edge +1, after NBA/combinational
settling: nine input fields, all public outputs (including all eight brick-link
outputs), and CPU memory, four bridge memory, snoop and eTPU control buses.
Fields use binary, not hex, so individual unknown bits are preserved. Inactive
internal buses are compared too.

The comparison is exact, including `x` and `z`: matching unknowns compare equal,
but one-sided unknowns, X versus Z, a known-bit difference alongside an unknown,
missing fields, malformed widths and truncated/extra traces all fail. **There is
no X wildcard, initialization mask, ignored prefix, or two-state simulation.**
Comparator self-tests explicitly exercise known-bit, one-sided X/Z and
trace-length differences.

Reset-defined public outputs must be known starting at the first sampled reset
edge. Combinational brick-link outputs can depend on instruction memory while it
is being loaded; their four-state values are still compared, and they must be
known after cycle 75 (full program plus pipeline initialization). Each validated
case has 67 samples with public-output Xs. Some inactive internal buses remain
unknown much longer; these are still compared without masking. Across all eight
cases, 9,098 samples contain X/Z, including 536 with public-output X/Z.

A mismatch reports the first cycle, field and both exact bit strings. The
independent expected-result and activity assertions prevent two equally inactive
or equally wrong implementations from passing solely because their traces agree.

## Mutation sensitivity and counts

Three independent scratch copies of the generated SV are changed and recompiled:

1. Flip CPU read-response bit 0 at the brick's CPU connection: first public
   difference is `pins_out` at cycle 105.
2. Force eFPGA output bit 7 low: first public difference is `ext_out` at cycle 245,
   during the routing patterns (not reset).
3. Subtract the first MAC product rather than adding it: first public difference
   is the CPU's result on `pins_out` at cycle 874.

Each mutant must compile, finish a complete trace under the same input sequence,
fail the bench's checks, and differ in a **public output**. Compiler failures,
timeouts, internal-only differences and trace-length differences do not count as
mutation detections. Mutation sites are matched uniquely or the regression fails.

One invocation runs **one Veryl build, five Icarus compilations, and 19 simulations**
(16 normal, three expected mutant failures). It compares **11,712 paired cycles**
(23,424 normal simulated cycles), plus the mutation traces, and requires 3/3
mutations detected. Per implementation the eight cases cover 72 loads, 48 stores,
16 completed eTPU jobs, 64 foreign halfword writes, and eight L1/L2/L3 hits each.
Only two documented Icarus sensitivity diagnostic classes are allowed; on the
validated tools there are 960 constant-select notices and 27 constant-`always_comb`
notices per generated/mutant compilation, zero notices for the production compile.
All other compiler diagnostics fail the test. Full diagnostic logs are retained
with `--keep` or on failure.

## Limits

This is directed cycle-accurate simulation regression, **not formal equivalence**.
It covers default standalone parameters, not linked bricks, alternate cache sizes,
every CPU opcode, simultaneous jobs/arbitration stress, or arbitrary programs.
CPU setup values are byte-wide with zero upper lanes; the eTPU programs use one
nonzero weight/activation lane and check its signed/ReLU behavior, not an exhaustive
2x2 matrix/overflow suite. SRAM behavior is shared, so this cannot detect a defect
common to that model, nor prove PDK timing, physical implementation or analog
behavior. It tests the checked-in Veryl sources against production RTL, not the
RTL-to-Veryl transpiler regeneration step. `scripts/hdl_check.sh` is unchanged;
run this separate entrypoint to perform simulation.

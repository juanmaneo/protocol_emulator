# SystemVerilog rules

These rules add to `generic_rules.md` and win over it for SystemVerilog. The baseline is
SystemVerilog-2012, simulated with Icarus Verilog, and checked with Verilator and Yosys.

## 1. Done means verified
1. Minimum: run the project's fast check for one simulated cycle.
2. Full: run the full check. It runs the lint with warnings enabled, the synthesis check, the simulation
   with warnings enabled, and the trace comparisons. Read the output; do not trust the exit status alone.
3. Every warning is an error. Verilator and Yosys fail on a warning. Icarus does not, so the check also
   searches the simulator's output for "warning" and "sorry".

## 2. Clocking
1. Every state change happens on `posedge clk`. Design sources may not use `negedge`, and the project's
   check enforces it.
2. Testbenches may use `@(negedge clk)` to drive stimulus between clock edges. A testbench never holds
   state on the falling edge.
3. Write sequential logic as `always_ff @(posedge clk)` with nonblocking `<=`. Write combinational logic
   as `always_comb` or `assign`. Do not use `always @` in design sources.
4. Give each register group one `always_ff` block. Never assign one signal from two blocks.

## 3. Lint suppressions
1. Wrap a Verilator suppression around the smallest range that needs it:
   `/* verilator lint_off RULE */` ... `/* verilator lint_on RULE */`.
2. Put a comment that says WHY on the line above each suppression.
3. Never suppress a lint to hide a real width or latch problem. Fix the width.

## 4. Files, ports and names
1. Start every `.sv` file with the two SPDX lines used across the project:
   ```
   // SPDX-FileCopyrightText: <year> <copyright holder>
   // SPDX-License-Identifier: <license identifier>
   ```
2. Put one module or one package in each file. The file name is the module name.
3. List ports one per line, aligned, with the direction and type (`input  logic`, `output logic`), so a
   diff shows one changed signal.
4. Declare parameters as `parameter int` (or `bit`) with a default. Use `localparam` for values the module
   computes. Put shared constants in a package, not repeated in each module.
5. Compute address widths with `$clog2`.

## 5. Generated code
1. Never edit generated code. Change its source, and regenerate.
2. Keep the generator's supported subset in mind: a change that uses an unsupported construct fails in the
   generator, not in the simulator.

## 6. Testbenches
1. Name a testbench `tb_<unit>.sv`, and keep it with the other testbenches for its area.
2. On failure, a testbench calls `$fatal(1, "FAIL: ...")` and says what went wrong. It does not `$display`
   and continue.
3. A testbench that a check gates prints `PASS` on its own line when it succeeds. A testbench without that
   line cannot gate anything.
4. Drive inputs and check outputs on the clock edge. Compare with `!==`, so an `X` or `Z` fails the
   comparison.
5. A testbench for an error path checks the error output, not only the normal path.

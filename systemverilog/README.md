# SystemVerilog sources

Project-maintained SystemVerilog lives here, grouped by purpose:

- `rtl/` — synthesizable design sources
- `fpga/` — FPGA support and demonstration designs
- `tiny_tapeout/` — Tiny Tapeout top-level wrapper
- `testbench/` — simulation benches, grouped by the design or flow they test
- `templates/` — generated lint stubs
- `tools/` — shared tool inputs
- `librelane/` — HDL used by the LibreLane experiments

Other tool-specific locations may contain relative symlinks to these sources; the hardware source of truth is always this directory.

Generated SystemVerilog under `veryl/sv/` and vendored sources under `veryl/dependencies/` are intentionally kept with the Veryl project; they are not maintained here.
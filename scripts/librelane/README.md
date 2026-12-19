# Running LibreLane

Install the IHP PDK at `target/pdk/ihp-sg13cmos5l` and make sure Docker is running.
Use `CONTAINER_ENGINE` to select another container engine or `LIBRELANE_IMAGE`
to override the default image.

```sh
cargo xtask librelane br_efpga my-efpga-run --to OpenROAD.DetailedPlacement
```

Choose a JSON config from this directory and a new run tag. Add `--dry-run`
before the config name to preview the command. Logs and results are saved in
`target/librelane/runs/<tag>/`.

Check the power-grid report before continuing to routing; stop if it reports
violations.

`pe_cpu32` and `etpu_single` are standalone block experiments. Their configs and
timing constraints validate those components in isolation; they are not the
integrated brick floorplan or signoff evidence. They require an installed IHP PDK
and should be run with unique tags, for example:

```sh
cargo xtask librelane pe_cpu32 cpu-block --to OpenROAD.DetailedPlacement
cargo xtask librelane etpu_single etpu-block --to OpenROAD.DetailedPlacement
```

## Standalone SRAM wrapper

`br_sram_macro.json` and `br_sram_macro_pins.cfg` run the actual
`systemverilog/rtl/br_sram_macro.sv` wrapper and IHP 64 × 16 hard macro through the
complete flow, independently of the integrated brick:

```sh
cargo xtask librelane br_sram_macro audit-sram
```

The retained `audit-br_sram_macro-20261219b` run is under
`target/librelane/runs/`. At 10.4 ns its worst setup/hold slacks are **+1.992338 ns**
and **+1.378375 ns** at the slow corner. Routing DRC, Magic DRC, KLayout DRC, LVS,
antenna, power-grid, disconnected-pin, slew, capacitance and fanout counts are zero.
This is standalone wrapper evidence, not perimeter-corridor or integrated-brick
qualification. The same run retains **seven DRT-0349 warnings**: detailed routing
skips unqualified `LEF58_ENCLOSURE` rules. The main foundry KLayout deck does not
run all corresponding upper-metal/endcap checks, so its zero error count does not
disposition those warnings.

## Hard blocks of the Tiny Tapeout top

The Tiny Tapeout top places four hardened rectangles next to the SRAM macro. Each has a
`tt_<name>.json` config and a `tt_<name>_pins.cfg` pin order, and all share
`tt_macro.sdc`:

| Config | Module | Size (µm) | Placed |
| --- | --- | --- | --- |
| `tt_pe_nibble` | `pe_nibble` | 100.8 × 230.58 | 8 times, two per tiny CPU |
| `tt_pe_imem` | `pe_instruction_memory` | 270.72 × 559.44 | once |
| `tt_br_efpga` | `br_efpga` | 299.52 × 260.82 | once |
| `tt_etpu_single` | `etpu_single` | 310.08 × 540.54 | once |

```sh
cargo xtask librelane tt_pe_nibble m1-pe_nibble   # tag: any new name
```

Run the full flow. Then copy `final/` `gds`, `lef`, `nl`, `pnl` and the three corner `.lib` files into
`tiny_tapeout/src/macros/<module>/`, next to the hand-written `<module>.vh` blackbox that
synthesis of the top reads. `tt_macro.sdc` gives each side of a block port 20 % of the
period, and the eFPGA 29 %: its `int_in` to `ext_out` path is combinational and sits
between two top-level timing ends, so it needs the tighter budget.

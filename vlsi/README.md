# Alliance and Coriolis flow

This directory holds the open-source physical-design flow: Yosys synthesis onto the Alliance
sxlib standard cells, netlist simulation, Coriolis place and route, and the layout checks. The
tools are built into the dev image at `$ALLIANCE_TOP` (see the
[README](../README.md#development-environment)). Outputs go to `target/vlsi/`.

The submission uses the IHP SG13G2 130 nm PDK through the Tiny Tapeout flow. The sxlib library
here is a different PDK, so this flow checks the Alliance tools and the netlist. It is not the
tapeout result.

## Steps

| Step | Script | Status |
| --- | --- | --- |
| 1. Synthesis onto sxlib, export to VST | `synth.sh` | done |
| 2. Netlist simulation against the RTL | `netlist_check.sh` | done |
| 3. Place and route | `place_route.sh` | done |
| 4. DRC | `checks.py drc` | passes |
| 5. Extraction and LVS | `checks.py lvs` | extraction passes, LVS blocked |

The pass criteria for each step are in [verification.md](../docs/verification.md).

## Place and route result

| Item | Value |
| --- | --- |
| Core | 3900 x 3950 lambda |
| Logic cells | 4798 |
| Feed cells (Etesian fills the gaps in each row with them) | 8116 |
| Share of the core covered by logic cells | 76.7% |
| Unrouted segments | 0 |

The layout is written to `target/vlsi/pnr/`: `protocol_emulator_r.ap` (layout),
`protocol_emulator_r.vst` (netlist) and `protocol_emulator_r.spi` (structural SPICE netlist of
the cells, without parasitics).

The log has more warnings than these. None stops the flow, and the routing reports 0 unrouted
segments:

- The sxlib library has no diode cell (`dio_x0`), so antenna protection is skipped.
- The library lacks the `inv_x1`, `inv_x2`, `inv_x4`, `inv_x8`, `buf_x2`, `buf_x4` and `buf_x8`
  cells, so timing skips them.
- Seven `getCell` warnings say the library list is empty while some cells load.
- Katana ignores blockage rails outside its GCell grid.
- One `[BUG]` line from Katana's repair stage says a vertical segment is not yet in a track.
  It has not been investigated.

## Layout checks

- **DRC passes.** `druc` reports no errors on `protocol_emulator_r`.
- **Extraction works.** `cougar` extracts the netlist from the layout to
  `protocol_emulator_x.vst`.
- **LVS is blocked.** `lvx` compares the logical netlist with the extracted one and crashes
  with a segmentation fault. The Alliance VST parser stores a truncated 32-bit pointer for
  instance connectors (`lvx.c:779`, in `mylofigchain`). A netlist with one instance reproduces
  the crash, and a netlist with no instances passes. Fixing it means patching the upstream
  Alliance sources, which this project does not do.
- `graal`, Alliance's own place and route tool, has not been run. The layout comes from
  Coriolis.

## Files

- `sxlib_genlib.py`: writes the sxlib combinational cells as an ABC genlib, and holds the
  Liberty reader that the other script uses.
- `sxlib_models.py`: writes Verilog models of the same cells for simulation.
- `synth.sh`: the Yosys flow. Its outputs go to `target/vlsi/`.
- `netlist_to_vst.py`: rewrites the Yosys netlist as the Alliance VST file that Coriolis reads.
- `netlist_check.sh`: simulates each `examples/*.hex` on the netlist and on the RTL.
- `place_route.py`: the Coriolis block flow. Etesian places the cells, Katana routes them,
  and the 70 core ports are spread along the four sides.
- `place_route.sh`: prepares `target/vlsi/pnr/` and runs `place_route.py` there.
- `checks.py`: `drc` runs `druc`, and `lvs` runs `cougar` and then `lvx`, on the saved layout.
  It sets the Alliance `MBK_*` variables from the Coriolis framework itself, so `alc_env.sh`
  does not need to be sourced for it.

## Notes

- ABC cannot read `sxlib.lib`, so the genlib is written from it. The flow ends with
  `check -assert`, which also fails on any cell not declared in the Liberty file.
- `dfflibmap` maps only plain flops, so the flow runs `dfflegalize` first, and `read_liberty
  -lib` gives Yosys the port directions of the sxlib cells.
- The Alliance `yosys.py` and `blif2vst.py` are Python 2 and do not run under `python3`.
  `netlist_to_vst.py` replaces them for this flow.
- `cougar` is a netlist extractor, not a placer or router, so it runs after layout exists.

# Rotation-aware bridge and eTPU pin classes

Opt-in pin-order configurations and stdlib-only checks. **Nothing in production
RTL or flow configuration is changed or automatically selected.** These files
address reusable *pin classes* and connectivity conventions, not macro aspect
ratios, placement, routability, timing, PDN, DRC, or LVS. No EDA/Docker flow is
needed to run the checks.

The target is the Physical floorplan requirement in `docs/architecture.md`: one
bridge master used four times by rotation, one corner `etpu_dual` master used four
times by rotation, with flat top-level routing. The older
`target/tmp/physical/aspect_report.md` was inspected for context; its withdrawn
general geometry-impossibility argument is **not** used. No conclusion about
geometric feasibility follows from these pin checks.

## Synthesis spelling and exact coverage

Verified against the existing outputs:

- `target/librelane/runs/br_bridge_B7/final/lef/br_bridge.lef` and its
  `06-yosys-synthesis/br_bridge.nl.v` (Yosys 0.70).
- `target/librelane/runs/S_etpu_dual_1/final/lef/etpu_dual.lef`.
- Current `systemverilog/rtl/br_bridge.sv` and `systemverilog/rtl/etpu_dual.sv` ANSI port declarations.

The bridge's packed `req_addr[2:0][5:0]` becomes **`req_addr[17:0]`**;
`req_wdata[2:0][15:0]` becomes **`req_wdata[47:0]`**. LEF pin names have
literal brackets, e.g. `req_addr[6]`, **not** `req_addr[1][0]`. For client `c`
and local bit `i`, the flattened bit is `6*c+i` or `16*c+i`. The eTPU names
are `a_req_addr[0]`, `b_rsp_data[15]`, etc.

The configs escape literal brackets and use bounded regexes for each client
slice. LibreLane's installed `scripts/odbpy/io_place.py` anchors each regex as
`^pattern$`, rejects overlapping matches, excludes POWER/GROUND BTerms, and
naturally sorts bus indices within a regex. The validator uses the same
anchoring. These configs use only side headers and regexes, without spacing,
reversal, annotations, or comments. The small local parser intentionally rejects
unsupported syntax instead of guessing how LibreLane would interpret it.

Default bridge parameters `N_EXT=N_OUT=8` give **125 non-power bits**; eTPU has
**114**. The LEFs add `VPWR`/`VGND`, making 127 and 116 total PIN blocks.
LEF inventory extraction excludes supplies by `USE POWER`/`USE GROUND`, not by
assumed names. RTL-derived inventories make missing bits detectable independently
of the class definitions. Changes to widths/interfaces must be reflected in the
classes and configs; incompatible changes fail, rather than placing new bits
randomly. Every rule must match at least one bit, and every non-power bit must
match exactly one rule. Duplicate inventory names also fail.

## Bridge: W base

`bridge_pins.cfg` hardens the **W bridge base**, with outward W and inward E:

| Class | Base side | Pins | Bits |
| --- | --- | --- | ---: |
| Outward | W | `clk`, `rst_n`, `cfg_*`, `ext_in[7:0]`, `ext_out[7:0]` | 21 |
| Inward/shared | E | client 0 request/ready and `rsp_valid[0]`, observation-only `rsp_valid[3]`, `rsp_data[15:0]`, all snoop outputs | 52 |
| eTPU client 1 | N | request/ready for client 1 plus `rsp_valid[1]` | 26 |
| eTPU client 2 | S | request/ready for client 2 plus `rsp_valid[2]` | 26 |

Each client request/ready group is valid + write + ready + 6 address + 16 write
data bits (25). The eFPGA is internal client 3, not a fourth external request
interface. Its observation output is still a real port and must be covered.

Angles below are **clockwise**, with x right and y up. This sense maps the base
outward W face onto the N die edge. Do not confuse a bridge's compass *position*
with the DEF *orientation* of its master. DEF N/E/S/W correspond to
R0/R270/R180/R90 in counterclockwise mathematical notation.

| Bridge position | CW degrees | DEF orientation | Outward | Inward | Client 1 end | Client 2 end |
| --- | ---: | --- | --- | --- | --- | --- |
| W (base) | 0 | N | W | E | N (NW) | S (SW) |
| N | 90 | E | N | S | E (NE) | W (NW) |
| E | 180 | S | E | W | S (SE) | N (NE) |
| S | 270 | W | S | N | W (SW) | E (SE) |

One pin config serves all four: placement rotates the physical master, not its
logical names. Tests transform face normals with `(x,y) -> (y,-x)` and check the
explicit table, corner positions, and opposing connected faces.

### Shared response routing limitation

`rsp_data[15:0]` is **one shared output bus**, not a per-client bus.
`systemverilog/rtl/br_etpu_grid.sv` connects the same bridge bus to the CPU and both attached
eTPU response-data inputs. This config assigns each bit **once**, on inward E in
the base. After rotation it remains on the inward face. Top-level routing must
fan out from that one location to the CPU and around to the two bridge ends.
The per-client `rsp_valid` and ready pins can be end-local, but response data
cannot simultaneously be end-local and CPU-local with this single-location
interface. This can cost wire length, buffering, and pin-access capacity; it is
not a rotation contradiction or proof of unroutability. Duplicating regex rules
for `rsp_data` is invalid and is explicitly rejected. Deliberately designing
multiple LEF access shapes for a single logical terminal would be separate
physical work, not additional logical bus copies supplied by these files.

## eTPU: NE base, two adjacent bridge-facing sides

`etpu_pins.cfg` uses the **NE corner as base**. Its `a_*` bus faces W toward the
N bridge; `b_*` faces S toward the E bridge. Each operand port has 42 bits
(25 request/ready + valid + 16 response data). The base's exterior N face gets
28 clock/reset/job-control bits; exterior E gets `busy`/`done` (2 bits).
Controls/status rotate with the macro and still require top-level routing.

| Corner / RTL eTPU index | CW degrees | DEF | Port a face -> bridge | Port b face -> bridge |
| --- | ---: | --- | --- | --- |
| NE / 0 (base) | 0 | N | W -> N | S -> E |
| NW / 1 | 270 | W | S -> W | E -> N |
| SE / 2 | 90 | E | N -> E | W -> S |
| SW / 3 | 180 | S | E -> S | N -> W |

These faces are derived from the corner's position relative to the edge-centred
bridges, not from port naming. For example, the N bridge is to the *left* of the
NE corner macro, so that eTPU's N-bridge interface belongs on W, not N.

## Production mismatches (reported, NOT changed)

The existing `scripts/librelane/br_bridge_pins.cfg` puts all request clients on
W, cfg/ext on S, response/snoop on E, and has no N end class. It does not implement
the new bridge classes. `scripts/librelane/etpu_dual.json` has no
`IO_PIN_ORDER_CFG`, so it does not select adjacent-side operand-port classes.

`systemverilog/rtl/br_etpu_grid.sv` is functionally consistent: all eight operand endpoints
appear once. Its current corner/port convention is not the rotation convention
above. There are two independent differences:

1. E and S bridge client 1/2 assignments have the opposite corner order from
   the rotated W-base end order. N and W corner order already agrees.
2. Production keeps `a` on N/S bridges and `b` on E/W bridges. With the NE base
   above, the NW and SE corners instead need their `a`/`b` bridge roles exchanged.
   No pure rotation of that fixed adjacent labelled face pair preserves the
   production ordering at those two corners. This is a labelled-face constraint
   of this model, not a general geometry-impossibility claim. Mirrors or
   cross-corner routing would be different physical conventions.

Full endpoint comparison (RTL bridge indices: N=0, E=1, W=2, S=3):

| Bridge | Production client 1 | Rotation client 1 | Production client 2 | Rotation client 2 |
| --- | --- | --- | --- | --- |
| N | 0.a | 0.a | 1.a | **1.b** |
| E | 0.b | **2.a** | 2.b | **0.b** |
| W | 1.b | **1.a** | 3.b | 3.b |
| S | 2.a | **3.a** | 3.a | **2.b** |

Thus **6 of 8 labelled endpoints differ**. For reference only, the complete
rotation-derived table would encode `C1_ETPU=8'hD8`, `C2_ETPU=8'hB1`,
`C1_PORT=4'b0000`, `C2_PORT=4'b1111`. Merely changing E/S eTPU indices while
keeping production port masks (`4'b0110`) would not fix the corner port roles.
These are **not applied patches**. Changing them would alter client ordering,
snoop-client interpretation, and NW/SE `sel`-to-bridge semantics, requiring an
explicit integration decision and functional/software validation.

## LEF / PDK constraints, not a feasibility verdict

A face-rotation table is not permission to place a physical macro in that
orientation. Inspect the **actual versioned** technology, macro and site LEFs,
GDS, placement/tool orientation rules, pin-access grids, routing rules, and PDN.
In particular:

- Some SRAM PDK LEFs may declare only `SYMMETRY X Y`, without `R90`. X/Y alone
  do not advertise quarter-turn support. A rotated bridge also rotates its
  embedded SRAM: leaving that SRAM at N *inside* the bridge does not cancel the
  parent transform. Do not bypass a missing permission by editing a declaration.
- In **this checkout**, the active
  `target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/lef/RM_IHPSG13_1P_64x16_c2.lef`
  actually declares `SYMMETRY X Y R90` and `SIZE 236.8 BY 64.36`. A non-square
  outline does **not** invalidate R90: width and height exchange under rotation;
  the declaration concerns allowable orientations, not invariant dimensions.
- The inspected generated B7 bridge and `S_etpu_dual_1` final LEFs contain no
  `SYMMETRY` declaration. They also predate these pin configs. Neither their
  orientation support nor new pin coordinates are established by these tests.
- Quarter-turns rotate all internal geometry and supply straps without renaming
  metal layers. Check preferred-direction, width/spacing, via, grid, obstruction,
  and top-level PDN compatibility. LEF R90 support alone is not physical signoff;
  its absence is a constraint to resolve with the PDK/flow, not a proof that the
  architecture or a different implementation is infeasible.

## Run the lightweight checks

From the repository root (no environment variables or shell substitutions):

```sh
python3 -B -m unittest discover -s scripts/librelane/rotatable -p 'test_*.py' -v
python3 -B scripts/librelane/rotatable/validate.py
python3 -B scripts/librelane/rotatable/validate.py --bridge-lef target/librelane/runs/br_bridge_B7/final/lef/br_bridge.lef --etpu-lef target/librelane/runs/S_etpu_dual_1/final/lef/etpu_dual.lef
python3 -B scripts/librelane/rotatable/validate.py --check-production
```

The first three commands should pass for this checkout. The last is an
**intentional failing integration gate** (exit 1) while the production mapping
is unchanged. Default validation reports the mismatch but exits 0 when the new
pin configs/classes and rotation tables agree. Invalid pins/classes/rotations or
explicit LEF mismatches always fail, independently of that flag. No command
writes outputs; `-B` also prevents bytecode cache writes.

Tests cover missing scalar/bus/whole-port pins, duplicates on the same or another
side, overlapping slices, stale/unmatched patterns, incorrect two-index naming,
wrong class sides, duplicate class membership, rejected syntax, actual RTL
flattening, rotation sense, opposite connected faces, bad/missing table rows,
NW/SE chirality, production decoding, and CLI exit codes. Optional tests inspect
the ignored existing LEFs if present; otherwise those two tests explicitly skip.
The supplied LEFs are used only as **pin inventories**, not evidence that their
old pin geometries implement these configs.

For a future explicitly approved flow integration, select
`IO_PIN_ORDER_CFG: "dir::rotatable/bridge_pins.cfg"` or
`"dir::rotatable/etpu_pins.cfg"` from a config located in `scripts/librelane/`,
and keep `ERRORS_ON_UNMATCHED_IO: "both"`. A config in a different directory must
adjust the paths. No production config is edited here, and this directory does
not launch hardening, change a mapping, or claim a routed result.

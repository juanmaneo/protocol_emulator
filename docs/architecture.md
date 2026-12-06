# Architecture proposal: 32-bit cascadable fabric

Status: proposal. Nothing in this document is implemented, and the submitted design in
`rtl/` and `tiny_tapeout/` is unchanged. Each number is marked as **measured** (from
[verification.md](verification.md)), **derived** (arithmetic on measured numbers), or
**assumed** (a guess that must be replaced by a measurement).

## Current design (measured)

| Property | Value | Source |
| --- | --- | --- |
| Datapath | 8 bits: `SLICES = 2` slices of 4 bits | `rtl/protocol_emulator.sv`, `main.rs` |
| Registers | 8 × datapath width | `rtl/pe_pkg.sv` (`NUM_REGS = 8`) |
| Instruction memory | 64 × 16 bits, flip-flops | `rtl/pe_pkg.sv` (`IMEM_WORDS = 64`) |
| Pipeline | 5 stages | `docs/isa.md` |
| Standard-cell area | 147,467 µm² | [verification.md](verification.md) |
| Core area (8×4 tiles) | 1,208,170 µm² | [verification.md](verification.md) |

The datapath is 8 bits, not 16 bits as earlier described.

## Proposed target

The design goal, as stated by the owner:

- **32-bit CPU.** Replace the 2-slice datapath with a 32-bit datapath. The wording "4 slices in a
  square matrix" is read here as four 8-bit slices in a 2 × 2 arrangement (4 × 8 = 32). This
  reading is not confirmed. Eight 4-bit slices would also give 32 bits, but they do not form a
  square matrix.
- **Fabric.** Four TPU blocks (new, to be designed) at the corners, four bridges (North, East,
  South, West) with SRAM, and the CPU at the centre:

  ```text
  +---------------+        +---------------+        +---------------+
  |   TPU 0       |<------>| North Bridge  |<------>|   TPU 1       |
  +---------------+        +---------------+        +---------------+
                                   ^
                                   v
  +---------------+        +---------------+        +---------------+
  | East Bridge   |<------>|  32-bit CPU   |<------>| West Bridge   |
  +---------------+        +---------------+        +---------------+
                                   ^
                                   v
  +---------------+        +---------------+        +---------------+
  |   TPU 2       |<------>| South Bridge  |<------>|   TPU 3       |
  +---------------+        +---------------+        +---------------+
  ```

- **Bridges.** Each bridge is a small eFPGA (LUT fabric with routing and configuration) plus SRAM.
  None of this exists in the repository. Designing it is a large task.
- **Cascadable,** in the spirit of the LIP6 TSAR project: several tiles can be chained.
- **Clock.** `tiny_tapeout/info.yaml` says 10 MHz and `config.json` sets a 20 ns period
  (50 MHz). The period must be settled and the flow rerun before any timing claim.

## Area estimate

All figures are in µm². They are estimates only, to test whether the proposal fits.

| Item | Estimate | Basis |
| --- | ---: | --- |
| Usable area at 60% density | 724,902 | derived: 0.60 × core |
| Usable area at 80% density | 966,536 | derived: 0.80 × core |
| Current design | 147,467 | measured |
| 64 × 16 instruction flops | ~50,000 | derived from the mapped sequential average (~49 µm² per cell) |
| 8 × 8 register flops | ~3,100 | derived: 64 bits at ~49 µm² |
| 64 × 32 instruction flops | ~100,000 | derived: 2,048 bits at ~49 µm² |
| 64 × 32 instruction SRAM | ~30,500 | derived: two `RM_IHPSG13_1P_64x16_c2` (15,240 each) |
| 8 × 32 register flops | ~12,500 | derived: 256 bits at ~49 µm² |
| Rest of CPU (ALU, pipeline, muxes), today | ~94,000 | derived: 147,467 − 50,000 − 3,100 |
| Rest of CPU, 32-bit | 94,000–188,000 | **assumed**: between 1× and 2× today |
| Four bridges, 16 LUT4s each | 256,000–384,000 | **assumed**: 4,000–6,000 µm² per LUT4 |
| Four bridge SRAMs, 64 × 16 | 60,960 | derived: 4 × 15,240 |

The 32-bit CPU alone comes to roughly 137,000–300,500 µm² (SRAM or flop instruction memory).
With the four bridges (256,000–384,000 for LUTs plus 60,960 for SRAM), the total is roughly
454,000–745,000 µm². The low end fits the 724,902 µm² usable at 60% density. The high end fits
only at about 80% density (966,536 µm²). Routing, bridge configuration storage and the TPUs are
not included, so the real total will be higher. The bridge LUT cost decides which end applies.

## Decisions and open questions

| Question | Why it matters |
| --- | --- |
| Is the 32-bit datapath four 8-bit slices (2 × 2), or eight 4-bit slices? | Sets the ALU and register width. |
| Instruction memory: flops (~100,000) or SRAM (~30,500)? | Largest single area choice. SRAM needs one-cycle read changes (see [verification.md](verification.md)). |
| LUT4s per bridge, and SRAM size per bridge? | The bridge LUT cost is the largest unmeasured number. |
| What do the TPU blocks do? | Not yet defined; they are new designs. |
| Which clock target: 10 MHz or 50 MHz? | Changes the timing budget. Requires a flow rerun. |
| Tile budget: is this the full 8×4 design, or a subset? | Sets the usable area. |

## Next steps

1. Measure one bridge (8 LUT4s, routing, one 64 × 16 SRAM) through LibreLane with the IHP PDK
   pinned by the Tiny Tapeout precheck. This replaces the 4,000–6,000 µm² assumption.
2. Define the TPU blocks and the bridge configuration format.
3. Fix the clock target, then rerun the hardening flow.
4. Only then change the RTL, starting with the 32-bit datapath.

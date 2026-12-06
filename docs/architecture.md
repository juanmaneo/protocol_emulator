# Proposed architecture: 32-bit cascadable fabric

This is a proposal. Nothing here is in `tiny_tapeout/`, which still holds the submitted core.
The only new hardware is the bridge fabric in `rtl/br_efpga.sv` and `rtl/br_sram.sv`. Neither
has been through the flow.

## Current core

[isa.md](isa.md) defines the core. The numbers below come from
[verification.md](verification.md#recorded-cmos5l-result-30-november-2026).

| Property | Value |
| --- | --- |
| Datapath | 8 bits: two 4-bit slices (`SLICES = 2`) |
| Registers | 8 of 8 bits |
| Instruction memory | 64 words of 16 bits, flip-flops |
| Standard-cell area | 147,467 µm² |

This is the tiny CPU. Four of them, in a 2 × 2 grid, make the 32-bit CPU. Confirmed by the owner.

## Target

Four tiny CPUs form the 32-bit CPU in the middle. Four TPU blocks sit at the corners, and four
bridges sit between them. Each bridge is a small eFPGA with some SRAM.

```text
+---------------+        +---------------+        +---------------+
|    TPU 0      |<------>| North bridge  |<------>|    TPU 1      |
+---------------+        +---------------+        +---------------+
                                 ^
                                 v
+---------------+        +---------------+        +---------------+
| East bridge   |<------>|  32-bit CPU   |<------>| West bridge   |
+---------------+        +---------------+        +---------------+
                                 ^
                                 v
+---------------+        +---------------+        +---------------+
|    TPU 2      |<------>| South bridge  |<------>|    TPU 3      |
+---------------+        +---------------+        +---------------+
```

The pieces:

- **32-bit CPU.** Four identical tiny CPUs, each with an 8-bit datapath, running in lock-step.
  Each one holds its own copy of the program unless the open decision below says otherwise.
- **Bridges.** Each bridge is an eFPGA plus a 64 × 16 SRAM. The fabric is LUT4 cells, a switch
  matrix and a scan-loaded configuration. LUT inputs read the registered LUT value, so the fabric
  has no combinational loop. A LUT-to-LUT path costs one cycle.
- **TPU blocks.** Designed in this project. Their function is not defined yet.
- **Cascading.** Several of these chained together, in the spirit of the LIP6 TSAR project.
- **Clock.** 50 MHz is the working target, a 20 ns period in
  [config.json](../tiny_tapeout/src/config.json) and `clock_hz` in
  [info.yaml](../tiny_tapeout/info.yaml). It is optimistic. The final number comes from the worst
  path after place and route, and the flow has to be rerun when it changes.

The bridges are internal. The Tiny Tapeout template fixes the pin map, so they cannot have pins
of their own.

## Bridge block

A bridge is an eFPGA fabric and a 64 × 16 SRAM macro, wrapped in `rtl/br_bridge.sv`. The two
blocks have separate ports and no wiring between them yet. The bridge top only places them side by
side, so the fabric cannot reach the SRAM until that wiring is decided.

```text
+------------------------------------------------------+
|  bridge (br_bridge)                                  |
|                                                      |
|  +--------------------+    +----------------------+  |
|  |  eFPGA             |    |  SRAM 64 x 16        |  |
|  |  (br_efpga)        |    |  (br_sram_macro)     |  |
|  |                    |    |                      |  |
|  |  8 LUT4 + flops    |    |  one port            |  |
|  |  switch matrix     |    |                      |  |
|  |  scan config       |    |                      |  |
|  +--------------------+    +----------------------+  |
|                                                      |
+------------------------------------------------------+
   ^ ext_in[7:0]   ^ ext_out[7:0]   ^ cfg_*             ^ sram_*
   (eFPGA)         (eFPGA)          (eFPGA)            (SRAM)
```

Ports of the bridge:

| Port | Width | Goes to | Meaning |
| --- | ---: | --- | --- |
| `ext_in` | 8 | eFPGA | external inputs, bus lines 1 to 8 |
| `ext_out` | 8 | eFPGA | external outputs, from the switch matrix |
| `cfg_shift`, `cfg_in`, `cfg_update` | 1 each | eFPGA | scan-load the configuration |
| `sram_ce`, `sram_we` | 1 each | SRAM | enable and write enable |
| `sram_addr` | 6 | SRAM | word address, 0 to 63 |
| `sram_wdata` | 16 | SRAM | write data |
| `sram_rdata` | 16 | SRAM | read data, registered |
| `clk`, `rst_n` | 1 each | both | clock and reset |

The bridge has no pins of its own. Its `ext_in` and `ext_out` have to be connected to one of the
buses along the U, which is an open decision below.

## Grid routing

The four tiny CPUs sit in a U. CPU 0 holds bits 7:0, CPU 1 bits 15:8, CPU 2 bits 23:16 and
CPU 3 bits 31:24. The open side of the U faces the E bridge, and the top, right and bottom
sides face the N, W and S bridges. The middle is empty, so the bridge wiring has room.

```text
+----------------------+                    +----------------------+
|  tiny CPU 0          |<------ L1 -------->|  tiny CPU 1          |
|  bits 7:0            |                    |  bits 15:8           |
+----------------------+                    +----------------------+
                                                     ^
                                                     |
                                                    L2
                                                     |
                                                     v
+----------------------+                    +----------------------+
|  tiny CPU 3          |<------ L3 -------->|  tiny CPU 2          |
|  bits 31:24          |                    |  bits 23:16          |
+----------------------+                    +----------------------+
```

The links:

| Link | Bit boundary | What crosses it |
| --- | --- | --- |
| L1 | CPU 0 and CPU 1, bits 7 and 8 | carry, shift bits, zero and flag return |
| L2 | CPU 1 and CPU 2, bits 15 and 16 | the same set |
| L3 | CPU 2 and CPU 3, bits 23 and 24 | the same set |

Each link has these wires:

| Wires | Direction | Source in `rtl/protocol_emulator.sv` |
| --- | --- | --- |
| 1 carry | towards CPU 3 | `carry[k]` |
| 4 shift | both ways (ALU and Q, left and right) | `alu_f << 1`, `alu_f >> 1`, `q << 1`, `q >> 1` |
| 1 zero, reduced | towards CPU 3 | `zf_n = (alu_f == '0)`, ANDed along the chain |
| 2 flag return | towards CPU 0 | global C (`alu_cout`) and global Z, sent back to every cell |

That is 8 wires per link, 24 for the whole U. The carry runs once from CPU 0 to CPU 3, and the
carry-out of CPU 3 is the C flag. Every cell needs the same C and Z, because every cell has to
take the same branch. The flag return is how that happens.

Shared buses run along the U as well:

| Bus | Wires | Reaches |
| --- | ---: | --- |
| `pins_in` | 8 | every cell, for `JMP` and `WAIT` conditions; CPU 0 also takes it for `IN` |
| `pins_out` | 8 | driven by CPU 0 only, since `OUT` reads bits 7:0 |
| Instruction memory write port | 16 data, 6 address, 1 enable | every cell's copy of the program |

Two details follow from the ISA. `IN` and `LDI` write the full 32-bit register. CPU 0 takes the
8-bit value and CPUs 1 to 3 write zeros, so every cell still performs a write.

The carry now ripples through eight nibble slices in one EX cycle, and the zero reduction and
flag return follow in the same cycle. The current core ripples through two. This combined path
decides whether the clock target holds, so it is the first timing number to measure.

## Area

Figures are in µm². "Measured" means it came out of the flow. "Derived" means arithmetic on
measured or sourced numbers. "Assumed" means a guess to be replaced.

| Item | Estimate | Basis |
| --- | ---: | --- |
| Usable area at 60% density | 724,902 | derived: 0.60 × 1,208,170 (core) |
| Usable area at 80% density | 966,536 | derived: 0.80 × 1,208,170 |
| One tiny CPU, standard cells | 147,467 | measured, 30 November 2026 run |
| Instruction memory flops in one CPU (64 × 16) | about 50,176 | derived: 1,024 × 49 µm² (mapped average) |
| Instruction memory SRAM in one CPU (64 × 16) | 15,240 | measured from the CMOS5L PDK datasheet and LEF ([verification.md](verification.md#sram)) |
| One tiny CPU, SRAM instruction memory | about 112,531 | derived: 147,467 − 50,176 + 15,240. Upper bound, since the read mux stays |
| Four tiny CPUs, flop instruction memory | 589,868 | derived: 4 × 147,467. Upper bound, since nothing is shared |
| Four tiny CPUs, SRAM instruction memory | 450,124 | derived: 4 × 112,531 |
| Four bridge SRAMs (64 × 16) | 60,960 | derived: 4 × 15,240, same datasheet |
| One bridge fabric (`N_LUT = 8`) | 85,754 | measured, LibreLane on CMOS5L ([verification.md](verification.md#bridge-fabric)) |
| One bridge, fabric plus SRAM macro | 102,400 | measured: 87,160 standard cells + 15,240 macro ([verification.md](verification.md#fabric-with-the-sram-macro)) |

Four tiny CPUs give exactly the 32-bit register file: 4 × 8 registers × 8 bits is the same 256
bits as 8 × 32. So the registers do not widen. The cost is four copies of the decoder, program
counter and instruction memory.

The bridge is hardened with the real SRAM macro, so the bridge block exists on CMOS5L. With
`N_EXT = 8`, `N_LUT = 8` and `N_OUT = 8` the fabric takes 85,754 µm² of standard cells. Of its
680 flops, 672 hold the configuration and 8 are LUT output registers. With the macro on the same
die, the run has 87,160 µm² of standard cells, 15,240 µm² of macro, and passes LVS, antenna and
KLayout DRC. Setup and hold are met at the 20 ns period. The run used the generic SDC, so these
are not final numbers.

Totals for the four CPUs and the four bridge SRAMs, without the fabrics, TPUs or routing:

| Option | Four CPUs | Four bridge SRAMs | Total | Left at 60% | Left at 80% |
| --- | ---: | ---: | ---: | ---: | ---: |
| Flop instruction memory | 589,868 | 60,960 | 650,828 | 74,074 | 315,708 |
| SRAM instruction memory | 450,124 | 60,960 | 511,084 | 213,818 | 455,452 |

Reading the table: the flop version fits at 60% density, but only 74,074 µm² is left for four
bridge fabrics, four TPUs and routing. At 80% there is 315,708 µm² left. The SRAM version leaves
213,818 µm² at 60%. The 15,240 µm² macro is now hardened in a bridge run, so the figure is measured.

Sharing one program counter, decoder and instruction memory across the four cells would remove
three copies of the 50,176 µm² flop memory, about 150,528 µm². That is the main reason to
consider a shared fetch block.

## Open decisions

| Question | Why it matters |
| --- | --- |
| Four lock-step CPUs, or one shared fetch block? | Four copies cost about 150,000 µm² more of flops. Shared fetch needs a control block the grid does not have yet. This doc assumes four copies. |
| Instruction memory: flops or SRAM? | The largest single area choice. The SRAM read is registered, so the fetch path has to allow for one more cycle. |
| Flag return timing | C and Z go forward and back in one EX cycle. The length of that path is not measured yet. |
| LUT4s and SRAM per bridge | Sets the fabric size. One bridge with `N_LUT = 8` and one macro is measured; a larger fabric is not. |
| Where the bridges get pins | `pins_in` and `pins_out` run along the U. A bridge needs one of those buses. |
| What the TPU blocks do | Not defined yet. |
| Final clock | 50 MHz is the working target. The real number comes from the worst post-route path, and the bridge run has no real SDC yet. |
| Full 8 × 4 tile budget or a subset | Sets the usable area. |

## Next steps

1. Decide whether the four tiny CPUs each carry a full program memory, or share one fetch block.
2. Define the TPU blocks and the bridge configuration format.
3. Harden the grid and set the clock from the worst post-route path.
4. Change the RTL to a 32-bit grid only after the steps above.

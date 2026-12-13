# Matriochki brick architecture

One Tiny Tapeout ASIC is one Matriochki brick: a 32-bit programmable protocol CPU in the center, separate eFPGA and data SRAM blocks on the west side, and one eTPU on the east side. A perimeter I/O corridor connects the brick to the Tiny Tapeout harness. This document specifies the target; [status](STATUS.md) tracks implementation and validation.

The design is nested. A brick holds a 32-bit CPU; the CPU is four 8-bit tiny CPUs; each tiny CPU is two 4-bit nibbles. The same rule repeats at every level: a unit is joined to its neighbour by a link, and the links carry only what crosses the boundary. Bo within box within box.

## Levels

| Level | Unit | Built from | Width |
| ---: | --- | --- | ---: |
| 0 | Nibble (4-bit CPU) | 8 × 4-bit registers, Q, operand muxes, one 4-bit ALU slice, write-back latches | 4 |
| 1 | Tiny CPU | 2 nibbles joined by the nibble link (bit 3/4) | 8 |
| 2 | 32-bit CPU | 4 tiny CPUs joined by the L1 to L3 links, with one shared fetch block | 32 |
| 3 | Brick | 32-bit CPU, 1 eFPGA, 1 data SRAM, 1 eTPU | 32 |
| 4 | Matriochki | N bricks connected at their edges | N × 32 |

Level 0 is a datapath slice. Control is shared, so the nibble is not a CPU that runs a program alone.
Counting nibbles, 32 bits is eight 4-bit CPUs, in four pairs.

## Nibble and tiny CPU

A nibble holds its own part of the datapath, so none of its registers, Q, operand muxes, ALU or write-back crosses a link. The RTL is `systemverilog/rtl/pe_nibble.sv`; `pe_alu_slice.sv` is its ALU.

| Part | Per nibble |
| --- | --- |
| Register file | 8 × 4 bits |
| Q | 4 bits |
| Operand muxes and forwarding | 4 bits |
| ALU | one `pe_alu_slice` |
| Write-back | 4 bits |
| `IN` and `LDI` data | 4 bits of `pins_in` or the immediate (low byte of a CPU only) |

Control stays in one place: a decoder, program counter, pipeline latches, DLY and instruction memory are shared by every nibble of the CPU. Each nibble receives the same selects.

Two nibbles form a tiny CPU with an 8-bit datapath. Control is shared, so the tiny CPU is one
decoder, one program counter, one instruction memory and one set of pipeline latches, with two
nibbles under it:

```text
+-------------------------------------------------------+
|  tiny CPU: shared control                             |
|  decoder, PC, pipeline, DLY, instruction memory,      |
|  pins_in, pins_out (OUT drives pins from CPU 0)       |
+------------------------+------------------------------+
|  nibble, low           |  nibble, high                |
|  bits 3:0              |  bits 7:4                    |
|  8 x 4-bit registers, Q, operand muxes, 4-bit ALU     |
+------------------------+------------------------------+
                  nibble link (bit 3/4)
```

Each nibble holds its own part of the datapath, so none of it crosses the link:

| Part | Per nibble |
| --- | --- |
| Register file | 8 × 4 bits |
| Q | 4 bits |
| Operand muxes and forwarding | 4 bits |
| ALU | one `pe_alu_slice` |
| Write-back | 4 bits |

The nibble link has 8 wires in the earlier count. The RTL carries the carry as a generate and
propagate pair, so the carry row is two signals; the count is not re-derived here.

| Wires | Direction | What crosses |
| ---: | --- | --- |
| 1 | low to high | carry into the high nibble, as the carry chain's generate and propagate pair (`carry_group_g`, `carry_group_p`) |
| 2 | low to high | bit 3 of the low nibble's result and Q, into bit 0 of the high nibble (`<< 1`) |
| 2 | high to low | bit 0 of the high nibble's result and Q, into bit 3 of the low nibble (`>> 1`) |
| 1 | low to high | zero so far: the low nibble's result is zero, ANDed with the high nibble |
| 2 | high to low | C (carry out of the high nibble) and Z (zero over the whole result) |

The low nibble's carry-in comes from control, not from the link. The high nibble's carry out is the
C flag, and the flags return to the low nibble so every nibble takes the same branch.

The carry, the zero chain and the downward shift bits all fall in the same EX cycle. The downward
shift bits depend on the carry from the low nibble, so they arrive as late as the carry. The 32-bit
CPU carries this chain through eight nibbles, which is why its timing is the first number to measure.

Two points are still open:

- `OUT` drives the 8 bits of `pins_out`, and those pins sit on tiny CPU 0. The high nibble's bits
  7:4 need 4 more wires to the pin driver, which the link table does not list. Either the link
  carries them, or the high nibble drives `pins_out[7:4]` directly.
- Control is shared, so a nibble is a datapath slice, not a CPU that runs a program alone. To make a
  nibble a self-contained cascadable block, each one needs its own decoder, program counter and
  instruction memory. That means eight program memories instead of four, about 200,704 µm² of extra
  flop memory (derived: 4 × 50,176, before decoders).

`pe_cpu32` names its carry links with the same rule: `carry[1]` is the nibble link in tiny CPU 0
(bit 3/4), `carry[2]` is L1 (bit 7/8), and so on up to `carry[7]` (bit 27/28).

## 32-bit CPU

`pe_cpu32` is `protocol_emulator` at `SLICES = 8`, with no logic of its own. It has:

- **One shared fetch block:** one PC, one decoder, one set of pipeline latches and one 64 × 16-bit instruction memory.
- **Four tiny-CPU datapaths in lock-step:** CPU 0 holds bits 7:0, CPU 1 bits 15:8, CPU 2 bits 23:16 and CPU 3 bits 31:24. Each is two nibbles.
- **Eight 32-bit registers and a 32-bit Q,** each split into eight 4-bit slices.
- **Three byte links, L1 to L3,** at bit boundaries 7/8, 15/16 and 23/24. A carry, the zero detect, SHL and SHR cross them. The zero flag is the NOR of all 32 result bits, so every datapath takes the same branch.

The pins stay 8 bits. `OUT` drives `pins_out` from bits 7:0 only, so the upper bytes never reach a pin. `IN` and `LDI` zero-extend their 8-bit value into the 32-bit datapath.

The [ISA](isa.md) defines instructions, timing and trace formats. The Rust model is `Cpu<8>`, and `protocol_emulator --slices 8` is its reference trace.

### Cascade: bricks as a longer CPU

The brick link lets a 32-bit CPU sit above or below another one, so the carry, zero and shift links continue across the boundary. `pe_cpu32` has `HAS_LO` and `HAS_HI` parameters that say whether a brick is below or above it. A stand-alone brick clears both and ties the link inputs to the single-CPU values. The cascade is a link, not a copy of the datapath, and the 64-bit examples (`carry_64`, `shift_64`) use it.

## U-shaped placement

The four tiny CPUs sit in a U. CPU 0 holds bits 7:0, CPU 1 bits 15:8, CPU 2 bits 23:16 and CPU 3
bits 31:24. The space between the CPUs is free for the wiring.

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

The links join the neighbouring tiny CPUs at the byte boundaries:

| Link | Bit boundary | What crosses it |
| --- | --- | --- |
| L1 | CPU 0 and CPU 1, bits 7 and 8 | carry, shift bits, zero and flag return |
| L2 | CPU 1 and CPU 2, bits 15 and 16 | the same set |
| L3 | CPU 2 and CPU 3, bits 23 and 24 | the same set |

Each link has these wires:

| Wires | Direction | What it carries |
| ---: | --- | --- |
| 1 | towards CPU 3 | carry |
| 4 | both ways | shift bits: ALU and Q, left and right |
| 1 | towards CPU 3 | zero, reduced along the chain |
| 2 | towards CPU 0 | flag return: the global C and Z, sent back to every tiny CPU |

That is 8 wires per link and 24 for the whole U. The carry runs once from CPU 0 to CPU 3, and the
carry out of CPU 3 is the C flag. Every tiny CPU needs the same C and Z, because every one of them
takes the same branch. The flag return is how that happens.

Shared buses run along the U as well:

| Bus | Wires | Reaches |
| --- | ---: | --- |
| `pins_in` | 8 | every tiny CPU, for `JMP` and `WAIT` conditions; CPU 0 also takes it for `IN` |
| `pins_out` | 8 | driven by CPU 0 only, since `OUT` reads bits 7:0 |
| Instruction memory write port | 16 data, 6 address, 1 enable | every tiny CPU's copy of the program |

`IN` and `LDI` write the full 32-bit register. CPU 0 takes the 8-bit value and CPUs 1 to 3 write
zeros, so every tiny CPU still performs a write.

The carry ripples through all eight nibbles in one EX cycle, and the zero reduction and flag return
follow in the same cycle. This combined path decides whether the 10.4 ns clock holds, and it is the
path that misses timing in the standalone 32-bit CPU run ([status](STATUS.md#physical)).

This is the placement target for the physical flow. It is **not yet validated**: the staged
LibreLane runs in `scripts/librelane/staged/RESULTS.md` use rectangular regions and state that they
are not a U-shaped CPU proof. The U is therefore a design decision, not a measured layout.

## Target

```text
+---------------- Perimeter I/O corridor ----------------+
|                                                         |
|    West                 Center              East        |
|  +-----------+       +---+---+                          |
|  |   eFPGA   |       | T0| T1|                          |
|  +-----------+       +---+---+      +-----------+       |
|                      | T3| T2|      |   eTPU    |       |
|  +-----------+       +---+---+      +-----------+       |
|  | Data SRAM |                                          |
|  +-----------+                                          |
|                                                         |
+---------------------------------------------------------+
```

`T0` to `T3` are the four tiny CPUs. The CPU is drawn as a 2 × 2 block for the layout, and the U is the placement of its datapath slices. The eFPGA and SRAM have independent footprints; their vertical order is not fixed. The Tiny Tapeout allocation is **8 × 4 tiles (1724.16 × 710.64 µm)**. The clock target is **10.4 ns**, approximately 96 MHz.

### Shared SRAM interface

The ASIC data memory is one `RM_IHPSG13_1P_64x16_c2` hard macro, separate from CPU instruction memory. A round-robin arbiter grants at most one request per clock to the CPU, eTPU or eFPGA serial adapter and tags each response for its requester. All three clients access the same storage directly.

- The CPU addresses 32-bit words. Address `a` in `0..31` maps to SRAM word `2a` for bits 15:0 and `2a + 1` for bits 31:16. Both loads and stores access the low half first. Addresses `32..127` return zero on reads and discard writes without accessing SRAM.
- The eFPGA and eTPU address 16-bit words directly with six address bits. A 32-bit CPU access is two independently arbitrated requests, not an atomic transaction. Programs must coordinate if multiple clients access the same data.
- The registered SRAM interface responds two clocks after the grant. The complete CPU load/store latency also depends on the adapter and arbitration; it is not part of the ISA contract.

## eFPGA

`br_efpga` provides four LUT4s with optional output registers, eight logical external inputs and outputs, and a configurable switch matrix. The 176-bit scan chain configures LUT truth tables, input selects, register enables and output routes. Logic connects to the shared SRAM through `br_efpga_client`: the fabric shifts a 23-bit `{write, addr[5:0], wdata[15:0]}` command, starts it with `go`, and observes `busy` and the serial response bit. See the [fabric configuration and command format](brick_model.md#4-efpga).

## eTPU

One sequencer (`etpu_port`) drives one matrix unit (`etpu`). The matrix unit has a 2 × 2 weight-stationary array with signed INT8 operands, configurable 8–32-bit accumulators (32-bit default), and ReLU on results. Its peak is four MACs per cycle; SRAM requests and sequencer overhead limit sustained throughput. It keeps working state in registers and uses the shared SRAM for operands and results.

The software models start a job on a rising edge of eFPGA `ext_out[0]`. The default job reads weight rows at SRAM words 0–1 and stream data at words 2–3, then writes two 32-bit results to words 4–7, low half first. See the [job and timing contract](brick_model.md#5-etpu). The external programming and observation interface is subject to the harness pin budget.

## Physical floorplan requirement

Validate five parts independently before composing the chip:

1. **32-bit CPU:** place and route the four tiny CPUs in the U, with the shared fetch block and instruction memory. Validate it as one cascade, not as separate lanes.
2. **SRAM:** validate the hard macro in a standalone wrapper, including power, signal access and physical views.
3. **eFPGA:** place and route the fabric as a separate west-side block.
4. **eTPU:** place and route the single-client implementation as the east-side block.
5. **I/O corridor:** verify access and routing to the legal harness pins independently of block placement.

Integrate the blocks in the fixed die as shown above. Route the integrated chip flat, retaining the SRAM as a hard macro. Check actual placed outlines, SRAM halo, interconnect channels, and post-CTS area and legalization. Stop on power-grid violations. Final acceptance requires connected power, setup and hold closure, routing and signoff DRC, LVS, antenna checks, and Tiny Tapeout precheck on the final streamout. See [status](STATUS.md#physical) for the open gates and evidence.

### Perimeter I/O ring

Reserve a continuous signal-routing and pin-access corridor inside all four edges, including the corners. Keep all four block footprints inside its inner boundary. The corridor carries individual routes to and from exterior pins; it is distinct from the PDN and does not require a custom pad ring.

Use the harness-defined pin locations, layers and directions. A corridor on all four sides does not imply that the harness exposes user pins on all four sides. Size the corridor against the routing rules, pin access and power clearances. Audit the available pins; multiplex functions on those pins where necessary.

## Area

The SRAM LEF gives an outline of **236.8 × 64.36 µm** (approximately **15,240 µm²**) before halo and access space. Use standalone routed footprints to budget the CPU, eFPGA and eTPU, then include integration logic, routing channels and the I/O corridor. Fit is established by legal placement and routing, not by summing cell areas.

## Matriochki

One ASIC is one brick. A PCB can connect multiple bricks at their edges, and another process could integrate many bricks on one die for inference. Each additional brick adds a CPU, eFPGA, SRAM and eTPU. Each CPU runs its own instruction stream. The inter-brick electrical interface, pin map and protocol are outside this submission.

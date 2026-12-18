# Matriochki brick architecture

One Tiny Tapeout ASIC is one Matriochki brick: a 32-bit programmable protocol CPU built as four tiny CPUs in a U, with a separate eFPGA, data SRAM and eTPU beside it. A perimeter I/O corridor connects the brick to the Tiny Tapeout harness. This document specifies the target; [status](STATUS.md) tracks implementation and validation.

The design is nested. A brick holds a 32-bit CPU; the CPU is four 8-bit tiny CPUs; each tiny CPU is two 4-bit nibbles. The same rule repeats at every level: a unit is joined to its neighbour by a link, and the links carry only what crosses the boundary. Box within box within box.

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

## Nibble

A nibble holds its own part of the datapath. Its registers, Q, operand muxes, ALU and write-back stay
inside it. The RTL is `systemverilog/rtl/pe_nibble.sv`, and `pe_alu_slice.sv` is its ALU.

```text
+-------------------------------------------------------+
|  nibble (4-bit CPU), bits 3:0 of every register       |
|  8 x 4-bit registers, Q, operand muxes, forwarding,    |
|  4-bit ALU slice, write-back latches                   |
|                                                       |
|  IN and LDI data in:      4 bits of pins_in or imm    |
|  OUT register out:        4 bits (CPU 0 low nibble)   |
+-------------------------------------------------------+
   | carry g/p, zero, zero sel | shl f/q (up)    | shr f/q (down)
   v                           v                 ^
  prefix tree and neighbour nibble (see the nibble link)
```

Control stays in one place. The decoder, program counter, pipeline latches, DLY and instruction memory
are shared by every nibble of the CPU, and each nibble receives the same selects.

All eight nibbles of the 32-bit CPU are the same module with the same parameters. The upper nibbles
receive a zero-extended `IN` or `LDI` value, and only the OUT bits of nibbles 0 and 1 are read, so
one hardened nibble can be placed eight times.

## Tiny CPU

Two nibbles form a tiny CPU with an 8-bit datapath. Used alone, it has one decoder, program counter,
instruction memory and set of pipeline latches. In the 32-bit CPU, all four tiny-CPU datapaths share
one control/fetch block; there are no per-byte copies of the program:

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

The nibble link is the set of signals a nibble exposes to its neighbour. These are the ports of
`pe_nibble`, one entry per signal:

| Signals | Direction | What crosses |
| --- | --- | --- |
| `carry_group_g`, `carry_group_p` | up | group generate and propagate of the nibble's ALU carry, combined by the prefix tree |
| `zero_sel_out` | up | bit 3 of `R \| S_eff`: the carry out of this nibble if its result is zero. The nibble above uses it to pick its zero term |
| `result_zero` | up | the nibble's result is all zero; ANDed with the other nibbles |
| `shl_out_f`, `shl_out_q` | up | bit 3 of the ALU result and of Q, entering bit 0 of the nibble above |
| `shr_out_f`, `shr_out_q` | down | bit 0 of the ALU result and of Q, entering bit 3 of the nibble below |

A nibble does not forward its carry. It reports its group generate and propagate, and the carry into
each nibble is a prefix combination of them. The RTL's `protocol_emulator` builds that prefix tree
over all nibbles of the CPU, with `PREFIX_LEVELS = $clog2(SLICES)` levels, so the carry does not
ripple through the nibbles one by one.

The zero flag does not wait for the carry. Each ALU slice computes two zero terms in advance, one for
carry-in 0 and one for carry-in 1. A nibble picks between them with `zero_sel_in`, the `zero_sel_out`
of the nibble below, instead of its real carry. This gives the exact zero of the whole sum: when
every nibble below has a zero result, its carry out is `R | S_eff` of its bit 3, which is what
`zero_sel_out` is. As soon as one nibble's result is not zero, the AND is 0 whatever the nibbles
above pick. The bottom nibble uses the real carry-in, from control or from the brick below. The
select takes one hop from the neighbour's operands and does not ripple, so Z is the per-nibble zero
terms, one 2-to-1 select each, and their AND, beside the carry prefix tree.

The shifted-in bit is the neighbour's ALU result, so a shift waits for that neighbour's carry. Shifts
take one hop across each boundary, and they do not form a chain of their own.

## 32-bit CPU

`pe_cpu32` is `protocol_emulator` at `SLICES = 8`, with no logic of its own. It has:

- **One shared fetch block:** one PC, one decoder, one set of pipeline latches and one 64 × 16-bit instruction memory.
- **Four tiny-CPU datapaths in lock-step:** CPU 0 holds bits 7:0, CPU 1 bits 15:8, CPU 2 bits 23:16 and CPU 3 bits 31:24. Each is two nibbles.
- **Eight 32-bit registers and a 32-bit Q,** each split into eight 4-bit slices.
- **Three byte links, L1 to L3,** at bit boundaries 7/8, 15/16 and 23/24. The carry, the zero detect, SHL and SHR cross them.

The zero flag is the AND of the eight per-nibble zero terms, so every tiny CPU takes the same branch.
C is the carry out of the top nibble, which is also what a brick above receives as its carry in.

The pins stay 8 bits. `OUT` drives `pins_out` from bits 7:0 only, so the upper bytes never reach a pin.
`IN` and `LDI` zero-extend their 8-bit value into the 32-bit datapath.

The [ISA](isa.md) defines instructions, timing and trace formats. The Rust model is `Cpu<8>`, and
`protocol_emulator --slices 8` is its reference trace.

### Cascade: bricks as a longer CPU

The brick link lets a 32-bit CPU sit above or below another one, so the carry, zero and shift links continue across the boundary. `pe_cpu32` has `HAS_LO` and `HAS_HI` parameters that say whether a brick is below or above it. A stand-alone brick clears both and ties the link inputs to the single-CPU values. The cascade is a link, not a copy of the datapath, and the 64-bit examples (`carry_64`, `shift_64`) use it.

The opt-in [`br_cascade_edge` adapter](multi_brick_edge.md) packages that link as four signals
in each direction, supplies endpoint tie-offs, and adds no RTL clock cycles. It is not a
serializer or electrical interface: a parallel off-chip edge needs eight simultaneous signal
conductors, plus clock/reset and electrical support. The current Tiny Tapeout wrapper does not
expose this adapter; its pin budget and the unvalidated board/timing requirements are documented
separately from the same-die synchronous contract.

## U-shaped link topology

The four tiny CPUs are chained in a U. CPU 0 holds bits 7:0, CPU 1 bits 15:8, CPU 2 bits 23:16 and
CPU 3 bits 31:24. Each link joins only neighbours in the chain, so the U is the order of the
links, the same at every level of the cascade. The floorplan places the tiny CPUs in the same U
([physical placement](#physical-placement)).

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

| Link | Bit boundary | Signals |
| --- | --- | --- |
| L1 | CPU 0 and CPU 1, bits 7 and 8 | carry group g/p, zero, zero select, shl f/q up, shr f/q down |
| L2 | CPU 1 and CPU 2, bits 15 and 16 | the same set |
| L3 | CPU 2 and CPU 3, bits 23 and 24 | the same set |

The nibble link carries the same signals at bit 3/4, 11/12, 19/20 and 27/28, inside the tiny CPUs.
The carry and zero terms are prefix terms, so the physical tree decides how many wires cross each
link. The RTL does not yet fix that number, and this document does not give one.

C and Z are single values in the shared control block. Inside a brick, C is the carry out of the top
nibble and Z is the AND of all nibble zero terms. A brick with `HAS_HI` set takes them from the brick
above through `flag_c_hi_in` and `flag_z_hi_in`, so the whole cascade branches on the same flags.

Shared buses reach every tiny CPU:

| Bus | Wires | Reaches |
| --- | ---: | --- |
| `pins_in` | 8 | every tiny CPU, for `JMP` and `WAIT` conditions; CPU 0 also takes it for `IN` |
| `pins_out` | 8 | driven by CPU 0 only, since `OUT` reads bits 7:0 |
| Instruction memory write port | 16 data, 6 address, 1 enable | the single shared instruction memory; decoded controls reach all four datapaths |

`IN` and `LDI` write the full 32-bit register. CPU 0 takes the 8-bit value and CPUs 1 to 3 write
zeros, so every tiny CPU still performs a write.

The carry prefix tree, the zero terms and their AND, and the shift hops all fall in the same EX
cycle. The zero flag no longer passes through the carry tree. This combined path must meet the 10.4 ns clock. An earlier standalone 32-bit CPU run missed timing; that result
does not qualify the current RTL ([status](STATUS.md#physical)).

### Physical placement

The production Tiny Tapeout flow places the brick hierarchically, as fixed rectangles. Each
nibble, the instruction memory, the eFPGA and the eTPU is hardened on its own
([block configs](../scripts/librelane/README.md#hard-blocks-of-the-tiny-tapeout-top)), and
the top places those blocks and the SRAM macro at fixed origins. Only the glue between them is
placed as standard cells: fetch, decode, pipeline control, the carry and zero prefix logic, the
SRAM arbiter, the loader and the wrapper multiplexers.

The routed die, to scale (one character is about 24 µm wide and 36 µm high):

```text
........................................................................
..............................000000000111111111........................
...EEEEEEEEEEEE.IIIIIIIIIII...000000000111111111.........TTTTTTTTTTTTT..
...EEEEEEEEEEEE.IIIIIIIIIII...000000000111111111.........TTTTTTTTTTTTT..
...EEEEEEEEEEEE.IIIIIIIIIII...000000000111111111.........TTTTTTTTTTTTT..
...EEEEEEEEEEEE.IIIIIIIIIII...000000000111111111.........TTTTTTTTTTTTT..
...EEEEEEEEEEEE.IIIIIIIIIII...000000000111111111.........TTTTTTTTTTTTT..
...EEEEEEEEEEEE.IIIIIIIIIII...000000000111111111.........TTTTTTTTTTTTT..
...EEEEEEEEEEEE.IIIIIIIIIII..............................TTTTTTTTTTTTT..
................IIIIIIIIIII..............................TTTTTTTTTTTTT..
................IIIIIIIIIII..............................TTTTTTTTTTTTT..
................IIIIIIIIIII..............................TTTTTTTTTTTTT..
................IIIIIIIIIII...333333333222222222.........TTTTTTTTTTTTT..
................IIIIIIIIIII...333333333222222222.........TTTTTTTTTTTTT..
................IIIIIIIIIII...333333333222222222.........TTTTTTTTTTTTT..
................IIIIIIIIIII...333333333222222222.........TTTTTTTTTTTTT..
...SSSSSSSSS....IIIIIIIIIII...333333333222222222.........TTTTTTTTTTTTT..
...SSSSSSSSS....IIIIIIIIIII...333333333222222222.........TTTTTTTTTTTTT..
..............................333333333222222222........................
........................................................................
```

`E` is the eFPGA, `S` the data SRAM, `I` the instruction memory, `0` to `3` the tiny CPUs and `T`
the eTPU. The glue logic fills the free space, mostly the channel between the two CPU rows and
the space around the SRAM.

| Block | Module | Size (µm) | Lower-left origin (µm) |
| --- | --- | --- | --- |
| eFPGA | `br_efpga` | 299.52 × 260.82 | (60.48, 389.34) |
| Data SRAM | `RM_IHPSG13_1P_64x16_c2` | 236.8 × 64.36 | (60.48, 80.64) |
| Instruction memory | `pe_instruction_memory` | 270.72 × 559.44 | (379.68, 75.6) |
| Tiny CPU 0: nibbles 0, 1 | `pe_nibble` × 2 | 100.8 × 230.58 each | (729.12, 427.14), (830.88, 427.14) |
| Tiny CPU 1: nibbles 2, 3 | `pe_nibble` × 2 | 100.8 × 230.58 each | (936.48, 427.14), (1038.24, 427.14) |
| Tiny CPU 2: nibbles 4, 5 | `pe_nibble` × 2, mirrored | 100.8 × 230.58 each | (1038.24, 52.92), (936.48, 52.92) |
| Tiny CPU 3: nibbles 6, 7 | `pe_nibble` × 2, mirrored | 100.8 × 230.58 each | (830.88, 52.92), (729.12, 52.92) |
| eTPU | `etpu_single` | 310.08 × 540.54 | (1370.4, 83.16) |

The tiny CPUs form the same U as their links: L1 joins CPU 0 to CPU 1 along the top row, L2 goes
down the east side to CPU 2, and L3 runs back west along the bottom row to CPU 3. The two
nibbles of a tiny CPU abut, 0.96 µm apart, so the nibble link is the shortest hop. A nibble has
all its datapath, control and link pins on one edge. The bottom row is mirrored (`FS`), so every
nibble faces the 144 µm channel between the rows, where the shared control logic sits. The
instruction memory faces that channel from the west, with its pins on its east edge.

Every block origin is on the 0.48 µm Metal2 pitch and the 3.78 µm row grid. Its x position modulo
50 µm lies between 10 and 41 µm, so the block's own Metal4 power straps keep clear of the top's
straps. Each block is tied to the top grid's Metal1 rails across its 10 µm halo
(`tiny_tapeout/src/pdn_macros.tcl`). The current results are in
[verification](verification.md#tiny-tapeout).

The [staged physical flow](../scripts/librelane/staged/README.md) is an earlier experiment that
fenced soft logic into U-ordered regions. The production flow does not use it
([run evidence](../scripts/librelane/staged/RESULTS.md)).

## Target

```text
+---------------------- Perimeter I/O corridor -----------------------+
|                                                                     |
|  +-----------+  +--------+   +-----+-----+          +-----------+   |
|  |   eFPGA   |  |        |   |  T0 |  T1 |          |           |   |
|  +-----------+  |  imem  |   +-----+-----+          |   eTPU    |   |
|                 |        |   control channel        |           |   |
|  +-----------+  |        |   +-----+-----+          |           |   |
|  | Data SRAM |  |        |   |  T3 |  T2 |          |           |   |
|  +-----------+  +--------+   +-----+-----+          +-----------+   |
|                                                                     |
+---------------------------------------------------------------------+
```

`T0` to `T3` are the four tiny CPUs, each a pair of hardened nibbles, chained by the U links described above. Every block is a fixed rectangle; the [physical placement](#physical-placement) gives the routed shape and coordinates. The Tiny Tapeout allocation is **8 × 4 tiles (1724.16 × 710.64 µm)**. The clock target is **10.4 ns**, approximately 96 MHz.

### Shared SRAM interface

The ASIC data memory is one `RM_IHPSG13_1P_64x16_c2` hard macro, separate from CPU instruction memory. A round-robin arbiter grants at most one request per clock to the CPU, eTPU, eFPGA serial adapter or optional TT serial host and tags each response for its requester. All clients access the same storage directly; the host adds no memory bank or CPU.

The default `br_brick` disables the host. The TT wrapper enables it internally and multiplexes its
synchronous command/response pins onto `uio[6:2]` after loader header `30`; header `31` restores PC
observation. It supports preload while the CPU is held reset and live refill without CPU reset.
See the [host pin, ownership and reset contract](info.md#serial-sram-host-port). Software brick
models retain their three original clients and do not model this TT-specific host transport.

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

1. **32-bit CPU:** harden the nibble and the instruction memory as blocks, then place eight nibbles as the four tiny CPUs of the U with the shared fetch block between them. Validate it as one cascade, not as separate lanes.
2. **SRAM:** validate the hard macro in a standalone wrapper, including power, signal access and physical views.
3. **eFPGA:** harden the fabric as a separate west-side block.
4. **eTPU:** harden the single-client implementation as the east-side block.
5. **I/O corridor:** verify access and routing to the legal harness pins independently of block placement.

Each block is signed off on its own (setup, hold, DRC, LVS, antenna) against block-port delays from `scripts/librelane/tt_macro.sdc`. Integrate the blocks in the fixed die as shown above: place them as macros at fixed origins, then place and route only the glue logic between them, with the SRAM and the hardened blocks kept as hard macros. Check actual placed outlines, SRAM halo, interconnect channels, and post-CTS area and legalization. Stop on power-grid violations. Final acceptance requires connected power, setup and hold closure, routing and signoff DRC, LVS, antenna checks, and Tiny Tapeout precheck on the final streamout. See [status](STATUS.md#physical) for the open gates and evidence.

### Perimeter I/O ring

Reserve a continuous signal-routing and pin-access corridor inside all four edges, including the corners. Keep all four block footprints inside its inner boundary. The corridor carries individual routes to and from exterior pins; it is distinct from the PDN and does not require a custom pad ring.

Use the harness-defined pin locations, layers and directions. A corridor on all four sides does not imply that the harness exposes user pins on all four sides. Size the corridor against the routing rules, pin access and power clearances. Audit the available pins; multiplex functions on those pins where necessary.

## Area

The SRAM LEF gives an outline of **236.8 × 64.36 µm** (approximately **15,240 µm²**) before halo and access space. The hardened blocks give the other footprints: eight nibbles of 100.8 × 230.58 µm (about 185,940 µm² together), the instruction memory 270.72 × 559.44 µm (151,450 µm²), the eFPGA 299.52 × 260.82 µm (78,120 µm²) and the eTPU 310.08 × 540.54 µm (167,610 µm²). Together with the SRAM they cover about 598,000 µm² of the 1,225,260 µm² die, before halos. The glue logic, routing channels and the I/O corridor share the rest. Fit is established by legal placement and routing, not by summing cell areas.

## Matriochki

One ASIC is one brick. A PCB can connect multiple bricks at their edges, and another process could integrate many bricks on one die for inference. Each additional brick adds a CPU, eFPGA, SRAM and eTPU. Each CPU runs its own instruction stream. The inter-brick electrical interface, pin map and protocol are outside this submission.

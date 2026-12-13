# Matriochki brick architecture

One Tiny Tapeout ASIC is one Matriochki brick: a 32-bit programmable protocol CPU in the center, separate eFPGA and data SRAM blocks on the west side, and one eTPU on the east side. A perimeter I/O corridor connects the brick to the Tiny Tapeout harness. This document specifies the target; [status](STATUS.md) tracks implementation and validation.

## Levels

| Level | Unit | Composition |
| ---: | --- | --- |
| 0 | Nibble | One 4-bit ALU slice and its share of the datapath state |
| 1 | Tiny CPU | Two nibbles forming an 8-bit datapath with shared control |
| 2 | 32-bit CPU | Four byte lanes, eight nibbles total, sharing fetch and control |
| 3 | Brick | One 32-bit CPU, one eFPGA, one data SRAM and one eTPU |
| 4 | Matriochki | Multiple bricks connected at their edges |

## Target

```text
+---------------- Perimeter I/O corridor ----------------+
|                                                         |
|    West                 Center              East        |
|  +-----------+                                          |
|  |   eFPGA   |      +------------+      +-----------+   |
|  +-----------+      | 32-bit CPU |      |   eTPU    |   |
|                     +------------+      +-----------+   |
|  +-----------+                                          |
|  | Data SRAM |                                          |
|  +-----------+                                          |
|                                                         |
+---------------------------------------------------------+
```

The eFPGA and SRAM have independent footprints; their vertical order is not fixed. The Tiny Tapeout allocation is **8 × 4 tiles (1724.16 × 710.64 µm)**. The clock target is **10.4 ns**, approximately 96 MHz.

### Shared SRAM interface

The ASIC data memory is one `RM_IHPSG13_1P_64x16_c2` hard macro, separate from CPU instruction memory. A round-robin arbiter grants at most one request per clock to the CPU, eTPU or eFPGA serial adapter and tags each response for its requester. All three clients access the same storage directly.

- The CPU addresses 32-bit words. Address `a` in `0..31` maps to SRAM word `2a` for bits 15:0 and `2a + 1` for bits 31:16. Both loads and stores access the low half first. Addresses `32..127` return zero on reads and discard writes without accessing SRAM.
- The eFPGA and eTPU address 16-bit words directly with six address bits. A 32-bit CPU access is two independently arbitrated requests, not an atomic transaction. Programs must coordinate if multiple clients access the same data.
- The registered SRAM interface responds two clocks after the grant. The complete CPU load/store latency also depends on the adapter and arbitration; it is not part of the ISA contract.

## 32-bit CPU

`pe_cpu32` uses one PC, decoder, pipeline and 64 × 16-bit flop-based instruction memory. It has eight 32-bit registers and one 32-bit `Q` register. `IN` and `OUT` use an eight-bit logical pin bus. The [ISA](isa.md) defines instructions, timing and trace formats.

### Tiny CPU as two 4-bit CPUs

Two 4-bit slices form an 8-bit byte lane; four byte lanes form the 32-bit datapath. The slices implement portions of one instruction stream, not independently programmable cores. In `systemverilog/rtl/protocol_emulator.sv`, `SLICES = 2` selects the 8-bit core and `SLICES = 8` is the configuration used by `pe_cpu32`.

Each slice contributes four bits to the register file, `Q`, ALU and writeback path. Carry and zero detection span the configured width, and left/right shifts pass bits across slice boundaries. Flags are shared in the control path. `OUT` takes bits 7:0 from the operand.

## eFPGA

`br_efpga` provides four LUT4s with optional output registers, eight logical external inputs and outputs, and a configurable switch matrix. The 176-bit scan chain configures LUT truth tables, input selects, register enables and output routes. Logic connects to the shared SRAM through `br_efpga_client`: the fabric shifts a 23-bit `{write, addr[5:0], wdata[15:0]}` command, starts it with `go`, and observes `busy` and the serial response bit. See the [fabric configuration and command format](brick_model.md#4-efpga).

## eTPU

One sequencer (`etpu_port`) drives one matrix unit (`etpu`). The matrix unit has a 2 × 2 weight-stationary array with signed INT8 operands, configurable 8–32-bit accumulators (32-bit default), and ReLU on results. Its peak is four MACs per cycle; SRAM requests and sequencer overhead limit sustained throughput. It keeps working state in registers and uses the shared SRAM for operands and results.

The software models start a job on a rising edge of eFPGA `ext_out[0]`. The default job reads weight rows at SRAM words 0–1 and stream data at words 2–3, then writes two 32-bit results to words 4–7, low half first. See the [job and timing contract](brick_model.md#5-etpu). The external programming and observation interface is subject to the harness pin budget.

## Physical floorplan requirement

Validate five parts independently before composing the chip:

1. **32-bit CPU:** place and route the shared-control datapath and instruction memory.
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

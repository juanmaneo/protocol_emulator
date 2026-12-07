# Proposed architecture: 32-bit cascadable fabric

This is a proposal. Nothing here is in `tiny_tapeout/`, which still holds the submitted core.
The bridge (`rtl/br_bridge.sv`) and one eTPU (`rtl/etpu.sv`) have been hardened with LibreLane.
The grid is not in RTL yet.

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

Four tiny CPUs form the 32-bit CPU in the middle. Four eTPUs sit at the corners, and four
bridges sit between them. Each bridge is a small eFPGA with some SRAM.

```text
+---------------+        +---------------+        +---------------+
|   eTPU 0      |<------>| North bridge  |<------>|   eTPU 1      |
+---------------+        +---------------+        +---------------+
        ^                        ^                        ^
        v                        v                        v
+---------------+        +---------------+        +---------------+
| East bridge   |<------>|  32-bit CPU   |<------>| West bridge   |
+---------------+        +---------------+        +---------------+
        ^                        ^                        ^
        v                        v                        v
+---------------+        +---------------+        +---------------+
|   eTPU 2      |<------>| South bridge  |<------>|   eTPU 3      |
+---------------+        +---------------+        +---------------+
```

The pieces:

- **32-bit CPU.** Four identical tiny CPUs, each with an 8-bit datapath, running in lock-step.
  Each one holds its own copy of the program unless the open decision below says otherwise.
- **Bridges.** Each bridge is an eFPGA plus a 64 × 16 SRAM. See [Bridge block](#bridge-block).
- **eTPUs.** Four small tensor units for inference, one per corner. See [eTPU](#etpu).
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

### Local SRAM arbitration

Each bridge's SRAM is local to that bridge. The CPU, its two neighboring eTPUs, and the local eFPGA
can request accesses, but the SRAM macro itself remains reachable only through the bridge. The
standalone prototype in `rtl/br_sram_arbiter.sv` defines the first arbitration contract; it is not
wired into `br_bridge.sv` yet.

The arbiter has four clients. Client 0 is the CPU, clients 1 and 2 are the two neighboring eTPUs,
and client 3 is the local eFPGA. A request carries a read/write bit, a 6-bit word address, and
16-bit write data. On each rising edge, a request is accepted when its `req_valid` and one-hot
`req_ready` bits are both high. Round-robin selection starts at client 0 after reset and advances
after every accepted request. With all four clients continuously requesting, each gets one SRAM
access every four cycles. There is no request queue and no response backpressure.

The selected request drives the single SRAM port. One cycle later, `rsp_valid` identifies the
requesting client and `rsp_data` carries the SRAM's registered data. Responses may be returned on
consecutive cycles, with one-hot tags tracking the corresponding accepted requests. Reset is
active-low and synchronous. This is a point-to-point SRAM interface, not an eFPGA crossbar: the
current 8-bit `ext_in`/`ext_out` fabric is not used to carry the 16-bit memory request and response.

## eTPU

An eTPU is a small tensor unit for inference. It is a matrix multiplier with a sequencer around
it. The first version is small enough to fit next to a bridge. The area and timing come from a
LibreLane run of one eTPU, and the rest of the spec is still a proposal.

The first version keeps the matrix unit and drops the rest:

```text
              bridge fabric (operand and result port)
                 |                          ^
          16-bit |                          | 32-bit
        operands v                          |
   +------------------+   +------------------------------+
   |  sequencer       |-->|  matrix unit                 |
   |  loop counts,    |   |  2 x 2 INT8 MAC array,       |
   |  address         |   |  32-bit accumulators, ReLU   |
   +------------------+   +------------------------------+
```

The spec, with each number marked by where it came from:

| Item | Value | Basis |
| --- | --- | --- |
| Operands | signed INT8 weights and activations | proposal: INT8 is the smallest width that is still useful for inference |
| Accumulators | 32-bit | standard for INT8 multiply-accumulate; a proposal |
| Matrix unit | 2 × 2 MAC array, weight-stationary, 4 MACs per cycle | proposal |
| Activation | ReLU as a clamp on the accumulator output | proposal, no separate vector unit |
| Scalar unit | the sequencer: loop counts and addresses | proposal |
| Memory | none of its own. Reads and writes go through a bridge | owner: the SRAM is reachable only from the bridge next to it |
| Throughput | 4 MACs per cycle, 8 ops per cycle; 400 MOPS at 50 MHz | derived, optimistic: the bridge SRAM read is one 16-bit word, so operand bandwidth limits this |
| Area | 54,013 µm² each | measured, standard cells only, generic SDC. See [verification.md](verification.md#etpu-hardening) |

Each eTPU touches two bridges. eTPU 0 reaches the North and East bridges, eTPU 1 the North and
West, eTPU 2 the South and East, and eTPU 3 the South and West. Every bridge touches the CPU and
two eTPUs, so an eTPU can take its operands from either of its two bridges.

The operand port is not designed. The eTPU has no SRAM of its own. It gets operands from one of
its neighbouring bridges, and the bridge fabric has to move the words. Choosing which bridge and how
the fabric carries the words is the next design step.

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

## Cache hierarchy

Three cache levels sit between the datapath and the bridge SRAM. The SRAM is the only data memory,
so the caches hold words read from it. Instruction memory is not cached: each tiny CPU already holds
its program locally.

The sizes below are assumed, not measured. Each level is direct-mapped and write-through, and each
level holds more bits than the one closer to the datapath.

| Level | Instances | Serves | Lines | Line width | Data bits | Tag and valid bits |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| L1 | 8 | one 4-bit slice | 4 | 4 | 128 | 160 |
| L2 | 4 | one 8-bit tiny CPU | 8 | 8 | 256 | 128 |
| L3 | 1 | the 32-bit CPU | 16 | 32 | 512 | 48 |

```text
datapath slice --> L1 (per 4-bit slice) --> L2 (per tiny CPU) --> L3 (per 32-bit CPU) --> bridge arbiter --> SRAM
```

A miss in one level goes to the next. Hits are served locally, and writes go through to the SRAM.

Two details follow from the bit-sliced layout:

- A hit is a hit for the whole word only when every slice agrees. The hit signal crosses the U the
  same way the carry does, so it adds to the flag-return path in [Grid routing](#grid-routing).
- L1 replicates its tags in each slice. That is 160 bits, and it is the first place to save area if
  the layout allows it.

The storage is 1,232 bits: 896 data and 336 tag and valid. As flops at 49 µm² per bit that is
60,368 µm². With one write-enable mux per bit (about 67 µm², inference) it is 82,544 µm². A single
64 × 16 SRAM macro holds 1,024 bits for 15,240 µm². Using one for most of the storage would leave
208 bits as flops, about 25,432 µm² in total, but every hit would then wait for the registered SRAM
read. This is an open decision below.

## Area

Figures are in µm². "Measured" means it came out of the flow. "Derived" means arithmetic on
measured or sourced numbers. "Assumed" means a guess to be replaced.

| Item | Estimate | Basis |
| --- | ---: | --- |
| Usable area at 60% density | 724,902 | derived: 0.60 × 1,208,170 (core) |
| Usable area at 80% density | 966,536 | derived: 0.80 × 1,208,170 |
| One tiny CPU, standard cells | 147,467 | measured, 30 November 2026 run |
| Instruction memory flops in one CPU (64 × 16) | about 50,176 | derived: 1,024 × 49 µm² (mapped average) |
| Instruction memory SRAM in one CPU (64 × 16) | 15,240 | from the CMOS5L PDK LEF, snapshot `89d42ee6`. Not yet rechecked against the pinned PDK ([verification.md](verification.md#sram)) |
| One tiny CPU, SRAM instruction memory | about 112,531 | derived: 147,467 − 50,176 + 15,240. Upper bound, since the read mux stays |
| Four tiny CPUs, flop instruction memory | 589,868 | derived: 4 × 147,467. Upper bound, since nothing is shared |
| Four tiny CPUs, SRAM instruction memory | 450,124 | derived: 4 × 112,531 |
| Four bridge SRAMs (64 × 16) | 60,960 | derived: 4 × 15,240, same datasheet |
| One bridge fabric, with the SRAM macro's standard cells | 87,160 | measured: LibreLane on CMOS5L ([verification.md](verification.md#fabric-with-the-sram-macro)) |
| Four bridge fabrics | 348,640 | derived: 4 × 87,160. The fabric-only run gives 85,754, so this is slightly high |
| One eTPU | 54,013 | measured, LibreLane on CMOS5L ([verification.md](verification.md#etpu-hardening)) |
| Four eTPUs | 216,052 | derived: 4 × 54,013 |
| Cache hierarchy, flops only (1,232 bits) | 60,368 | derived: 1,232 × 49. Assumed sizes, see [Cache hierarchy](#cache-hierarchy) |
| Cache hierarchy, with write-enable muxes | 82,544 | assumed: 1,232 × 67 |

Four tiny CPUs give exactly the 32-bit register file: 4 × 8 registers × 8 bits is the same 256
bits as 8 × 32. So the registers do not widen. The cost is four copies of the decoder, program
counter and instruction memory.

Each bridge has 680 flops, 672 of them holding the configuration and 8 LUT output registers. The
bridge is hardened with the real SRAM macro. The run used the generic SDC, so the timing is not
final.

Totals for the whole grid, in µm²:

| Option | Four CPUs | Four bridge SRAMs | Four bridge fabrics | Four eTPUs | Total | Left at 60% | Left at 80% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Flop instruction memory | 589,868 | 60,960 | 348,640 | 216,052 | 1,215,520 | −490,618 | −248,984 |
| SRAM instruction memory | 450,124 | 60,960 | 348,640 | 216,052 | 1,075,776 | −350,874 | −109,240 |

With one eTPU the SRAM option leaves 52,799 µm² at 80%. Two eTPUs miss by 1,214 µm². The
flop option misses at both densities, even with one eTPU. These are derived sums, not a place and
route of the whole grid.

With the cache hierarchy (flops, assumed sizes) the SRAM option totals 1,136,144 µm². That is 94.0%
of the 1,208,170 µm² core, leaving −169,608 µm² at 80% density. The flop option is 60,368 µm² worse than without the caches, at −309,352 µm² at 80% density.

Reading the table: the grid does not fit at 60% density under either option. At 80% it fits only
with the SRAM option and at most one eTPU. The eTPU figure is measured, so this is now a real
limit and not an estimate.

Sharing one program counter, decoder and instruction memory across the four cells would remove
three copies of the 50,176 µm² flop memory, about 150,528 µm². That is the main reason to
consider a shared fetch block.

## Placement rules

The partitioner in `crates/partitioner` places software on this grid. Two rules come from the
hardware and are not open:

- A program has at most 64 words, the instruction memory of one tiny CPU. The assembler rejects a
  longer one.
- Only tiny CPU 0 drives `pins_out` and takes `pins_in` for `IN`. A program that uses `OUT` or
  `IN` therefore has to sit on CPU 0. Two such programs cannot share the grid.

The second rule means one pin-driving program at a time, which most of the examples are. That is
the main limit on how much the grid can run in parallel. See the open decisions below.

## Open decisions

| Question | Why it matters |
| --- | --- |
| Pin-driving programs on one grid | Only CPU 0 drives the pins, so the grid runs one `OUT` program at a time. Most examples use `OUT`. Options: give every CPU a pin bus, or accept it. |
| Four lock-step CPUs, or one shared fetch block? | Four copies cost about 150,000 µm² more of flops. Shared fetch needs a control block the grid does not have yet. This doc assumes four copies. |
| Instruction memory: flops or SRAM? | The largest single area choice. Flops do not fit at 80% density with the bridge fabrics. The SRAM read is registered, so the fetch path has to allow for one more cycle. |
| Density target and bridge size | Four bridge fabrics take 348,640 µm². Lowering `N_LUT`, or using fewer bridges, is the lever. Density is set by the flow config. |
| How many eTPUs | Four measured eTPUs take 216,052 µm². One fits at 80% with the SRAM option, two miss by 1,214 µm². |
| eTPU timing path | The worst path runs from `op_data` through the multiply and the accumulate, in one cycle, into `acc`. It arrives at 15.6 ns in the slow corner, 4 ns of which is the generic input delay. An input register would split it, at the cost of one cycle of latency in the RTL and the Rust model. |
| eTPU operand path | The eTPU has no memory of its own. The bridge fabric has to carry its operands, and that design is not started. |
| Where the bridges get pins | `pins_in` and `pins_out` run along the U. A bridge needs one of those buses. |
| Flag return timing | C and Z go forward and back in one EX cycle. The length of that path is not measured yet. |
| Final clock | 50 MHz is the working target. The real number comes from the worst post-route path, and the bridge run has no real SDC yet. |
| Full 8 × 4 tile budget or a subset | Sets the usable area. The competition fixes 8 × 4, so this is a question of how much of it the grid uses. |
| Cache sizes, and SRAM or flops for them | The sizes are assumed. A 64 × 16 macro holds 1,024 bits, so most of the 1,232 bits could be one macro. That saves about 35,000 µm², but adds a registered read to every hit. |
| Cache coherence | The bridge SRAM has four clients (CPU, two eTPUs, eFPGA). A write by another client leaves a cached word stale. Options: the arbiter invalidates the matching line on every accepted write, or only the CPU's own region is cached. Invalidation fits best, because the arbiter already sees every accepted write. |
| Cache tag placement | L1 replicates its 160 tag bits in each slice. Keeping the tags in one place per CPU saves that area, but every L1 lookup then needs the tag holder. |

## Next steps

1. Decide the area question: instruction memory, density, bridge size and eTPU count. The table
   above says the current plan does not fit at 60%.
2. Design the eTPU operand path through the bridge fabric.
3. Decide whether the four tiny CPUs each carry a full program memory, or share one fetch block.
4. Harden the grid and set the clock from the worst post-route path.
5. Change the RTL to a 32-bit grid only after the steps above.

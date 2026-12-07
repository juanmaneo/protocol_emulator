# Proposed architecture: 32-bit cascadable fabric

This is a proposal. Nothing here is in `tiny_tapeout/`, which still holds the submitted core.
One eTPU (`rtl/etpu.sv`) and the bridge (`rtl/br_bridge.sv`) have been hardened with LibreLane.
The bridge run predates its SRAM arbiter, and the bridge has not been re-hardened since. The bridge
cache (`rtl/br_cache.sv`) and the eTPU operand port (`rtl/etpu_port.sv`) are standalone RTL. The
grid is not in RTL yet.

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

A bridge is an eFPGA fabric, a four-client SRAM arbiter and a 64 × 16 SRAM macro, wrapped in
`rtl/br_bridge.sv`. The arbiter (instance `arbiter`, `rtl/br_sram_arbiter.sv`) sits in front of the
macro (instance `sram`, `rtl/br_sram_macro.sv`) and is the only way to reach it. The fabric is not
connected to the arbiter; see [Local SRAM arbitration](#local-sram-arbitration).

```text
+-----------------------------------------------------------------------+
|  bridge (br_bridge)                                                   |
|                                                                       |
|  +--------------------+   +--------------------+   +---------------+  |
|  |  eFPGA             |   |  arbiter           |   |  SRAM 64 x 16 |  |
|  |  (br_efpga)        |   |  (br_sram_arbiter) |-->|  (br_sram_    |  |
|  |                    |   |                    |<--|   macro)      |  |
|  |  8 LUT4 + flops    |   |  4 clients         |   |               |  |
|  |  switch matrix     |   |  round robin       |   |  one port     |  |
|  |  scan config       |   |  write snoop       |   |               |  |
|  +--------------------+   +--------------------+   +---------------+  |
|                                                                       |
+-----------------------------------------------------------------------+
   ^ ext_in[7:0]  ^ ext_out[7:0]  ^ cfg_*   ^ req_*, rsp_*   ^ snoop_*
   (eFPGA)        (eFPGA)         (eFPGA)   (arbiter)        (arbiter)
```

Ports of the bridge:

| Port | Width | Goes to | Meaning |
| --- | ---: | --- | --- |
| `ext_in` | 8 | eFPGA | external inputs, bus lines 1 to 8 |
| `ext_out` | 8 | eFPGA | external outputs, from the switch matrix |
| `cfg_shift`, `cfg_in`, `cfg_update` | 1 each | eFPGA | scan-load the configuration |
| `req_valid`, `req_write` | 4 × 1 | arbiter | per client: request, and write rather than read |
| `req_addr` | 4 × 6 | arbiter | per client: word address, 0 to 63 |
| `req_wdata` | 4 × 16 | arbiter | per client: write data |
| `req_ready` | 4 | arbiter | one-hot grant, combinational |
| `rsp_valid` | 4 | arbiter | one-hot response tag, the cycle after acceptance |
| `rsp_data` | 16 | arbiter | shared by all clients: the macro's registered read data |
| `snoop_valid` | 1 | arbiter | an accepted write drives the SRAM this cycle |
| `snoop_addr` | 6 | arbiter | the word being written |
| `snoop_client` | 2 | arbiter | the writer |
| `clk`, `rst_n` | 1 each | all | clock and reset |

The raw `sram_*` ports of the earlier bridge are now internal wires between the arbiter and the
macro. The eFPGA ports are unchanged.

The bridge has no pins of its own. Its `ext_in` and `ext_out` have to be connected to one of the
buses along the U, which is an open decision below.

### Local SRAM arbitration

Each bridge's SRAM is local to that bridge. The CPU and its two neighboring eTPUs request accesses
through the arbiter in `rtl/br_sram_arbiter.sv`, which `br_bridge` instantiates in front of the
macro. The SRAM macro itself remains reachable only through the bridge.

The arbiter has four clients. Client 0 is the CPU, and clients 1 and 2 are the two neighboring
eTPUs. Client 3 is reserved for the local eFPGA, but the eFPGA is not wired to it: its 8-bit
`ext_in` and `ext_out` cannot carry a 16-bit request. For now client 3 is an external bridge port
like the others. A request carries a read/write bit, a 6-bit word address, and
16-bit write data. On each rising edge, a request is accepted when its `req_valid` and one-hot
`req_ready` bits are both high. Round-robin selection starts at client 0 after reset and advances
after every accepted request. With all four clients continuously requesting, each gets one SRAM
access every four cycles. There is no request queue and no response backpressure.

The selected request drives the single SRAM port. One cycle later, `rsp_valid` identifies the
requesting client and `rsp_data` carries the SRAM's registered data. Responses may be returned on
consecutive cycles, with one-hot tags tracking the corresponding accepted requests. Reset is
active-low and synchronous. This is a point-to-point SRAM interface, not an eFPGA crossbar: the
current 8-bit `ext_in`/`ext_out` fabric is not used to carry the 16-bit memory request and response.

For cache coherence the arbiter broadcasts every accepted write. `snoop_valid` is `sram_ce & sram_we`,
`snoop_addr` is the word being written, and `snoop_client` is the writer. The broadcast is
combinational, so it lands on the same rising edge that commits the write to the SRAM. A cache
holding that word invalidates it on that edge, and uses `snoop_client` to ignore its own writes.

## eTPU

An eTPU is a small tensor unit for inference. It is a matrix multiplier with a sequencer around
it. The first version is small enough to fit next to a bridge. The area and timing come from a
LibreLane run of one eTPU, and the rest of the spec is still a proposal.

The first version keeps the matrix unit and drops the rest:

```text
        bridge SRAM arbiter (one client port)
             |                       ^
      16-bit | rsp_data              | req_*: reads, and 16-bit result writes
             v                       |
   +--------------------------------------+
   |  sequencer (etpu_port)               |
   |  addresses, stream count             |
   +--------------------------------------+
             |                       ^
     op and  | 16-bit op_data        | 32-bit out_data
             v                       |
   +--------------------------------------+
   |  matrix unit (etpu)                  |
   |  2 x 2 INT8 MAC array,               |
   |  32-bit accumulators, ReLU           |
   +--------------------------------------+
```

The spec, with each number marked by where it came from:

| Item | Value | Basis |
| --- | --- | --- |
| Operands | signed INT8 weights and activations | proposal: INT8 is the smallest width that is still useful for inference |
| Accumulators | 32-bit | standard for INT8 multiply-accumulate; a proposal |
| Matrix unit | 2 × 2 MAC array, weight-stationary, 4 MACs per cycle | proposal |
| Activation | ReLU as a clamp on the accumulator output | proposal, no separate vector unit |
| Scalar unit | the sequencer, `rtl/etpu_port.sv`: addresses and a stream count | RTL, simulated, not hardened |
| Memory | none of its own. Reads and writes go through a bridge | owner: the SRAM is reachable only from the bridge next to it |
| Throughput | 4 MACs per cycle, 8 ops per cycle; 400 MOPS at 50 MHz | derived, optimistic: the bridge SRAM read is one 16-bit word, so operand bandwidth limits this |
| Area | 54,013 µm² each | measured, standard cells only, generic SDC, `etpu` without `etpu_port`. See [verification.md](verification.md#etpu-hardening) |

Each eTPU touches two bridges. eTPU 0 reaches the North and East bridges, eTPU 1 the North and
West, eTPU 2 the South and East, and eTPU 3 the South and West. Every bridge touches the CPU and
two eTPUs, so an eTPU can take its operands from either of its two bridges.

The eTPU has no SRAM of its own. `rtl/etpu_port.sv` is the operand port: one arbiter client that
reads operands from a bridge SRAM and drives the eTPU's `op` and `op_data`. It does not go through
the eFPGA fabric. Its ports are `start`, `base_addr`, `stream_addr`, `stream_count`, `result_addr`,
`busy` and `done`, plus the arbiter client signals and the eTPU signals. A job runs:

1. Read the two words at `base_addr` and `base_addr + 1`, and issue one `LOAD` for each.
2. Read `stream_count` words from `stream_addr` on, and issue one `STREAM` for each.
3. Issue two `READ`s and capture both 32-bit results, R0 and R1.
4. Write the four halves R0[15:0], R0[31:16], R1[15:0] and R1[31:16] to `result_addr` to
   `result_addr + 3`.

The port is not pipelined: one SRAM request is outstanding at a time, and each step waits for its
response. Without contention that is at best one `STREAM` every three cycles. A job starts on a
rising edge of `start` only while the port is idle, so a start held high runs one job and a start
while `busy` is ignored. `done` is a one-cycle pulse. All addresses wrap modulo 64.

`etpu_port`, `etpu` and `br_bridge` are not yet instantiated together in one top. Which of its two
bridges feeds each eTPU, and on which client slot, is still open.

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

These line widths follow the 4-, 8- and 32-bit CPU datapath widths. The implemented cache line
(`rtl/br_cache.sv`, below) is one 16-bit SRAM word. The bit counts in this table, and the storage
and area figures derived from them in this section and in [Area](#area), are based on the earlier
datapath-width assumption and are pending revision.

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
read. This is an open decision below. All of these figures use the datapath-width line sizes above.

`rtl/br_cache.sv` is the one cache block in RTL. It sits between one client and its arbiter slot,
with the same request and response handshake on both sides:

- Direct-mapped, write-through, no write-allocate. A write hit updates the line; a write miss
  leaves the cache unchanged.
- One 16-bit SRAM word per line. `LINES` is a power of two from 1 to 64. The index is the low
  address bits, and the tag is the full 6-bit word address.
- It invalidates a matching line on a snoop from another client and ignores snoops from its own
  `CLIENT_ID`. A refill whose response cycle coincides with another client's write to the same
  word is returned to the client but not stored.
- One request outstanding. A read hit responds one cycle after acceptance. A read miss or a write
  responds two cycles after acceptance when the arbiter grants it immediately.

It is standalone: it is not instantiated in `br_bridge` or in any CPU.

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
| One bridge fabric, with the SRAM macro's standard cells | 87,160 | measured: LibreLane on CMOS5L ([verification.md](verification.md#fabric-with-the-sram-macro)), before the arbiter was added |
| Four bridge fabrics | 348,640 | derived: 4 × 87,160. The fabric-only run gives 85,754, so this is slightly high |
| One eTPU | 54,013 | measured, LibreLane on CMOS5L ([verification.md](verification.md#etpu-hardening)) |
| Four eTPUs | 216,052 | derived: 4 × 54,013 |
| Cache hierarchy, flops only (1,232 bits) | 60,368 | derived: 1,232 × 49. Assumed sizes with datapath-width lines, pending revision, see [Cache hierarchy](#cache-hierarchy) |
| Cache hierarchy, with write-enable muxes | 82,544 | assumed: 1,232 × 67. Same datapath-width assumption, pending revision |

Four tiny CPUs give exactly the 32-bit register file: 4 × 8 registers × 8 bits is the same 256
bits as 8 × 32. So the registers do not widen. The cost is four copies of the decoder, program
counter and instruction memory.

Each bridge has 680 flops, 672 of them holding the configuration and 8 LUT output registers. The
bridge is hardened with the real SRAM macro. The run used the generic SDC, so the timing is not
final. That run predates the SRAM arbiter, and the bridge has not been re-hardened since, so the
bridge figures do not include the arbiter.

Totals for the whole grid, in µm²:

| Option | Four CPUs | Four bridge SRAMs | Four bridge fabrics | Four eTPUs | Total | Left at 60% | Left at 80% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Flop instruction memory | 589,868 | 60,960 | 348,640 | 216,052 | 1,215,520 | −490,618 | −248,984 |
| SRAM instruction memory | 450,124 | 60,960 | 348,640 | 216,052 | 1,075,776 | −350,874 | −109,240 |

With one eTPU the SRAM option leaves 52,799 µm² at 80%. Two eTPUs miss by 1,214 µm². The
flop option misses at both densities, even with one eTPU. These are derived sums, not a place and
route of the whole grid.

With the cache hierarchy (flops, assumed sizes, datapath-width lines pending revision) the SRAM
option totals 1,136,144 µm². That is 94.0%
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
| eTPU operand path | `etpu_port` reads operands through one arbiter client, not through the eFPGA fabric. Open: which of its two bridges feeds each eTPU, and whether one `STREAM` every three cycles is enough or the port needs pipelining. |
| Local eFPGA as an SRAM client | Client 3 is reserved for the local eFPGA, but its 8-bit `ext_in` and `ext_out` cannot carry a 16-bit request. Until that is decided, client 3 is an external bridge port. |
| Where the bridges get pins | `pins_in` and `pins_out` run along the U. A bridge needs one of those buses. |
| Flag return timing | C and Z go forward and back in one EX cycle. The length of that path is not measured yet. |
| Final clock | 50 MHz is the working target. The real number comes from the worst post-route path, and the bridge run has no real SDC yet. |
| Full 8 × 4 tile budget or a subset | Sets the usable area. The competition fixes 8 × 4, so this is a question of how much of it the grid uses. |
| Cache sizes, and SRAM or flops for them | The sizes are assumed, and the 1,232 bits use datapath-width lines while `br_cache` stores one 16-bit SRAM word per line. The sizes need revising for that. A 64 × 16 macro holds 1,024 bits, so most of the 1,232 bits could be one macro. That saves about 35,000 µm² (same datapath-width assumption), but adds a registered read to every hit. |
| Cache coherence | Invalidation is implemented: the arbiter broadcasts every accepted write, and `br_cache` drops a matching line on another client's write. Open: where the caches sit, since `br_cache` is not instantiated anywhere, and how a snoop reaches more than one cache level. |
| Cache tag placement | L1 replicates its 160 tag bits in each slice. Keeping the tags in one place per CPU saves that area, but every L1 lookup then needs the tag holder. |

## Next steps

1. Decide the area question: instruction memory, density, bridge size and eTPU count. The table
   above says the current plan does not fit at 60%.
2. Re-harden `br_bridge` with the arbiter, and update the bridge area and timing.
3. Instantiate `etpu_port`, `etpu` and `br_bridge` in one top, and choose which bridge feeds each
   eTPU.
4. Decide how the local eFPGA reaches arbiter client 3.
5. Revise the cache sizes for a 16-bit line, and decide where `br_cache` instances sit.
6. Decide whether the four tiny CPUs each carry a full program memory, or share one fetch block.
7. Harden the grid and set the clock from the worst post-route path.
8. Change the RTL to a 32-bit grid only after the steps above.

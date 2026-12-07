# Proposed architecture: 32-bit cascadable fabric

This is a proposal. Nothing here is in `tiny_tapeout/`, which still holds the submitted core.
One eTPU (`rtl/etpu.sv`) and the bridge (`rtl/br_bridge.sv`) were hardened with LibreLane 3.1.0.dev4
and PDK `89d42ee6` (historical runs). Those runs predate the eFPGA serial client, the SRAM arbiter
and the CPU cache. Attempts on the current pins (LibreLane 3.1.0.dev8, PDK `e73adb40`) did not produce
a usable result. The bridge cache (`rtl/br_cache.sv`) is instantiated in `br_bridge` on arbiter client
0 (the CPU), and the eFPGA client is on client 3. The eTPU operand port (`rtl/etpu_port.sv`) is
standalone RTL. The grid is not in RTL yet. Area and tile figures in this file predate the eFPGA
client unless marked otherwise.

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
- **Bridges.** Each bridge is an eFPGA plus a 64 × 16 SRAM, with a small cache on the CPU's SRAM
  client. See [Bridge block](#bridge-block).
- **eTPUs.** Four small tensor units for inference, one per corner. See [eTPU](#etpu).
- **Cascading.** Several of these chained together, in the spirit of the LIP6 TSAR project.
- **Clock.** 50 MHz is the working target, a 20 ns period in
  [config.json](../tiny_tapeout/src/config.json) and `clock_hz` in
  [info.yaml](../tiny_tapeout/info.yaml). It is optimistic. The final number comes from the worst
  path after place and route, and the flow has to be rerun when it changes.

The bridges are internal. The Tiny Tapeout template fixes the pin map, so they cannot have pins
of their own.

## Bridge block

A bridge is an eFPGA fabric, a four-client SRAM arbiter, a cache on the CPU client and a 64 × 16
SRAM macro, wrapped in `rtl/br_bridge.sv`. The arbiter (instance `arbiter`, `rtl/br_sram_arbiter.sv`)
sits in front of the macro (instance `sram`, `rtl/br_sram_macro.sv`) and is the only way to reach
it. Client 0 reaches the arbiter through the cache (instance `g_cpu_cache.cpu_cache`,
`rtl/br_cache.sv`); clients 1 and 2 connect to it directly. Client 3 is the fabric, through the
serial adapter `rtl/br_efpga_client.sv` (instance `efpga_client`); see
[Local SRAM arbitration](#local-sram-arbitration).

```text
+-----------------------------------------------------------------------+
|  bridge (br_bridge)                                                   |
|                                                                       |
|                         +--------------------+                        |
|               client 0  |  CPU cache         |  slot 0                |
|             ----------->|  (br_cache)        |-------+                |
|                         |  2 lines x 16 bits |       |                |
|                         +--------------------+       v                |
|  +--------------------+   +--------------------+   +---------------+  |
|  |  eFPGA             |   |  arbiter           |   |  SRAM 64 x 16 |  |
|  |  (br_efpga)        |   |  (br_sram_arbiter) |-->|  (br_sram_    |  |
|  |                    |   |                    |<--|   macro)      |  |
|  |  8 LUT4 + flops    |   |  4 clients         |   |               |  |
|  |  switch matrix     |   |  round robin       |   |  one port     |  |
|  |  scan config       |   |  write snoop       |   |               |  |
|  +--------------------+   +--------------------+   +---------------+  |
|    | bit_in     ^ busy      ^ slot 3     ^ clients 1 and 2            |
|    | shift, go  | rsp_bit   |                                         |
|    v            |           |                                         |
|  +--------------------+     |                                         |
|  |  eFPGA client      |-----+                                         |
|  |  (br_efpga_client) |                                               |
|  |  23-bit command    |                                               |
|  |  16-bit response   |                                               |
|  +--------------------+                                               |
+-----------------------------------------------------------------------+
   ^ ext_in[7:0]  ^ ext_out[7:0]  ^ cfg_*   ^ req_*, rsp_*   ^ snoop_*
   (eFPGA)        (eFPGA)         (eFPGA)   (cache, arbiter) (arbiter)
```

Ports of the bridge:

| Port | Width | Goes to | Meaning |
| --- | ---: | --- | --- |
| `ext_in` | 8 | eFPGA | external inputs, bus lines 1 to 8 |
| `ext_out` | 8 | eFPGA | external outputs, from the switch matrix |
| `cfg_shift`, `cfg_in`, `cfg_update` | 1 each | eFPGA | scan-load the configuration |
| `req_valid`, `req_write` | 3 × 1 | arbiter | per client 0 to 2: request, and write rather than read |
| `req_addr` | 3 × 6 | arbiter | per client 0 to 2: word address, 0 to 63 |
| `req_wdata` | 3 × 16 | arbiter | per client 0 to 2: write data |
| `req_ready` | 3 | cache, arbiter | combinational. Bits 2 and 1: the arbiter's grant. Bit 0: the cache is idle and not yielding |
| `rsp_valid` | 4 | cache, arbiter | one-hot response tag. One cycle after acceptance, or two for a client 0 miss or write granted at once. Bit 3 tags the eFPGA client's responses, for observation |
| `rsp_data` | 16 | cache, arbiter | shared by all clients: the cache's hit data, or the macro's registered read data |
| `snoop_valid` | 1 | arbiter | an accepted write drives the SRAM this cycle |
| `snoop_addr` | 6 | arbiter | the word being written |
| `snoop_client` | 2 | arbiter | the writer |
| `clk`, `rst_n` | 1 each | all | clock and reset |

The raw `sram_*` ports of the earlier bridge are now internal wires between the arbiter and the
macro. Adding the cache did not change the port list. Wiring the eFPGA to client 3 removed index 3
from the `req_*` ports, which are now 3 wide; `rsp_valid` keeps all four tags. The eFPGA pins
(`ext_*`, `cfg_*`) keep their widths, but the configuration chain is longer (below).

`br_bridge` has a parameter `CPU_CACHE_LINES`, the number of cache lines on client 0. The default
is 2; see [Cache hierarchy](#cache-hierarchy) for the choice. It must be 0 or a power of two up to
64. With 0 there is no cache, and client 0 connects to the arbiter directly as before.

The bridge has no pins of its own. Its `ext_in` and `ext_out` have to be connected to one of the
buses along the U, which is an open decision below.

### Local SRAM arbitration

Each bridge's SRAM is local to that bridge. The CPU and its two neighboring eTPUs request accesses
through the arbiter in `rtl/br_sram_arbiter.sv`, which `br_bridge` instantiates in front of the
macro. The SRAM macro itself remains reachable only through the bridge.

The arbiter has four clients. Client 0 is the CPU. Clients 1 and 2 are external bridge ports, which
the design plans for the two neighboring eTPUs; the RTL does not yet connect them to an eTPU (see
[Open decisions](#open-decisions)). Client 3 is the local eFPGA (see
[eFPGA on client 3](#efpga-on-client-3)). A request carries a read/write bit, a 6-bit word
address, and 16-bit write data. On each rising edge, a request is accepted when its `req_valid`
and one-hot `req_ready` bits are both high. Round-robin selection starts at client 0 after reset
and advances after every accepted request. With all four clients continuously requesting, each
gets one SRAM access every four cycles. There is no request queue and no response backpressure.

The selected request drives the single SRAM port. One cycle later, `rsp_valid` identifies the
requesting client and `rsp_data` carries the SRAM's registered data. Responses may be returned on
consecutive cycles, with one-hot tags tracking the corresponding accepted requests. Reset is
active-low and synchronous. This is a point-to-point SRAM interface, not an eFPGA crossbar: the
fabric's `ext_in`/`ext_out` pins do not carry memory traffic.

For cache coherence the arbiter broadcasts every accepted write. `snoop_valid` is `sram_ce & sram_we`,
`snoop_addr` is the word being written, and `snoop_client` is the writer. The broadcast is
combinational, so it lands on the same rising edge that commits the write to the SRAM. A cache
holding that word invalidates it on that edge, and uses `snoop_client` to ignore its own writes.

The cache on client 0 changes two rules for that client:

- `req_ready[0]` is the cache's: high whenever the cache is idle, whether or not the arbiter would
  grant slot 0. The cache requests slot 0 itself on a miss or a write, the cycle after accepting.
- `rsp_data` is one bus. A read hit responds the cycle after acceptance without using the SRAM, so
  it would collide with a response to client 1, 2 or 3 granted on the same edge. The bridge does not
  know whether a read hits, so in the cycle the cache accepts a client 0 read, clients 1 to 3 are
  not granted. If any of them is requesting in the next cycle, client 0 is held for that cycle, so
  a stream of client 0 reads cannot starve them. Writes are not gated.

The cost is that a client 0 read miss leaves the SRAM idle for its acceptance cycle, and a stream of
client 0 reads can take every other SRAM cycle when the other clients are busy.

### eFPGA on client 3

Fabric outputs are single bits, so the fabric reaches the arbiter through a serial adapter,
`br_efpga_client`. `br_efpga` has internal inputs and outputs beside its pins, routed by the same
switch matrix; in the bridge there are two and three of them:

| Fabric signal | Bus line or select field | Adapter signal |
| --- | --- | --- |
| `int_out[0]` | select at `8*37 + 8*5` | `bit_in`, the command bit |
| `int_out[1]` | select at `8*37 + 9*5` | `shift` |
| `int_out[2]` | select at `8*37 + 10*5` | `go` |
| `int_in[0]` | bus line 17 | `busy` |
| `int_in[1]` | bus line 18 | `rsp_bit` |

- A command is 23 bits, `{write, addr[5:0], wdata[15:0]}`, shifted in first bit (`write`) first,
  one bit on each rising edge with `shift` high while the adapter is idle.
- A rising `go` (high on this edge, low on the previous one) starts the request. The adapter then
  holds `busy` high and requests client 3 with the shifted command until the arbiter grants it,
  and drops `busy` when it has latched the 16-bit response. Shifts and `go` edges are ignored
  while `busy`; a later `go` without new shifts repeats the command.
- The response is shifted out MSB first on `rsp_bit` by the next command's shifts: `rsp_bit`
  shows bit 15 before the first shift, so the first 16 shifts read out the whole response. A
  write's response is the macro's data during the write cycle, as for every client.
- `busy` and `rsp_bit` are registers, so the loop through the fabric is never combinational.

An uncontended access therefore takes at least 25 cycles: 23 shifts, with `go` rising together
with the last bit, then the grant edge and the response edge. Contention adds one cycle per
cycle the arbiter holds the request, as for any client. `rsp_valid[3]` and `snoop_client = 3`
show the adapter's traffic on the bridge ports.

The internal ports widen the fabric's configuration. The bus has 19 lines (zero, 8 inputs, 8
LUTs, 2 internal inputs), so every select is 5 bits and each LUT takes 16 + 4 × 5 + 1 = 37 bits.
The 8 external and 3 internal outputs take 5 bits each, after the LUTs: `CFG_BITS` = 8 × 37 +
11 × 5 = 351, up from 336. The layout is in the header of `rtl/br_efpga.sv`.

## eTPU

An eTPU is a small tensor unit for inference. It is a matrix multiplier with a sequencer around
it. The first version is small enough to fit next to a bridge. The area and timing come from a
LibreLane 3.1.0.dev4 run of one eTPU (PDK `89d42ee6`, historical), and the rest of the spec is still a proposal.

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
| Area | 54,013 µm² each | measured in the historical LibreLane 3.1.0.dev4 run (PDK `89d42ee6`), standard cells only, generic SDC, `etpu` without `etpu_port`. See [verification.md](verification.md#etpu-hardening) |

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
sides face the N, W and S bridges. The space between the CPUs is free for bridge wiring.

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

The grid plan ripples the carry through eight nibble slices in one EX cycle, and the zero reduction and
flag return follow in the same cycle. The current core (`SLICES = 2`) ripples through two. This combined path
decides whether the clock target holds, so it is the first timing number to measure.

## Cache hierarchy

The bridge SRAMs are the only data memory, so a cache holds 16-bit words read from them.
Instruction memory is not cached: each tiny CPU already holds its program locally.

One cache level is implemented: one `br_cache` per bridge, on arbiter client 0 (the CPU), inside
`br_bridge`. Every line holds one 16-bit SRAM word.

| Level | Status | Instances | Where | Lines | Line | Bits per instance | Total bits |
| --- | --- | ---: | --- | ---: | --- | ---: | ---: |
| Bridge cache | RTL, `br_cache` in `br_bridge` | 1 in RTL, 4 in the grid plan | client 0 of each bridge | 2 | one 16-bit word | 46 | 184 |

A line is 23 bits: 16 data, a 6-bit tag and a valid bit. The bits per instance count the lines
only. The cache also holds 42 bits of fixed state in the RTL: the control state, the address and
write data of the request it is serving, and the registered hit response. The Flops column in the
area table below is Yosys's count. It includes flops that synthesis adds (for example, FSM recoding),
so it is 2 to 8 above the line bits plus 42.

```text
CPU --> bridge cache (client 0) --> bridge arbiter --> SRAM 64 x 16
```

The earlier proposal sized three levels (L1 per 4-bit slice, L2 per tiny CPU, L3 for the 32-bit
CPU) with lines as wide as those datapaths, 1,232 bits in total. It is withdrawn as a size basis,
because the implemented line is one 16-bit SRAM word. The L1, L2 and L3 levels are proposal only: none is in the RTL or sized. If one is
added, it would be a `br_cache`-like block with 16-bit lines. Its tag would be 2 bits wider to name
the bridge, and its cost would follow the per-line figure below. A level inside the bit-sliced
datapath would also need every slice to agree on a hit. That hit signal crosses the U the same way
the carry does, so it would add to the flag-return path in [Grid routing](#grid-routing).

`rtl/br_cache.sv` sits between one client and its arbiter slot, with the same request and response
handshake on both sides:

- Direct-mapped, write-through, no write-allocate. A write hit updates the line; a write miss
  leaves the cache unchanged.
- One 16-bit SRAM word per line. `LINES` is a power of two from 1 to 64. The index is the low
  address bits, and the tag is the full 6-bit word address.
- It invalidates a matching line on a snoop from another client and ignores snoops from its own
  `CLIENT_ID`. A refill whose response cycle coincides with another client's write to the same
  word is returned to the client but not stored.
- One request outstanding. A read hit responds one cycle after acceptance. A read miss or a write
  responds two cycles after acceptance when the arbiter grants it immediately.

In `br_bridge` the cache gets the arbiter's snoop with `CLIENT_ID` 0. The bridge also gates the
other clients for one cycle around a client 0 read; see
[Local SRAM arbitration](#local-sram-arbitration).

The cache cannot raise the bridge's SRAM throughput, because every client shares one response bus.
It gives client 0 two things: a one-cycle read hit whatever the other clients are doing, and no SRAM
access on a hit. An uncached client 0 access can wait up to three more cycles under round robin.

Area per `LINES`, in µm². These are Yosys estimates, not post-route figures. Each comes from
`synth -flatten`, then `dfflibmap` and `abc` with the CMOS5L typical liberty
(`sg13cmos5l_stdcell_typ_1p20V_25C.lib`), then `stat -liberty`. That is cell area before placement:
no buffering, clock tree, fill or routing. The "in the bridge" column is `br_bridge` with the
cache minus `br_bridge` with `CPU_CACHE_LINES = 0` (62,175 µm² by the same method, macro
excluded). It includes the bridge's response gating. The raw reports are in the untracked scratch directory
`target/tmp/cache_area/`.

| `LINES` | Line bits | Flops | `br_cache` alone | Relative to the 64 × 16 macro | Increase in the bridge |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 23 | 67 | 6,304 | 0.41 | 7,476 |
| 2 | 46 | 91 | 8,509 | 0.56 | 9,842 |
| 4 | 92 | 138 | 12,583 | 0.83 | 14,278 |
| 8 | 184 | 231 | 21,948 | 1.44 | 22,726 |
| 16 | 368 | 416 | 36,463 | 2.39 | not run |
| 32 | 736 | 785 | 73,244 | 4.81 | not run |
| 64 | 1,472 | 1,522 | 132,610 | 8.70 | not run |

The macro is 15,240 µm² for all 64 words. About 4,100 µm² of the cache is fixed: the control
and the request and response registers. Each line adds roughly 1,800 to 2,400 µm², about half of
it the line's 23 flops (`sg13cmos5l_dfrbpq_1`, 49 µm²). The tag is the full 6-bit address, so the
index bits are stored redundantly; a tag without them would save one flop per index bit per line.

The bridge uses 2 lines:

- A cache in front of a 64-word SRAM should cost a fraction of that SRAM. With 2 lines it costs
  0.56 of the macro. With 4 lines it costs 0.83, and from 8 lines up it costs more than the macro.
- One line holds a single word, so any two words the CPU alternates between evict each other. Two
  lines hold one even and one odd word, at 2,366 µm² more per bridge than one line.
- At grid level, four bridge caches of 2 lines take 39,368 µm². The SRAM instruction memory
  option with one eTPU then still fits at 80% density. With 4 lines it would miss by 4,313 µm².
  See [Area](#area).
- There are no hit-rate measurements. The ISA has no data memory yet ([isa.md](isa.md)), so no
  program reads a bridge SRAM. The size should be revisited once there is CPU load traffic to
  measure.

`br_cache`'s own default stays at 4 lines, which is what `tb/tb_br_cache.sv` tests. The bridge
overrides it. The bridge testbench needs at least 2 lines.

## Area

Figures are in µm². "Measured" means it came out of the flow. "Yosys estimate" means standard-cell
area after Yosys synthesis and mapping to the CMOS5L typical liberty, before placement and routing.
"Derived" means arithmetic on measured, estimated or sourced numbers. "Assumed" means a guess to be
replaced.

| Item | Estimate | Basis |
| --- | ---: | --- |
| Usable area at 60% density | 724,902 | derived: 0.60 × 1,208,170 (core) |
| Usable area at 80% density | 966,536 | derived: 0.80 × 1,208,170 |
| One tiny CPU, standard cells | 147,467 | measured, 30 November 2026 run (LibreLane 3.1.0.dev4, historical) |
| Instruction memory flops in one CPU (64 × 16) | about 50,176 | derived: 1,024 × 49 µm² (mapped average) |
| Instruction memory SRAM in one CPU (64 × 16) | 15,240 | from the CMOS5L PDK LEF, checked against the pinned `e73adb40` LEF (236.8 × 64.36 µm) and snapshot `89d42ee6` ([verification.md](verification.md#sram)) |
| One tiny CPU, SRAM instruction memory | about 112,531 | derived: 147,467 − 50,176 + 15,240. Upper bound, since the read mux stays |
| Four tiny CPUs, flop instruction memory | 589,868 | derived: 4 × 147,467. Upper bound, since nothing is shared |
| Four tiny CPUs, SRAM instruction memory | 450,124 | derived: 4 × 112,531 |
| Four bridge SRAMs (64 × 16) | 60,960 | derived: 4 × 15,240, same datasheet |
| One bridge fabric, with the SRAM macro's standard cells | 87,160 | measured: LibreLane 3.1.0.dev4 on CMOS5L, PDK `89d42ee6` ([verification.md](verification.md#fabric-with-the-sram-macro)), before the eFPGA client and the arbiter were added |
| Four bridge fabrics | 348,640 | derived: 4 × 87,160. The fabric-only run gives 85,754, so this is slightly high |
| One eTPU | 54,013 | measured, LibreLane 3.1.0.dev4 on CMOS5L, PDK `89d42ee6` ([verification.md](verification.md#etpu-hardening)), historical |
| Four eTPUs | 216,052 | derived: 4 × 54,013 |
| One bridge cache, `br_cache` with 2 lines | 8,509 | Yosys estimate, CMOS5L typical liberty, not post-route. See [Cache hierarchy](#cache-hierarchy) |
| One bridge cache in `br_bridge`, with the response gating | 9,842 | Yosys estimate: `br_bridge` with 2 cache lines minus `br_bridge` without the cache, same method |
| Four bridge caches | 39,368 | derived: 4 × 9,842 |

Four tiny CPUs give exactly the 32-bit register file: 4 × 8 registers × 8 bits is the same 256
bits as 8 × 32. So the registers do not widen. The cost is four copies of the decoder, program
counter and instruction memory.

The historical fabric run had 680 flops, 672 of them holding the configuration and 8 LUT output registers. At 351 configuration bits the configuration flops would be about 710 (672 × 351 / 336 + 8, derived, not re-run). The
bridge is hardened with the real SRAM macro. The run used the generic SDC, so the timing is not
final. That run predates the SRAM arbiter and the cache, and the bridge has not been re-hardened
since, so the bridge figures do not include the arbiter. The cache is counted separately, as the
four bridge caches above.

Totals for the whole grid, in µm²:

| Option | Four CPUs | Four bridge SRAMs | Four bridge fabrics | Four eTPUs | Total | Left at 60% | Left at 80% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Flop instruction memory | 589,868 | 60,960 | 348,640 | 216,052 | 1,215,520 | −490,618 | −248,984 |
| SRAM instruction memory | 450,124 | 60,960 | 348,640 | 216,052 | 1,075,776 | −350,874 | −109,240 |

With one eTPU the SRAM option leaves 52,799 µm² at 80%. Two eTPUs miss by 1,214 µm². The
flop option misses at both densities, even with one eTPU. These are derived sums, not a place and
route of the whole grid.

Adding the four bridge caches (39,368 µm², Yosys estimate, not post-route), the SRAM option totals
1,115,144 µm². That is 92.3% of the 1,208,170 µm² core, leaving −390,242 µm² at 60% and
−148,608 µm² at 80% density. The flop option totals 1,254,888 µm², leaving −529,986 µm² at 60%
and −288,352 µm² at 80%. With the caches and one eTPU, the SRAM option leaves 13,431 µm² at 80%,
and two eTPUs miss by 40,582 µm². With 4-line caches (4 × 14,278 = 57,112 µm²) the one-eTPU
configuration would miss by 4,313 µm².

Reading the table: the grid does not fit at 60% density under either option. At 80% it fits only
with the SRAM option and at most one eTPU. The eTPU and fabric figures come from historical runs (LibreLane 3.1.0.dev4, PDK `89d42ee6`),
so this limit is measured, but not re-run on the current pins.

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
| How many eTPUs | Four measured eTPUs take 216,052 µm². One fits at 80% with the SRAM option, two miss by 1,214 µm². With the four bridge caches, one leaves 13,431 µm² and two miss by 40,582 µm². |
| eTPU timing path | The worst path runs from `op_data` through the multiply and the accumulate, in one cycle, into `acc`. In the historical dev4 run it arrives at 15.6 ns in the slow corner, 4 ns of which is the generic input delay. An input register would split it, at the cost of one cycle of latency in the RTL and the Rust model. |
| eTPU operand path | `etpu_port` reads operands through one arbiter client, not through the eFPGA fabric. Open: which of its two bridges feeds each eTPU, and whether one `STREAM` every three cycles is enough or the port needs pipelining. |
| Local eFPGA as an SRAM client | Resolved: the fabric drives client 3 through the serial adapter `br_efpga_client`, at least 25 cycles per access. Open: whether that is fast enough for real fabric programs, or a wider parallel port is worth its routing and configuration bits. |
| Where the bridges get pins | `pins_in` and `pins_out` run along the U. A bridge needs one of those buses. |
| Flag return timing | C and Z go forward and back in one EX cycle. The length of that path is not measured yet. |
| Final clock | 50 MHz is the working target. The real number comes from the worst post-route path, and the recorded bridge run used the generic SDC. |
| Full 8 × 4 tile budget or a subset | Sets the usable area. The competition fixes 8 × 4, so this is a question of how much of it the grid uses. |
| Cache size | Each bridge caches client 0 with 2 lines of one 16-bit word, 9,842 µm² per bridge (Yosys estimate). 4 lines cost 14,278 µm² and push the one-eTPU SRAM option past 80%. 8 lines cost more than the 64 × 16 macro they cache. There is no hit-rate data, because the ISA has no data memory yet. A cache built from a second macro would make every hit wait for a registered read, which removes the one-cycle hit, the main thing the cache gives. |
| Cache levels on the CPU side | Only the bridge cache exists. A level per tiny CPU, or one for the 32-bit CPU, would use 16-bit lines with 2 more tag bits to name the bridge. It would cost about 2,100 µm² per line plus about 4,100 µm² fixed, and each level needs its own snoop path. |
| Cache coherence | Invalidation is implemented and wired in `br_bridge`: the arbiter broadcasts every accepted write, and the client 0 cache drops a matching line on another client's write. Open: how a snoop reaches a cache that is not next to the bridge, if CPU-side levels are added. |
| Cache response gating | `rsp_data` is shared, so the bridge holds clients 1 to 3 for the cycle a client 0 read is accepted, hit or miss. A miss therefore wastes one SRAM cycle. A hit signal from `br_cache` would let the bridge gate only on hits, at the cost of a combinational path from the tag compare to the arbiter. |

## Next steps

1. Decide the area question: instruction memory, density, bridge size and eTPU count. The table
   above says the current plan does not fit at 60%.
2. Re-harden `br_bridge` with the arbiter and the cache, and update the bridge area and timing.
   The cache figures here are Yosys estimates until then.
3. Instantiate `etpu_port`, `etpu` and `br_bridge` in one top, and choose which bridge feeds each
   eTPU.
4. Write a real fabric program that uses the eFPGA's serial SRAM client on arbiter client 3, and
   decide from it whether the serial command is fast enough.
5. Measure cache hit rates once the CPU can read the bridge SRAM, revisit `CPU_CACHE_LINES`, and
   decide whether any CPU-side cache level is worth its area.
6. Decide whether the four tiny CPUs each carry a full program memory, or share one fetch block.
7. Harden the grid and set the clock from the worst post-route path.
8. Change the RTL to a 32-bit grid only after the steps above.

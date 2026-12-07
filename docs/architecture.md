# Proposed architecture: 32-bit cascadable fabric

This is a proposal. Nothing here is in `tiny_tapeout/`, which still holds the submitted core.
The bridge (`rtl/br_bridge.sv`) was re-hardened on the current pins (LibreLane 3.1.0.dev8, PDK
`e73adb40`, run `br_bridge_A7`) with the eFPGA serial client, the SRAM arbiter and the CPU cache, and
is clean at signoff ([verification.md](verification.md#fabric-with-the-sram-macro)). The bridge cache
(`rtl/br_cache.sv`) is on arbiter client 0 (the CPU), and the eFPGA client is on client 3. One eTPU
(`rtl/etpu.sv`) was hardened with LibreLane 3.1.0.dev4 and PDK `89d42ee6` (historical run).
`rtl/br_etpu_tile.sv` puts one bridge together with two eTPUs and their operand ports
(`rtl/etpu_port.sv`), and `rtl/pe_cache_hier.sv` is the grid's L1/L2/L3 data cache hierarchy. Both
are RTL with simulation only: not hardened, not in the Tiny Tapeout submission, and the hierarchy is
not connected to the CPU core. The 32-bit grid is not in RTL yet.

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

The arbiter has four clients. Client 0 is the CPU. Clients 1 and 2 are external bridge ports, for
the two neighboring eTPUs. `br_bridge` exposes them as ports; `br_etpu_tile` connects an eTPU to
each (see [eTPU](#etpu)). Client 3 is the local eFPGA (see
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

`rtl/br_etpu_tile.sv` instantiates them together: one `br_bridge` (instance `bridge`) and, for each
`i` in 0 to 1, an `etpu_port` and an `etpu` (`g_etpu[i]`) on arbiter client `i + 1`.

| Arbiter client | In `br_etpu_tile` |
| ---: | --- |
| 0 | the CPU port, through the bridge cache |
| 1 | `g_etpu[0]`: `etpu_port` and `etpu` |
| 2 | `g_etpu[1]`: `etpu_port` and `etpu` |
| 3 | the bridge's eFPGA, through `br_efpga_client` |

The parameters `N_EXT`, `N_LUT`, `N_OUT` and `CPU_CACHE_LINES` pass through to the bridge. The
ports are the bridge's eFPGA pins, the CPU's client 0 signals, `snoop_*`, and per eTPU
`etpu_start`, `etpu_busy`, `etpu_done`, `etpu_base_addr`, `etpu_stream_addr`, `etpu_stream_count`
and `etpu_result_addr` (`[1:0]`, addresses and count `[1:0][5:0]`). `etpu_port` is unchanged: the
cycle the bridge cache accepts a CPU read, the bridge withholds the grant from clients 1 to 3, and
the port sees that as an ordinary stall. An eTPU result write shows on `snoop_*` as client 1 or 2
and invalidates a matching line in the bridge cache.

In the grid, 4 bridges × 2 slots match 4 eTPUs × 2 ports: each eTPU would have one port on each of
its two bridges. A single `etpu` fed by two `etpu_port`s on two bridges, with the selection between
them, is not implemented. The tile instantiates one `etpu` per port, so four tiles would hold 8
eTPUs, not 4.

Area of the tile, in µm², Yosys estimates by the method in [Cache hierarchy](#cache-hierarchy),
macro excluded:

| Block | Area | Flops |
| --- | ---: | ---: |
| `br_etpu_tile`, flattened | 166,555 | 1,393 |
| `br_bridge`, 2-line cache | 79,099 | |
| `etpu` | 31,551 | |
| `etpu_port` | 12,645 | |

The parts add up to 167,491 µm² (one bridge, two of each eTPU block); the flattened tile is a little
smaller. The `etpu` figure is cell area before placement, so it is not comparable with the 54,013 µm² from
place and route above. The tile is not hardened and is not in the Tiny Tapeout submission.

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

## Tiny CPU as two 4-bit CPUs

A tiny CPU is two 4-bit CPUs side by side. The low nibble holds bits 3:0 and the high nibble holds
bits 7:4. They are joined by one nibble link at the bit 3/4 boundary, the same kind of link as L1 to
L3 but inside one tiny CPU. The 32-bit CPU is eight 4-bit CPUs, in four pairs.

In `rtl/protocol_emulator.sv` with `SLICES = 2`, the split exists only in the datapath. There is one
decoder, one program counter, one instruction memory and one set of pipeline latches. Two
`pe_alu_slice` instances (`g_slice`) form the ALU, joined by the `carry` vector. The registers and Q
are `W = 4 * SLICES` bits wide. There is no separate 4-bit CPU module yet.

```text
+-------------------------------------------------------+
|  tiny CPU: shared control                             |
|  decoder, PC, pipeline, DLY, instruction memory,      |
|  pins_in, pins_out (OUT drives pins from CPU 0)       |
+------------------------+------------------------------+
|  4-bit CPU, low nibble |  4-bit CPU, high nibble      |
|  bits 3:0              |  bits 7:4                    |
|  8 x 4-bit registers, Q, operand muxes, 4-bit ALU     |
+------------------------+------------------------------+
                  nibble link (bit 3/4)
```

Each nibble holds its own part of the datapath, so none of it crosses the link:

| Part | Per nibble | Source in `rtl/protocol_emulator.sv` |
| --- | --- | --- |
| Register file | 8 × 4 bits | `regs`, `rf_wb` |
| Q | 4 bits | `q` |
| Operand muxes and forwarding | 4 bits | `alu_r`, `alu_s`, `op_a`, `op_b`, `op_c` |
| ALU | `pe_alu_slice` | `g_slice` |
| Write-back | 4 bits | `wb_val`, `memwb_val` |
| `IN` and `LDI` data | 4 bits of `pins_in` or `ldi_imm` | `wb_val = W'(pins_in)`, `W'(ldi_imm)` |

The ALU slice is checked exhaustively: `spade/test/tb_alu.sv` compares the Spade and SystemVerilog
versions over all 4096 input combinations.

The nibble link has 8 wires, the same count as an L1 to L3 link:

| Wires | Direction | What crosses |
| --- | --- | --- |
| 1 | low to high | carry: `carry[k+1]` from the low nibble into `cin` of the high nibble |
| 2 | low to high | bit 3 of the low nibble's `alu_f` and `q`, shifted into bit 0 of the high nibble (`<< 1`) |
| 2 | high to low | bit 0 of the high nibble's `alu_f` and `q`, shifted into bit 3 of the low nibble (`>> 1`) |
| 1 | low to high | zero so far: the low nibble's `alu_f == 0`, ANDed with the high nibble |
| 2 | high to low | C (carry out of the high nibble) and Z (zero over the whole result) |

The low nibble's carry-in comes from control (`alu_cin`), not from the link. The high nibble's carry-out
is the C flag, and the flags return to the low nibble so every nibble takes the same branch.

Two timing points follow from the code. The carry, the zero chain and the downward shift bits are all
in the same EX cycle. The downward shift bits come from the high nibble's `alu_f`, which depends on the
carry from the low nibble, so they arrive as late as the carry. The grid carries the same chain through
eight nibbles, which is why the grid routing section calls it the first timing number to measure.

Two things do not fit the nibble picture yet:

- `OUT` drives the 8 bits of `pins_out`, and the placement rule puts those pins on tiny CPU 0. The high
  nibble's bits 7:4 therefore need 4 more wires to the pin driver, which the link table does not list.
  Either the link carries them, or the high nibble drives `pins_out[7:4]` directly. This is open.
- Control is shared, so a 4-bit CPU here is a datapath, not a CPU that runs a program alone. To use
  the 4-bit CPU as a self-contained cascadable block, each nibble needs its own decoder, program
  counter and instruction memory. That means eight program memories instead of four, which is about
  200,704 µm² of extra flop memory (derived: 4 × 50,176, before decoders). This is an open decision.

## Cache hierarchy

The bridge SRAMs are the only data memory, so every cache level holds data read from them.
Instruction memory is not cached: each tiny CPU already holds its program locally.

Two parts are in RTL. The bridge cache, one `br_cache` per bridge on arbiter client 0 (the CPU)
inside `br_bridge`, is in the hardened bridge. The grid hierarchy, `rtl/pe_cache_hier.sv`, puts
three more levels between the 32-bit CPU and client 0 of the four bridges. It is simulated against
four real bridges, but it is not connected to the CPU core and is not in the Tiny Tapeout
submission (see [Limitations](#limitations-of-the-hierarchy)).

| Level | Module | Instances | Line | Default lines | Bits per line | Line bits in total |
| --- | --- | ---: | --- | ---: | ---: | ---: |
| L1 | `pe_cache`, `DATA_W = 4` | 8, one per 4-bit slice | the slice's nibble of a 32-bit word | 1 | 12 | 96 |
| L2 | `pe_cache`, `DATA_W = 8` | 4, one per tiny CPU | the CPU's byte of a 32-bit word | 2 | 15 | 120 |
| L3 | `pe_cache`, `DATA_W = 32` | 1 | one 32-bit word | 4 | 38 | 152 |
| Bridge cache | `br_cache` in `br_bridge` | 1 per bridge, 4 in the grid | one 16-bit SRAM word | 2 | 23 | 184 |

Bits per line are data, tag and a valid bit. The L1 to L3 tag is 7 address bits minus the index
bits; the bridge cache tag is the full 6-bit word address.

```text
CPU (32 bits) --> 8 x L1 (4 bits) --> 4 x L2 (8 bits) --> L3 (32 bits) --> pe_cache_bridge
  --> bridge cache (client 0 of bridge addr[6:5]) --> bridge arbiter --> SRAM 64 x 16
```

### Bridge cache

A line is 23 bits: 16 data, a 6-bit tag and a valid bit. The cache also holds 42 bits of fixed
state in the RTL: the control state, the address and write data of the request it is serving, and
the registered hit response. The Flops column in the area table below is Yosys's count. It includes
flops that synthesis adds (for example, FSM recoding), so it is 2 to 8 above the line bits plus 42.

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
no buffering, clock tree, fill or routing. The macro is read as a blackbox from the lint stub
`scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv`, so it is excluded. The "in the bridge" column is
`br_bridge` with the cache minus `br_bridge` with `CPU_CACHE_LINES = 0` (69,454 µm², 757 flops),
both set with `chparam` and read from the six bridge files that `scripts/sv_check.sh` synthesizes.
It includes the bridge's response gating. ABC's result moves by a few hundred µm² with how the
design is read: the default bridge without `chparam` gives 79,099 µm² against 79,499 with
`CPU_CACHE_LINES = 2` set, and `CPU_CACHE_LINES = 0` read together with the eTPU tile's files gives
69,934. Differences of that size are noise. The raw reports are in the untracked scratch
directories `target/tmp/cache_area/` (`br_cache`) and `target/tmp/doc_area/` (`br_bridge`, the
eTPU tile and the grid hierarchy).

| `LINES` | Line bits | Flops | `br_cache` alone | Relative to the 64 × 16 macro | Increase in the bridge |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 23 | 67 | 6,304 | 0.41 | 7,697 |
| 2 | 46 | 91 | 8,509 | 0.56 | 10,045 |
| 4 | 92 | 138 | 12,583 | 0.83 | 14,085 |
| 8 | 184 | 231 | 21,948 | 1.44 | 21,989 |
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
  lines hold one even and one odd word, at 2,348 µm² more per bridge than one line.
- Placed in the hardened bridge (`br_bridge_A7`), the 2-line cache takes about 11,088 µm², or
  about 44,352 µm² for four bridges. The grid already misses 80% density with four bridges, so a
  larger cache would widen that gap. See [Area](#area).
- There are no hit-rate measurements from programs. The ISA has no data memory yet
  ([isa.md](isa.md)), so no program reads a bridge SRAM. The only hit counts are the grid
  hierarchy's random test (below), which uses a synthetic address mix. The size should be revisited
  once there is CPU load traffic to measure.

`br_cache`'s own default stays at 4 lines, which is what `tb/tb_br_cache.sv` tests. The bridge
overrides it. The bridge testbench needs at least 2 lines.

### Grid hierarchy (L1, L2, L3)

Three modules make up the hierarchy:

- `rtl/pe_cache.sv`, `pe_cache #(DATA_W, LINES)`, is one level, used for L1 (`DATA_W = 4`), L2
  (`DATA_W = 8`) and L3 (`DATA_W = 32`). It is direct-mapped, write-through, no write-allocate,
  with one request outstanding. Every level sees the 7-bit address of a 32-bit word; the index is
  the low address bits and the tag the bits above them. `LINES` is a power of two from 1 to 64; the
  module default is 2. A read hit responds the cycle after acceptance, and hits can issue back to
  back. Read misses and writes go to the next level. A write hit updates the line on acceptance;
  a write miss does not allocate. Only the state, the valid bits and a poison bit are reset; tags,
  data and the pending request are not.
- `rtl/pe_cache_bridge.sv` connects L3 to the bridges. It splits each 32-bit access into a low and
  then a high 16-bit access on client 0 of bridge `addr[6:5]`, at SRAM words `{addr[4:0], 0}`
  (bits 15:0) and `{addr[4:0], 1}` (bits 31:16).
- `rtl/pe_cache_hier.sv`, `pe_cache_hier #(L1_LINES = 1, L2_LINES = 2, L3_LINES = 4)`, wires 8 L1s,
  4 L2s, one L3 and `pe_cache_bridge`. Its CPU port is `req_valid`, `req_write`, `req_addr[6:0]`,
  `req_wdata[31:0]`, `req_ready`, `rsp_valid` and `rsp_data[31:0]`. It has four bridge client 0
  ports (`br_req_*`, `br_rsp_*`) and four snoop inputs (`snoop_valid`, `snoop_addr`,
  `snoop_client`), one per bridge.

The slices run in lockstep, so all eight L1s see the same requests and invalidations and hit or miss
together. The RTL enforces that with ANDs rather than assuming it:

- The CPU request is accepted only when all eight L1s are ready, and responds only when all eight
  respond.
- L2 k takes a request only when both of its L1s request it, and grants both together.
- L3 takes a request only when all four L2s request it. In the grid that AND, and the grant coming
  back, crosses the U from CPU to CPU like the carry, so it adds to the paths in
  [Grid routing](#grid-routing).

The address and write flag of L2 k come from its even L1, and those of L3 from L2 0. Responses fan
back out: L3 returns 32 bits, L2 k returns byte k to both its L1s, and each L1 keeps its nibble.

Coherence: client 0 of every bridge is the hierarchy, so a snoop from client 0 is its own write and
is ignored. A snoop from client 1, 2 or 3 at 16-bit word `w` of bridge `b` invalidates 32-bit word
`{b, w[5:1]}` at every level, up to four per cycle. The invalidation wins over a fill or write-hit
update on the same edge. A sticky poison bit drops a fill if a matching invalidation arrived at any
time between accepting the read and storing its data; the requester still gets the data.

The line counts double per level (1, 2, 4). All levels index with the same low address bits, so
with equal line counts (for example 2/2/2) L2 and L3 hold exactly what L1 holds and almost never
hit. Doubling gives each outer level lines the inner one does not have. In the random test at
1/2/4, 3,139 reads hit 234 times in L1, 174 times in L2 and 109 times in L3.

Latency, in cycles after the CPU request is accepted, from the directed tests in
`tb/tb_pe_cache_hier.sv`:

| Access | Cycles |
| --- | ---: |
| Read, L1 hit | 1 |
| Read, L2 hit | 2 |
| Read, L3 hit | 3 |
| Read, miss in L1 to L3, hit in both bridge cache accesses | 5 |
| Read, cold miss everywhere | 8 |
| Write | 8 |

Area, in µm², Yosys estimates by the method above:

| `pe_cache_hier` L1/L2/L3 lines | Area |
| --- | ---: |
| 1/1/1 | 42,493 |
| 1/2/4 (default) | 58,868 (603 flops) |
| 2/2/2 | 61,241 |
| 2/2/4 | 67,555 |
| 2/4/8 | 90,148 |
| 4/8/16 | 146,122 |

| Block alone | Area |
| --- | ---: |
| L1, `pe_cache` 4 bits × 1 line | 3,099 |
| L1, `pe_cache` 4 bits × 2 lines | 4,276 |
| L2, `pe_cache` 8 bits × 2 lines | 5,262 |
| L2, `pe_cache` 8 bits × 4 lines | 7,845 |
| L3, `pe_cache` 32 bits × 4 lines | 17,708 |
| L3, `pe_cache` 32 bits × 8 lines | 30,309 |
| `pe_cache_bridge` | 2,227 |

The default's blocks add up to 65,775 µm² (8 L1s, 4 L2s, L3 and the adapter); the flattened
hierarchy is smaller. The default costs about 0.74 of one `br_bridge` (79,099 µm²) by the same
method. The bridge caches are not included.

#### Limitations of the hierarchy

- A 32-bit read is two 16-bit SRAM reads. A foreign write between them can tear the result: an
  older low half with a newer high half. Such a fill is not cached, so the next read sees both new
  halves.
- A slice that disagrees with the others stalls the hierarchy until reset.
- Invalidation is conservative: a foreign write to either 16-bit half invalidates the whole 32-bit
  word at every level, including the L1s and L2s whose share of the word did not change.
- There is no write buffer. Every write waits for both 16-bit SRAM writes (8 cycles).
- The ISA has no load or store ([isa.md](isa.md)), so only the testbench drives the CPU port. The
  hierarchy is not connected to the CPU core and is not in the Tiny Tapeout submission.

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
| One bridge, standard cells (fabric, eFPGA client, arbiter, 2-line cache, SRAM glue) | 120,649 | measured: run `br_bridge_A7`, LibreLane 3.1.0.dev8, PDK `e73adb40`, real SDC, excludes fill and the macro ([verification.md](verification.md#fabric-with-the-sram-macro)) |
| Four bridges, standard cells | 482,596 | derived: 4 × 120,649 |
| One eTPU | 54,013 | measured, LibreLane 3.1.0.dev4 on CMOS5L, PDK `89d42ee6` ([verification.md](verification.md#etpu-hardening)), historical |
| Four eTPUs | 216,052 | derived: 4 × 54,013 |
| One bridge cache, `br_cache` with 2 lines | 8,509 | Yosys estimate, CMOS5L typical liberty, not post-route. See [Cache hierarchy](#cache-hierarchy) |
| One bridge cache, placed in `br_bridge_A7` | about 11,088 | measured, attributed per block by `scripts/librelane/br_bridge_block_map.py`; already inside the 120,649 above |
| One `br_etpu_tile` (bridge, two `etpu_port`s, two `etpu`s) | 166,555 | Yosys estimate, macro excluded, not hardened, not in the totals. See [eTPU](#etpu) |
| Grid cache hierarchy, `pe_cache_hier` at 1/2/4 lines | 58,868 | Yosys estimate, not hardened, not in the totals. See [Cache hierarchy](#cache-hierarchy) |

Four tiny CPUs give exactly the 32-bit register file: 4 × 8 registers × 8 bits is the same 256
bits as 8 × 32. So the registers do not widen. The cost is four copies of the decoder, program
counter and instruction memory.

The bridge is hardened with the real SRAM macro and a real SDC (`scripts/librelane/br_bridge.sdc`).
Its 120,649 µm² already include the arbiter and the cache, so they are not added again. The block
map attributes about 89,336 µm² to the fabric, 11,088 to the cache, 8,310 to the arbiter and 5,255
to the bridge glue; the rest is well-tap cells. The bridge is 33,489 µm² larger than the historical
87,160 µm² run, which predates the eFPGA client, the arbiter and the cache. About 19,893 µm² of the
measured area is timing-repair buffers (967 of them hold buffers).

Totals for the whole grid, in µm²:

| Option | Four CPUs | Four bridge SRAMs | Four bridges | Four eTPUs | Total | Left at 60% | Left at 80% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Flop instruction memory | 589,868 | 60,960 | 482,596 | 216,052 | 1,349,476 | −624,574 | −382,940 |
| SRAM instruction memory | 450,124 | 60,960 | 482,596 | 216,052 | 1,209,732 | −484,830 | −243,196 |

The bridge column is the measured `br_bridge_A7` figure, which includes the arbiter and the
2-line cache. With no eTPU the SRAM option totals 993,680 µm² and misses 80% density by
27,144 µm²; with one eTPU it misses by 81,157 µm². The flop option misses at both densities. These
are derived sums, not a place and route of the whole grid. They leave out the grid cache hierarchy
(58,868 µm² Yosys estimate at 1/2/4 lines), which is not connected to the CPU, and the eTPU operand
ports (`etpu_port`, 12,645 µm² Yosys estimate each), since the eTPU figure excludes them.

Reading the table: with four full bridges the grid does not fit at 80% density under either option,
even without eTPUs. The bridge grew from 87,160 to 120,649 µm² once the eFPGA client, the arbiter
and the cache were added and timing was repaired against a real SDC. The CPU and eTPU figures still
come from historical runs (LibreLane 3.1.0.dev4, PDK `89d42ee6`).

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
| Density target and bridge size | Four measured bridges take 482,596 µm², of which the fabric is about 74%. Lowering `N_LUT`, or using fewer bridges, is the lever. Density is set by the flow config. |
| How many eTPUs | Four measured eTPUs take 216,052 µm². With four measured bridges the SRAM option misses 80% density even with no eTPU (by 27,144 µm²), so eTPUs need a smaller fabric or fewer bridges. |
| eTPU timing path | The worst path runs from `op_data` through the multiply and the accumulate, in one cycle, into `acc`. In the historical dev4 run it arrives at 15.6 ns in the slow corner, 4 ns of which is the generic input delay. An input register would split it, at the cost of one cycle of latency in the RTL and the Rust model. |
| eTPU operand path | `etpu_port` reads operands through one arbiter client, not through the eFPGA fabric. `br_etpu_tile` puts an `etpu_port` and an `etpu` on clients 1 and 2 of one bridge. Open: one `etpu` fed by two ports on its two bridges, and the selection between them (not implemented; the tile has one `etpu` per port), and whether one `STREAM` every three cycles is enough or the port needs pipelining. |
| Local eFPGA as an SRAM client | Resolved: the fabric drives client 3 through the serial adapter `br_efpga_client`, at least 25 cycles per access. Open: whether that is fast enough for real fabric programs, or a wider parallel port is worth its routing and configuration bits. |
| Where the bridges get pins | `pins_in` and `pins_out` run along the U. A bridge needs one of those buses. |
| Flag return timing | C and Z go forward and back in one EX cycle. The length of that path is not measured yet. |
| Final clock | 50 MHz is the working target. The bridge meets it with +5.93 ns setup slack under `br_bridge.sdc`; the grid number comes from its worst post-route path. |
| Full 8 × 4 tile budget or a subset | Sets the usable area. The competition fixes 8 × 4, so this is a question of how much of it the grid uses. |
| Cache size | Each bridge caches client 0 with 2 lines of one 16-bit word, about 11,088 µm² placed in `br_bridge_A7` (10,045 µm² Yosys estimate). 4 lines cost 14,085 µm² (Yosys estimate). 8 lines cost more than the 64 × 16 macro they cache. There is no hit-rate data from programs, because the ISA has no data memory yet. A cache built from a second macro would make every hit wait for a registered read, which removes the one-cycle hit, the main thing the cache gives. |
| Cache levels on the CPU side | `pe_cache_hier` implements L1, L2 and L3 (58,868 µm² Yosys estimate at 1/2/4 lines) and passes simulation, but the ISA has no load or store, so it is not connected to the CPU. Open: whether it is worth its area once there is load traffic, and the timing of the lockstep AND that crosses the U. |
| Cache coherence | Invalidation is implemented and wired in `br_bridge`: the arbiter broadcasts every accepted write, and the client 0 cache drops a matching line on another client's write. `pe_cache_hier` takes the four bridges' snoops as inputs and invalidates every level. Open: how those snoop wires are routed from the bridges to the CPUs in the grid. |
| Cache response gating | `rsp_data` is shared, so the bridge holds clients 1 to 3 for the cycle a client 0 read is accepted, hit or miss. A miss therefore wastes one SRAM cycle. A hit signal from `br_cache` would let the bridge gate only on hits, at the cost of a combinational path from the tag compare to the arbiter. |

## Next steps

1. Decide the area question: instruction memory, density, bridge size and eTPU count. The table
   above says the current plan does not fit at 60%.
2. Shrink the bridge or the bridge count: four measured bridges push the grid past 80% density.
3. Decide how one `etpu` takes operands from its two bridges: `br_etpu_tile` has one `etpu` per
   port, and a dual-port eTPU with selection between its ports is not implemented.
4. Write a real fabric program that uses the eFPGA's serial SRAM client on arbiter client 3, and
   decide from it whether the serial command is fast enough.
5. Add loads and stores to the ISA, connect `pe_cache_hier` to the CPU, measure hit rates on real
   programs, and revisit `CPU_CACHE_LINES` and the L1/L2/L3 sizes.
6. Decide whether the four tiny CPUs each carry a full program memory, or share one fetch block.
7. Harden the grid and set the clock from the worst post-route path.
8. Change the RTL to a 32-bit grid only after the steps above.

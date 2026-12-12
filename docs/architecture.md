# Proposed architecture: Matriochki, 32-bit bricks

This document is the proposal for the Matriochki brick and how bricks join: the 32-bit CPU of tiny
CPUs, the west eFPGA and data SRAM, and the east eTPU. The sections marked historical describe
the old RTL and measurements, not the new submission requirements. What is built, verified and
still open is tracked in [STATUS.md](STATUS.md).

## Current core

[isa.md](isa.md) defines the core. The numbers below come from
[verification.md](verification.md#recorded-cmos5l-result-30-november-2026).

| Property | Value |
| --- | --- |
| Datapath | 8 bits: two 4-bit slices (`SLICES = 2`) |
| Registers | 8 of 8 bits |
| Instruction memory | 64 words of 16 bits, flip-flops |
| Standard-cell area | 147,467 µm² |

This is the 8-bit tiny CPU datapath. The 32-bit RTL wrapper implements four such byte lanes as one eight-slice core with shared fetch/control; see [Target](#target).

## Levels

The architecture is described in levels, from 4-bit datapath slices up to repeatable bricks. The RTL may share control across slices; a level in the architecture does not necessarily correspond to a separate instantiated module.

| Level | Unit | Built from | Width |
| ---: | --- | --- | ---: |
| 0 | 4-bit CPU (nibble) | 8 × 4-bit registers and one 4-bit ALU slice | 4 |
| 1 | Tiny CPU | 2 nibbles, joined by the nibble link | 8 |
| 2 | 32-bit CPU | 4 tiny-CPU datapath lanes with shared fetch/control | 32 |
| 3 | Brick | 32-bit CPU, 1 eFPGA, 1 data SRAM block, and 1 eTPU | 32 |
| 4 | Matriochki | N bricks connected at their edges | N × 32-bit cores |

Level 0 is a datapath slice; control is shared at level 1 (see
[Tiny CPU as two 4-bit CPUs](#tiny-cpu-as-two-4-bit-cpus)). Counting nibbles, 32 bits is eight
4-bit CPUs: four tiny CPUs of two each.

## Target

One Tiny Tapeout ASIC is one Matriochki brick: two separate west-side blocks (one eFPGA and one
hard data SRAM macro), a centered 32-bit CPU, and one east-side eTPU. There are no Bridge blocks,
corner accelerators, north or south blocks, or mirrored side assemblies.

```text
+--------------- Full-brick perimeter I/O ring ----------------+
|                                                              |
|        West                  Center               East       |
|  +--------------+                                            |
|  |    eFPGA     |      +--------------+     +--------------+ |
|  +--------------+      |  32-bit CPU  |     |     eTPU     | |
|                        +--------------+     +--------------+ |
|  +--------------+                                            |
|  |   data SRAM  |                                            |
|  +--------------+                                            |
|                                                              |
+--------------------------------------------------------------+
```

The diagram shows block boundaries, not a fixed vertical order for the two west-side blocks.

- **CPU:** Reuse `rtl/pe_cpu32.sv`: four 8-bit datapath lanes, each made up of two 4-bit slices,
  with one shared PC, decoder and instruction memory. The recorded 8-bit result is a starting
  point, not 32-bit timing signoff. Do not add independent fetch units or require separately
  hardened lanes or the earlier U shape for this floorplan.
- **West eFPGA:** Instantiate `br_efpga` as a standalone block in the brick RTL, with its own
  placement region. It does not contain the data SRAM.
- **West data SRAM:** Instantiate one independent hard macro, `RM_IHPSG13_1P_64x16_c2` (64 × 16),
  as the baseline for the first fit check. It is separate from the CPU instruction memory. The
  previous four-bank, 256-word data memory is not a requirement for this revision.
- **East:** Place one eTPU containing one matrix unit. Use a single SRAM client for its sequencer;
  the former dual-port selector and the four-corner grid are not required.
- **Clock and die:** Keep the 10.4 ns clock period and fixed Tiny Tapeout 8 × 4 die
  (1724.16 × 710.64 µm). Do not assume spare external pins. Audit the pin budget before adding
  accelerator controls; multiplex existing pins if new external functions do not fit.

### Shared SRAM interface

Use only the memory-interface logic needed to connect the CPU, eFPGA and eTPU to the one SRAM.
There is no standalone Bridge, per-Bridge cache or bank selector. If multiple clients can request
access, grant at most one request at a time and return each response to the client that owns it.
Before implementing the new top, specify and test the CPU address map (including out-of-range
access), low/high halfword order for 32-bit loads and stores, contention, and cache invalidation
for any eFPGA or eTPU write. Do not silently alias the old four-bank address map into one bank.

## Physical floorplan requirement

Keep the 32-bit CPU at the center and the single eTPU entirely to its right. Give the eFPGA and
SRAM separate, non-overlapping footprints entirely to the CPU's left; do not place or harden
both as one assembly. No north/south blocks, rotations or mirroring are required. Route the
integrated top flat, with the SRAM retained as a hard macro. Measure actual placed outlines,
SRAM halos, pin access, power connectivity and routing channels before claiming fit.

Validate the reused CPU, standalone eFPGA and single-client eTPU against their intended RTL and
constraints before integrating them. Stop on power-grid violations. The full brick still requires
setup and hold closure at 10.4 ns, clean PDN, routing DRC, signoff DRC, LVS and antenna checks, and
Tiny Tapeout precheck on its final streamout. `DRT-0349` remains unresolved; removing the warning
without enforcing its enclosure rules does not count as a fix.

### Perimeter I/O ring

Reserve a continuous pin-access and routing corridor inside all four edges of the brick boundary,
including the corners. Keep the CPU, eFPGA, data SRAM and eTPU footprints inside that corridor's
inner boundary. The ring belongs to the full brick and carries individual routes between brick
logic and external input, output and bidirectional pins. It is not a closed electrical loop, a
power ring or a custom pad ring.

For Tiny Tapeout, use the harness-defined pin locations, layers and directions. Reserving a
corridor on all four sides does not imply that user pins can be placed on all four sides. Route
to the legal harness pins and preserve their access and the PDN. Account for the ring within the
fixed die: size it from the pin map, routing rules and power clearances, not by expanding the die.

### Evidence and limits

The 8-bit core has a recorded physical result. The standalone `pe_cpu32` reached routing and
passed DRC/LVS in `CPU32_PREFIX_1`, but missed slow-corner setup by 2.012 ns. Prior standalone eFPGA
and `etpu_dual` runs provide starting points; they do not validate the single-client eTPU or the
new chip. See [physical progress](physical_progress.md) for run details.

The checked-in Tiny Tapeout top still wraps the old `br_brick`, whose `br_etpu_grid` instantiates
four Bridges and four eTPUs. The [staged placement runs](../scripts/librelane/staged/RESULTS.md),
rotation experiments and two-side proposal are historical. No run yet establishes fit or signoff
for the West eFPGA/SRAM, center CPU, east eTPU layout.

## Matriochki

One ASIC is one brick. A PCB can carry several bricks connected at their edges; another process
could integrate multiple bricks on silicon as a many-core array for inference. Each brick adds
one 32-bit CPU, one eFPGA, one data SRAM block and one eTPU. An array of N bricks has N cores;
it is not assumed to execute as a single 32 × N-bit CPU.

The edge protocol, timing and pin mapping are not defined or part of this Tiny Tapeout submission.

## Bridge block

**Historical RTL only.** The revised brick does not instantiate `br_bridge` or `br_etpu_grid`.
The following design is retained as a reference for the existing code and reusable arbitration logic.

A bridge is an eFPGA fabric, a four-client SRAM arbiter, a cache on the CPU client and a 64 × 16
SRAM macro, wrapped in `rtl/br_bridge.sv`. The arbiter (instance `arbiter`, `rtl/br_sram_arbiter.sv`)
sits in front of the macro (instance `sram`, `rtl/br_sram_macro.sv`) and is the only way to reach
it. Client 0 reaches the arbiter through the cache (instance `g_cpu_cache.cpu_cache`,
`rtl/br_cache.sv`). Client 3 is the fabric, through the serial adapter `rtl/br_efpga_client.sv`
(instance `efpga_client`). The role of each client is in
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
|  |  4 LUT4 + flops    |   |  4 clients         |   |               |  |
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
| `rsp_valid` | 4 | cache, arbiter | one-hot response tag (timing in [Bridge cache](#bridge-cache)). Bit 3 tags the eFPGA client's responses, for observation |
| `rsp_data` | 16 | cache, arbiter | shared by all clients: the cache's hit data, or the macro's registered read data |
| `snoop_valid` | 1 | arbiter | an accepted write drives the SRAM this cycle |
| `snoop_addr` | 6 | arbiter | the word being written |
| `snoop_client` | 2 | arbiter | the writer |
| `clk`, `rst_n` | 1 each | all | clock and reset |

The raw `sram_*` signals are internal wires between the arbiter and the macro, so the `req_*`
ports cover clients 0 to 2 only (3 wide), and `rsp_valid` keeps all four tags. The eFPGA pins
(`ext_*`, `cfg_*`) keep their widths, but the configuration chain is longer (see
[eFPGA on client 3](#efpga-on-client-3)).

`br_bridge` has a parameter `CPU_CACHE_LINES`, the number of cache lines on client 0. The default
is 2; see [Bridge cache](#bridge-cache) for the choice. It must be 0 or a power of two up to
64. With 0 there is no cache, and client 0 connects to the arbiter directly.

The bridge has no pins of its own, so its `ext_in` and `ext_out` connect to one of the buses along
the U ([Grid routing](#grid-routing)). No such bus is in the RTL yet: `br_etpu_grid` gives each
bridge its own `ext_in` and `ext_out`, and the Tiny Tapeout wrapper drives all four `ext_in` from the
same input pins (`ui_in`). Which bus each bridge uses is still open
([STATUS](STATUS.md#decisions-to-be-made)).

### Local SRAM arbitration

Each bridge's SRAM is local to that bridge. The CPU and its two neighboring eTPU ports request
accesses through the arbiter in `rtl/br_sram_arbiter.sv`, which `br_bridge` instantiates in front of
the macro. The macro is reachable only through the bridge.

The arbiter has four clients. Client 0 is the CPU. Clients 1 and 2 are external bridge ports, for
the two neighboring eTPUs; `br_etpu_grid` connects their ports here (see [eTPU](#etpu)). Client 3 is
the local eFPGA (see [eFPGA on client 3](#efpga-on-client-3)). A request carries a read/write bit, a
6-bit word address, and 16-bit write data. On each rising edge, a request is accepted when its
`req_valid` and one-hot `req_ready` bits are both high. Round-robin selection starts at client 0
after reset and advances after every accepted request. With all four clients continuously
requesting, each gets one SRAM access every four cycles. There is no request queue and no response
backpressure.

The selected request drives the single SRAM port in grant cycle g. In simulation the arbiter captures
the macro output at the end of cycle g+1, then asserts `rsp_valid` with that data in cycle g+2: two
cycles after the grant. One-hot response tags allow responses on consecutive cycles. Reset is
active-low and synchronous. This is a point-to-point SRAM interface, not an eFPGA crossbar: the
fabric's `ext_in`/`ext_out` pins do not carry memory traffic.

For cache coherence the arbiter broadcasts every accepted write. `snoop_valid` is `sram_ce & sram_we`,
`snoop_addr` is the word being written, and `snoop_client` is the writer. The broadcast is
combinational, so it lands on the same rising edge that commits the write to the SRAM. A cache
holding that word invalidates it on that edge, and uses `snoop_client` to ignore its own writes.

The cache on client 0 changes two rules for that client:

- `req_ready[0]` is the cache's: high whenever the cache is idle and not yielding (`cpu_yield`),
  whether or not the arbiter would grant slot 0. The cache requests slot 0 itself on a miss or a write, the cycle after accepting.
- `rsp_data` is one bus. A read hit responds two cycles after acceptance without using the SRAM,
  so it would collide with a response for another client granted in the acceptance cycle. The bridge
  does not know whether a read hits, so clients 1 to 3 are masked from the arbiter whenever client 0
  accepts a read. If one requests in the next cycle, client 0 is held for that cycle, so a stream of
  client 0 reads cannot starve them. Writes are not gated.

The cost is that a client 0 read miss leaves the SRAM idle for its acceptance cycle, and a stream of
client 0 reads can take every other SRAM cycle when the other clients are busy. With no cache, a
request may be delayed up to three cycles before grant, then responds two cycles after grant
(derived: up to five cycles from request assertion to response). Gating only on hits would avoid the
cache's acceptance-cycle bubble, but needs a hit signal from `br_cache`, adding a combinational path
from the tag compare to the arbiter. The RTL gates on every client 0 read, hit or miss
(`rtl/br_bridge.sv`), so hit-only gating is not built. Whether to build it is still open
([STATUS](STATUS.md#decisions-to-be-made)).

### eFPGA on client 3

Fabric outputs are single bits, so the fabric reaches the arbiter through a serial adapter,
`br_efpga_client`. `br_efpga` has internal inputs and outputs beside its pins, routed by the same
switch matrix; in the bridge there are two and three of them:

| Fabric signal | Bus line or select field | Adapter signal |
| --- | --- | --- |
| `int_out[0]` | select at `4*33 + 8*4` | `bit_in`, the command bit |
| `int_out[1]` | select at `4*33 + 9*4` | `shift` |
| `int_out[2]` | select at `4*33 + 10*4` | `go` |
| `int_in[0]` | bus line 13 | `busy` |
| `int_in[1]` | bus line 14 | `rsp_bit` |

- A command is 23 bits, `{write, addr[5:0], wdata[15:0]}`, shifted in first bit (`write`) first,
  one bit on each rising edge with `shift` high while the adapter is idle.
- A rising `go` (high on this edge, low on the previous one) starts the request. The adapter then
  holds `busy` high and requests client 3 with the shifted command until the arbiter grants it,
  and drops `busy` when it has latched the 16-bit response. Shifts and `go` edges are ignored
  while `busy`; a later `go` without new shifts repeats the command.
- The response is shifted out MSB first on `rsp_bit` by the next command's shifts: `rsp_bit`
  shows bit 15 before the first shift, so the first 16 shifts read out the whole response. A
  write's response is the word written, as for every client.
- `busy` and `rsp_bit` are registers, so the loop through the fabric is never combinational.

With `go` prepared to coincide with the final command shift, an uncontended access is derived to
take 26 cycles from the first shift through response (23 shifts plus three client busy cycles; the
busy duration is checked in simulation). The testbench does not directly assert this end-to-end
first-shift latency. Contention adds one cycle per cycle the arbiter delays the grant. `rsp_valid[3]` and `snoop_client = 3` show the adapter's
traffic on the bridge ports. Whether this serial path is fast enough for real fabric programs, or a
wider parallel port is worth its routing and configuration bits, is undecided
([STATUS](STATUS.md#decisions-to-be-made)).

The internal ports widen the fabric's configuration. With the default `N_LUT = 4`, the bus has 15 lines (zero, 8 inputs, 4 LUTs, 2 internal inputs),
so every select is 4 bits and each LUT takes 16 + 4 × 4 + 1 = 33 bits. The 8 external and 3
internal outputs take 4 bits each, after the LUTs: `CFG_BITS` = 4 × 33 + 11 × 4 = 176. The
layout is in the header of `rtl/br_efpga.sv`.

## eTPU

The east eTPU is a small tensor unit for inference: one matrix multiplier with a sequencer and
one requester on the shared west SRAM. The diagram and job format below describe the reusable
`etpu` and `etpu_port` design. The dual-port and grid wiring that follow are historical.

The first version keeps the matrix unit and drops the rest:

```text
        shared data SRAM interface (one client port)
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
   |  ACC_W-bit accumulators, ReLU        |
   +--------------------------------------+
```

The spec, with each number marked by where it came from:

| Item | Value | Basis |
| --- | --- | --- |
| Operands | signed INT8 weights and activations | proposal: INT8 is the smallest width that is still useful for inference |
| Accumulators | `ACC_W` bits, default 32 | parameterized in RTL and Rust; 32-bit is the default proposal |
| Matrix unit | 2 × 2 MAC array, weight-stationary, 4 MACs per cycle | proposal |
| Activation | ReLU as a clamp on the accumulator output | proposal, no separate vector unit |
| Scalar unit | the sequencer, `rtl/etpu_port.sv`: addresses and a stream count | design |
| Memory | none of its own; reads and writes use the shared data SRAM | target: one requester, no dedicated memory block |
| Peak array rate | 4 MACs and 8 arithmetic ops per cycle; 768 MOPS at 96 MHz | arithmetic peak, derived; not the sequencer's sustained rate |

The eTPU registers `op` and `op_data` at its input; operations take effect one cycle after sampling,
including a one-cycle delay from a `READ` operation to `out_valid`. The Rust model matches this
cycle by cycle. `ACC_W` is configurable from 8 to 32 bits and defaults to 32; the parameter passes
through `etpu_dual` and `br_etpu_grid` to every matrix unit. Results remain zero-extended to 32 bits
at the eTPU interface.

### Historical dual-port and grid wiring

The eTPU has no SRAM of its own. Each `rtl/etpu_dual.sv` contains one `etpu` matrix unit and two
`etpu_port`s, each wired to a different bridge. A rising `start` is accepted only while both ports
are idle; `sel` is latched on that edge and chooses the sole port used for the whole job. The
inactive port drives NOP, so the ports' operation codes and data can be ORed into the matrix unit.
Each port is an arbiter client that reads operands from its bridge SRAM and drives the matrix unit;
it does not go through the eFPGA fabric. A job runs:

1. Read the two words at `base_addr` and `base_addr + 1`, and issue one `LOAD` for each.
2. Read `stream_count` words from `stream_addr` on, and issue one `STREAM` for each.
3. Issue two `READ`s and capture both 32-bit results, R0 and R1.
4. Write the four halves R0[15:0], R0[31:16], R1[15:0] and R1[31:16] to `result_addr` to
   `result_addr + 3`.

The port is not pipelined: one SRAM request is outstanding at a time, and each step waits for its
response. Without contention that is at best one `STREAM` every four cycles (derived from the
request cycle and the two-cycle grant-to-response latency), giving a derived streaming ceiling of
192 MOPS at 96 MHz before job overhead. The array's 768 MOPS figure is its peak arithmetic rate, not
sustained port throughput. Whether the port needs pipelining is undecided
([STATUS](STATUS.md#decisions-to-be-made)). A job starts on a rising edge of `start` only
while both ports are idle, so a start held high runs one job and a start while `busy` is ignored.
`done` is a one-cycle pulse. All addresses wrap modulo 64.

`rtl/br_etpu_grid.sv` wires exactly four `etpu_dual`s and four bridges. Bridge indices are 0 North,
1 East, 2 West and 3 South. The eTPU corner numbering and the bridge client assignment are:

| Bridge | Client 1 | Client 2 |
| --- | --- | --- |
| North | eTPU 0, port a | eTPU 1, port a |
| East | eTPU 0, port b | eTPU 2, port b |
| West | eTPU 1, port b | eTPU 3, port b |
| South | eTPU 2, port a | eTPU 3, port a |

Client 0 is the CPU through the bridge cache, and client 3 is the bridge eFPGA through
`br_efpga_client` (see [Local SRAM arbitration](#local-sram-arbitration)). The grid exposes the
per-eTPU `etpu_start`, `etpu_sel`, `etpu_busy`, `etpu_done`, `etpu_base_addr`,
`etpu_stream_addr`, `etpu_stream_count` and `etpu_result_addr` signals. `etpu_sel[k]` chooses port a
(0) or b (1) for eTPU k. Each bridge has one `rsp_data` bus shared by its CPU and both eTPU ports;
its response tags identify CPU and eTPU responses. `N_EXT`, `N_LUT`, `N_OUT` and `CPU_CACHE_LINES`
pass through to each bridge. The scope not included in this grid is listed in
[STATUS](STATUS.md#hardware-not-built).

Historical Yosys estimates, in µm², macro excluded:

| Block | Area (µm²) | Flops |
| --- | ---: | ---: |
| `etpu_dual` | 56,722.113000 (historical) | 415 |
| `br_etpu_grid`, flattened | 541,840.546800 | 5,056 |

## Grid routing

**Historical physical proposal.** The lane links below describe an earlier grid layout, not a
placement or brick-edge wiring requirement for the reused shared-control CPU.

The earlier U proposal placed the four lanes as shown below. CPU 0 holds bits 7:0, CPU 1 bits
15:8, CPU 2 bits 23:16 and CPU 3 bits 31:24. The open side faced the west Bridge, and the other
three sides faced the north, east and south Bridges. This layout was not built.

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

| Wires | Direction | Source in RTL |
| --- | --- | --- |
| 1 carry | towards CPU 3 | `cy[k]` in `rtl/protocol_emulator.sv` |
| 4 shift | both ways (ALU and Q, left and right) | `alu_f << 1`, `alu_f >> 1`, `q << 1`, `q >> 1` |
| 1 zero, reduced | towards CPU 3 | `zc[k]`, ANDed along the chain: each nibble's `zero_out` is `zero_in && (alu_f == '0)` (`rtl/pe_nibble.sv`) |
| 2 flag return | towards CPU 0 | global C (`cy[SLICES]`) and global Z (`zc[SLICES]`), sent back to every cell |

That is 8 wires per link, 24 for the whole U. The carry runs once from CPU 0 to CPU 3, and the
carry-out of CPU 3 is the C flag. Every cell needs the same C and Z, because every cell has to
take the same branch. The flag return is how that happens.

Shared buses run along the U as well:

| Bus | Wires | Reaches |
| --- | ---: | --- |
| `pins_in` | 8 | every cell, for `JMP` and `WAIT` conditions; CPU 0 also takes it for `IN` |
| Program counter | 6 | one shared PC; all eight slices execute the same instruction stream |
| `pins_out` | 8 | driven by CPU 0 only, since `OUT` reads bits 7:0 |
| Instruction memory write port | 16 data, 6 address, 1 enable | the shared 64-word instruction memory |

Two details follow from the ISA. `IN` and `LDI` write the full 32-bit register. CPU 0 takes the
8-bit value and CPUs 1 to 3 write zeros, so every cell still performs a write.

The historical link description assumes ripple carry. The reused shared-control RTL computes
inter-slice carry with parallel-prefix logic within one EX cycle. See
[Evidence and limits](#evidence-and-limits) for the 32-bit timing result.

## Tiny CPU as two 4-bit CPUs

A tiny CPU is two 4-bit CPUs side by side. The low nibble holds bits 3:0 and the high nibble holds
bits 7:4. They are joined by the nibble link at the bit 3/4 boundary. It has six nets, listed below. The
tiny-CPU links (L1 to L3) carry eight signals and are a different link. The 32-bit CPU is eight 4-bit CPUs, in four pairs.

In `rtl/protocol_emulator.sv`, the split exists in the datapath while control is shared. With
`SLICES = 2`, there are two `pe_alu_slice` instances and an 8-bit datapath; with `SLICES = 8`,
`pe_cpu32` supplies the 32-bit datapath. Both configurations use one decoder, PC, instruction memory
and set of pipeline latches. The register file and Q are `W = 4 * SLICES` bits wide.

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

| Part | Per nibble | Source in `rtl/pe_nibble.sv` |
| --- | --- | --- |
| Register file | 8 × 4 bits | `regs`, `rf_wb` |
| Q | 4 bits | `q` |
| Operand muxes and forwarding | 4 bits | `alu_r`, `alu_s`, `op_a`, `op_b`, `op_c` |
| ALU | `pe_alu_slice` | `u_alu` |
| Write-back | 4 bits | `wb_val`, `memwb_val` |
| `IN` and `LDI` data | 4 bits of `pins_in` or `ldi_imm` | `imm_w` in `rtl/protocol_emulator.sv`, then `wb_val` on `WB_IMM` |

The ALU slice is checked exhaustively: `spade/test/tb_alu.sv` compares the Spade and SystemVerilog
versions over all 4096 input combinations.

The nibble link has six nets. It does not carry the flag return; the eight-signal tiny-CPU link does
(see [Grid routing](#grid-routing)):

| Wires | Direction | What crosses |
| --- | --- | --- |
| 1 | low to high | carry: `cy[k+1]` from the low nibble into `carry_in` of the high nibble |
| 2 | low to high | bit 3 of the low nibble's `alu_f` and `q`, shifted into bit 0 of the high nibble (`<< 1`) |
| 2 | high to low | bit 0 of the high nibble's `alu_f` and `q`, shifted into bit 3 of the low nibble (`>> 1`) |
| 1 | low to high | zero so far: the low nibble's `alu_f == 0`, ANDed with the high nibble |

The low nibble's carry-in comes from control (`cy[0]`, set in `rtl/protocol_emulator.sv`), not from
the link. In a brick with no brick above it, the high nibble's carry-out, `cy[SLICES]`, is the C flag. The
flags are global control signals (`rtl/protocol_emulator.sv:230-234`), so every nibble takes the same
branch. They do not cross the nibble link.

Two timing points follow from the code. The carry, the zero chain and the downward shift bits are all
in the same EX cycle. The downward shift bits come from the high nibble's `alu_f`, which depends on the
carry from the low nibble, so they arrive as late as the carry. The grid carries the same chain through
eight nibbles (see [Grid routing](#grid-routing)).

Two details fall outside the nibble picture:

- `OUT` drives the 8 bits of `pins_out`, and the placement rule puts those pins on tiny CPU 0. The high
  nibble's bits 7:4 therefore need 4 more wires to the pin driver, which the link table does not list.
  Either the link carries them, or the high nibble drives `pins_out[7:4]` directly. The RTL takes the
  second option: the high nibble's `op_c` output goes straight to the EX/MEM register that feeds
  `pins_out` (`exmem_out` in `rtl/protocol_emulator.sv`). The choice is still open
  ([STATUS](STATUS.md#decisions-to-be-made)).
- Control is shared: a nibble is a datapath slice, not a CPU that runs its own program. The target
  keeps the shared PC and instruction stream in `pe_cpu32`.

## Cache hierarchy

The CPU’s instruction memory remains separate. If the CPU data-cache hierarchy is retained, keep
usable capacity increasing from L1 to L2 to L3 and invalidate affected data on eFPGA or eTPU writes.
The revised brick has no per-Bridge cache. The tables and paths below describe the existing
four-bank RTL, not the revised one-SRAM interface.

Two parts are in RTL. The bridge cache, one `br_cache` per bridge on arbiter client 0 inside
`br_bridge`. The grid hierarchy, `rtl/pe_cache_hier.sv`, puts three more levels between the 32-bit
CPU and client 0 of the four bridges. It is simulated against four real bridges. In
`rtl/br_brick.sv` the caches are wired to the CPU: its memory port goes through `pe_cache_hier`, and
LD and ST reach the bridge SRAMs through it ([isa.md](isa.md#33-memory-words-sub-opcode-7)).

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

A line is 23 bits: 16 data, a 6-bit tag and a valid bit. The cache also holds 44 bits of fixed
state in the RTL: the control state, pending address and write data, poison and hit-wait flags, and
the registered hit response. The Flops column in the area table below is Yosys's count. It equals the
line bits plus those 44 bits, plus log2(`LINES`) more flops, which is 0 to 6 across the table. That
extra equals the number of index bits in every row. The source of those flops has not been identified.

`rtl/br_cache.sv` sits between one client and its arbiter slot, with the same request and response
handshake on both sides:

- Direct-mapped, write-through, no write-allocate. A write hit updates the line; a write miss
  leaves the cache unchanged.
- One 16-bit SRAM word per line. `LINES` is a power of two from 1 to 64. The index is the low
  address bits, and the tag is the full 6-bit word address.
- It invalidates a matching line on a snoop from another client and ignores snoops from its own
  `CLIENT_ID`. If a foreign write to the pending word commits in cycle `g+1` after the SRAM read
  grant in cycle `g`, the read response is still returned but a poison bit drops the stale refill. A
  write in `g+2`, the response/fill cycle, also returns the read response but blocks storing the line.
- One miss or write outstanding. A read hit responds two cycles after acceptance; a miss or write
  responds three cycles after acceptance if the arbiter grants it immediately. A foreign write to a
  refilling word is returned in the read response but prevents the stale line from being stored.

In `br_bridge` the cache gets the arbiter's snoop with `CLIENT_ID` 0. The bridge masks clients 1 to 3
from the arbiter in the cycle a client 0 read is accepted, and may yield client 0 in the following
cycle for fairness; see [Local SRAM arbitration](#local-sram-arbitration).

The cache cannot raise the bridge's SRAM throughput, because every client shares one response bus.
It gives client 0 a two-cycle read hit without using the SRAM. An immediate miss or write takes three
cycles, plus any arbiter wait.

Latency from client 0 request acceptance (measured in simulation by `tb/tb_br_bridge.sv`):

| Access | Cycles |
| --- | ---: |
| Read hit | 2 |
| Read miss, immediate grant | 3 |
| Write, immediate grant | 3 |

Area per `LINES`, in µm², Yosys estimates (method in [Area](#area)). The last column is the bridge's
increase from adding the cache: `br_bridge` with the cache minus `br_bridge` with
`CPU_CACHE_LINES = 0`.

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

- A cache in front of a 64-word SRAM should cost a fraction of that SRAM. From 8 lines up it
  costs more than the macro, as the table shows.
- One line holds a single word, so any two words the CPU alternates between evict each other. Two
  lines hold one even and one odd word, at 2,348 µm² more per bridge than one line.
- In `br_bridge_A7` (measured), the 2-line cache takes about 11,088 µm², or about 44,352 µm² for
  four bridges in the historical design.
- There are no hit-rate measurements from programs. LD and ST now reach the bridge SRAM through the
  caches (see [Limitations](#limitations-of-the-hierarchy)), but no program's hit rate has been
  measured. The hit counts are the grid hierarchy's random test (below), which uses a synthetic
  address mix, and the brick bench's single L3 read hit, which is a functional check. The cache size
  is undecided ([STATUS](STATUS.md#decisions-to-be-made)); it depends on hit rates under real load.
- A cache built from a second macro would add a registered macro read to each hit, removing the
  SRAM-free cache hit advantage.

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
update on the same edge. A matching invalidation while a read is pending poisons the fill; a
matching invalidation in the response/fill cycle directly blocks line storage as well. The requester
still receives the SRAM
response, ordered before the concurrent write according to the arbiter timing. How the snoop wires
are routed from the bridges to the CPUs in the grid is undecided
([STATUS](STATUS.md#decisions-to-be-made)).

The line counts double per level (1, 2, 4). All levels index with the same low address bits, so
with equal line counts (for example 2/2/2, which `pe_cache_hier` rejects) L2 and L3 hold exactly
what L1 holds and almost never hit. Doubling gives each outer level lines the inner one does not
have. Over the whole bench run at 1/2/4 lines (4,150 operations, 4,000 of them random), 3,151 reads
hit 234 times in L1, 170 times in L2 and 103 times in L3 (measured in simulation); this synthetic
address mix is not a program hit-rate measurement.

Latency, in cycles after the CPU request is accepted (measured in simulation by the directed tests
in `tb/tb_pe_cache_hier.sv`):

| Access | Cycles |
| --- | ---: |
| Read, L1 hit | 1 |
| Read, L2 hit | 2 |
| Read, L3 hit | 3 |
| Read, miss in hierarchy, hit in both bridge cache accesses | 7 |
| Read, low bridge hit and high bridge miss | 8 |
| Read, low bridge miss and high bridge hit | 9 |
| Read, cold miss at every level and both bridge accesses | 10 |
| Write | 10 |

Area, in µm², Yosys estimates (method in [Area](#area)):

| `pe_cache_hier` L1/L2/L3 lines | Area |
| --- | ---: |
| 1/1/1 (not allowed) | 42,493 |
| 1/2/4 (default) | 58,868 (603 flops) |
| 2/2/2 (not allowed) | 61,241 |
| 2/2/4 (not allowed) | 67,555 |
| 2/4/8 | 90,148 |
| 4/8/16 | 146,122 |

`pe_cache_hier` rejects the rows marked not allowed: its elaboration check requires
`L1_LINES < L2_LINES < L3_LINES`. Those rows are kept as recorded.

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
hierarchy is smaller. The default costs about 0.74 of one `br_bridge` (79,099 µm², Yosys estimate).
The bridge caches are not included.

#### Limitations of the hierarchy

- A 32-bit read is two 16-bit SRAM reads. A single foreign write cannot tear the result; two
  writes, one to each half, can produce an older low half with a newer high half. Such a fill is not
  cached, so a read after both writes sees both new halves.
- A slice that disagrees with the others stalls the hierarchy until reset.
- Invalidation is conservative: a foreign write to either 16-bit half invalidates the whole 32-bit
  word at every level, including the L1s and L2s whose share of the word did not change.
- There is no write buffer. Every write waits for both 16-bit SRAM writes (10 cycles in simulation).
- Outside the brick, `tb/tb_pe_cache_hier.sv` drives the hierarchy's CPU port directly, and
  `tb/tb_pe_mem.sv` and `tb/tb_pe_mem_run.sv` drive it from the 32-bit CPU (`pe_cpu32`). Inside the
  brick, LD and ST drive it from the CPU ([isa.md](isa.md#33-memory-words-sub-opcode-7)), and
  `tb/tb_br_brick.sv` runs one such program. No hit rate has been measured from real programs.

## Area

The revised brick does not yet have an integrated area estimate or a routed footprint. Useful
reference figures, with different measurement bases, are:

| Component | Area (µm²) | Basis |
| --- | ---: | --- |
| `pe_cpu32` | 134,693 | Historical pre-placement Yosys standard-cell estimate for shared-fetch RTL |
| `RM_IHPSG13_1P_64x16_c2` | 15,240 | One 236.8 × 64.36 µm SRAM macro from the pinned CMOS5L PDK LEF |
| `br_efpga` | 89,336 | Standard-cell area attributed to the fabric inside historical `br_bridge_A7`; not a standalone outline |
| `etpu_dual` | 92,888.2 | Standard-cell area from standalone `ETPU_DUAL_S1_1`; includes two sequencers, unlike the target |

The historical Yosys estimates in this document used `synth -flatten`, `dfflibmap` and `abc`
with the CMOS5L typical Liberty, then `stat -liberty`. They exclude SRAM and physical overhead.
Their raw reports were written to `target/tmp/cache_area/` and `target/tmp/doc_area/` and are
not tracked. See [verification](verification.md#fabric-with-the-sram-macro) and
[physical progress](physical_progress.md) for reference runs. Do not sum these figures as a fit
claim: they omit integration logic and do not reserve space for routing, pin access, power or
post-CTS growth. The previous four-Bridge/four-eTPU budget and corner-packing bounds do not apply.

### Floorplan check

Start with the routed CPU footprint and reserve the center. Measure the eFPGA and SRAM outlines
separately, reserving the SRAM halo and its pin-access channel. Measure the single-client eTPU in
its east slot. Verify that all four block footprints, interconnect channels and the four-sided
perimeter I/O corridor fit inside the fixed die. Check pin access and connectivity at the harness
interface along with actual placement, PDN, post-CTS legalization and detailed routing. An area-only
estimate cannot establish fit or signoff.

## Placement rules

The partitioner in `crates/partitioner` places software on this grid. Two rules come from the
hardware:

- A program has at most 64 words, the shared instruction memory of the 32-bit CPU. The assembler
  rejects a longer one.
- Only tiny CPU 0 drives `pins_out` and takes `pins_in` for `IN`. A program that uses `OUT` or
  `IN` therefore has to sit on CPU 0. Two such programs cannot share the grid.

The second rule means one pin-driving program at a time, which most of the examples are. That is
the main limit on how much the grid can run in parallel. Whether to give every CPU a pin bus, or
accept this limit, is undecided ([STATUS](STATUS.md#decisions-to-be-made)).

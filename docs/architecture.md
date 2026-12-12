# Proposed architecture: Matriochki, 32-bit bricks

This document is the proposal for the Matriochki brick and how bricks join: the 32-bit CPU of tiny
CPUs, the bridges, the eTPUs, the cache hierarchy and the area budget. What is built,
verified and still open is tracked in [STATUS.md](STATUS.md).

## Current core

[isa.md](isa.md) defines the core. The numbers below come from
[verification.md](verification.md#recorded-cmos5l-result-30-november-2026).

| Property | Value |
| --- | --- |
| Datapath | 8 bits: two 4-bit slices (`SLICES = 2`) |
| Registers | 8 of 8 bits |
| Instruction memory | 64 words of 16 bits, flip-flops |
| Standard-cell area | 147,467 µm² |

This is the 8-bit tiny CPU datapath. The 32-bit RTL wrapper implements four such byte lanes as one eight-slice core with shared fetch/control; the proposed physical 2 × 2 arrangement is described in [Target](#target).

## Levels

The architecture is described in levels, from 4-bit datapath slices up to repeatable bricks. The RTL may share control across slices; a level in the architecture does not necessarily correspond to a separate instantiated module.

| Level | Unit | Built from | Width |
| ---: | --- | --- | ---: |
| 0 | 4-bit CPU (nibble) | 8 × 4-bit registers and one 4-bit ALU slice | 4 |
| 1 | Tiny CPU | 2 nibbles, joined by the nibble link | 8 |
| 2 | 32-bit CPU | 4 tiny CPUs in a U, joined by the L1 to L3 links | 32 |
| 3 | Brick | 32-bit CPU, 4 eTPUs and 4 bridges, each bridge with an eFPGA | 32 |
| 4 | Matriochki | N bricks plugged together | 32 × N |

Level 0 is a datapath slice; control is shared at level 1 (see
[Tiny CPU as two 4-bit CPUs](#tiny-cpu-as-two-4-bit-cpus)). Counting nibbles, 32 bits is eight
4-bit CPUs: four tiny CPUs of two each.

## Target

Four tiny CPUs form the 32-bit CPU in the middle. Four eTPUs sit at the corners, and four
bridges sit between them. This block is one brick, the unit of [Matriochki](#matriochki).

```text
+---------------+        +---------------+        +---------------+
|   eTPU 1      |<------>| North bridge  |<------>|   eTPU 0      |
+---------------+        +---------------+        +---------------+
        ^                        ^                        ^
        v                        v                        v
+---------------+        +---------------+        +---------------+
| West bridge   |<------>|  32-bit CPU   |<------>| East bridge   |
+---------------+        +---------------+        +---------------+
        ^                        ^                        ^
        v                        v                        v
+---------------+        +---------------+        +---------------+
|   eTPU 3      |<------>| South bridge  |<------>|   eTPU 2      |
+---------------+        +---------------+        +---------------+
```

The pieces:

- **32-bit CPU.** Four 8-bit datapath lanes (eight 4-bit slices) run in lock-step from one program
  counter and one shared instruction memory/decoder in `rtl/pe_cpu32.sv`, which wraps
  `protocol_emulator` with `SLICES = 8`. This is the implemented functional RTL, with shared control. It is
  one core, not a four-core RTL grid. The U-shaped physical placement is a requirement that is not built
  yet ([Physical floorplan requirement](#physical-floorplan-requirement)).
- **Bridges.** Each bridge is an eFPGA with a 64 × 16 SRAM, an arbiter and a small cache on the
  CPU's SRAM client. See [Bridge block](#bridge-block).
- **eTPUs.** Four small tensor units for inference, one per corner. See [eTPU](#etpu).
- **Matriochki.** Bricks plugged together, in the spirit of the LIP6 TSAR project. See
  [Matriochki](#matriochki).
- **Clock.** 96 MHz is the working target: a 10.4 ns period in
  [config.json](../tiny_tapeout/src/config.json) (derived: 96 MHz is 10.417 ns, so 10.4 ns is
  slightly tighter) and `clock_hz` in [info.yaml](../tiny_tapeout/info.yaml). It was chosen
  because it is 2 × 48 MHz, which gives whole-cycle USB bit times (derived: 8 cycles at full speed,
  64 at low speed). It is optimistic. The final number comes from the worst path after place and
  route, and the flow has to be rerun when it changes.

The bridges are internal. The Tiny Tapeout template fixes the pin map, so they cannot have pins
of their own.

## Physical floorplan requirement

This section states the physical layout one brick must meet. It keeps three things apart: the
**requirement**, the **current RTL** and the **physical implementation**. The requirement is not met.
No physical implementation in this repository meets it, and nothing here says that the source
conforms physically.

**Requirement** (the user's current floorplan rule, which supersedes the earlier four-compass layout):

1. Place the 32-bit CPU at the center of the fixed die and route the integrated top flat.
2. Place one composite side block west of the CPU and one east of it. The east block is the mirrored
   counterpart of the west block; do not add north or south bridges.
3. Each side block contains one Bridge/eFPGA and two eTPUs, one above and one below that Bridge.
   First harden the eTPU and eFPGA independently, and harden the Bridge independently, before
   composing a side block. The eTPUs are not four corner placements around the CPU.
4. Preserve 256 × 16-bit SRAM words per brick. The current `br_bridge` has one 64 × 16 SRAM, so the
   two-side-block implementation must provide four such macros (or an equivalent capacity) and
   define how each side's eTPUs and CPU address the banks. Do not reduce the capacity to make the
   floorplan fit.

| Element | Current RTL | Physical implementation |
| --- | --- | --- |
| Center CPU | `br_brick` instantiates one `pe_cpu32` (`rtl/br_brick.sv`); the core does not have the proposed nibble/tiny-CPU/U hierarchy. | Earlier runs use a rectangular region, not the proposed U. No full-brick routed signoff result exists. |
| West/east side blocks | `br_etpu_grid` still instantiates four standalone `br_bridge`s and four `etpu_dual`s (`rtl/br_etpu_grid.sv:70-146`). There is no composite side-block RTL or west/east mirror mapping. | None. The old north/east/west/south placement experiments are superseded and do not establish fit for this topology. |
| Bridge and eFPGA | Each `br_bridge` includes one `br_efpga`, arbiter and one 64 × 16 SRAM (`rtl/br_bridge.sv`). | `br_bridge` and `br_efpga` have standalone hardening configurations, but their signoff receipts must be checked against the current flow and warnings before reuse. |
| eTPU | `etpu_dual` is instantiated four times as plain instances; no side block wraps a top/bottom pair. | A standalone `etpu_dual` hardening pass is recorded in [physical progress](physical_progress.md); integration into the revised side block is not done. |
| SRAM banks | Four logical 64 × 16 bridge memories currently provide the 256 words. A two-side composite mapping is not implemented. | Prior placements are provisional SRAM placements, not placed side-block macros. |
| Flat top-level routing | The RTL does not define a routing strategy. The flow keeps synthesis hierarchy (`SYNTH_HIERARCHY_MODE: keep`, `tiny_tapeout/src/config.json:38`); that is not evidence of flat routing. | Not defined or checked for the revised topology. |

The opt-in [rotation pin contracts](../scripts/librelane/rotatable/README.md) apply to the superseded
four-compass experiment; they are not the west/east mirror contract. The side-block pin mapping and
SRAM-bank arbitration must be specified and tested before enabling mirrored macro placement.

The new side-block shape, macro outlines and SRAM placement plan still need to be measured against
the fixed die. The [Floorplan check](#floorplan-check) and earlier compass-layout experiments are
not substitutes for a two-side-block placement, timing, routing, DRC and LVS pass.

### CPU-first placement experiment

The incremental diagnostic flow in [`scripts/librelane/staged/`](../scripts/librelane/staged/README.md)
starts with the real 32-bit CPU and cache hierarchy in a central region, then adds West bridge,
then the adjacent NW `etpu_dual`, then enables all four bridges and four eTPUs. On 2026-12-10,
all four builds passed detailed-placement checks and reported zero power-grid violations.
The all-block build measured 769,612 µm² of instances, including four unchanged 64×16 SRAM macros.

This is separate diagnostic RTL, not a new submission top. The first three stages keep the same
CPU and West regions; the all-block capacity test repacks the bridges into provisional side
regions. Its CPU region is rectangular, not U-shaped, and its standard-cell regions are not
rotated hardened macros. These results do not establish the required compass layout, timing,
routed fit, DRC, or LVS. See [the run evidence and limits](../scripts/librelane/staged/RESULTS.md).
No general impossibility or SRAM-reduction requirement follows from the earlier corner rectangles.

On 2026-12-11, separate saved-state replays on the **production submission top** also passed
power-grid checks and detailed placement after correcting missing SRAM views, placement and PDN
settings. CTS only passed with an experimental diamond-legalizer wrapper; post-CTS timing repair
still failed legalization after inserting 7,472 hold buffers. These are provisional SRAM placements
and a rectangular CPU fence, not rotated bridge/eTPU macros or the required U. A new standalone
bridge attempt with rotation-aware pins also failed post-CTS legalization. See
[physical progress](physical_progress.md) for exact run evidence and limits.

Keep 256 bridge SRAM words per brick while improving block shape, pin access, placement and routing.
The installed PDK's smallest shipped SRAM footprint is the existing `RM_IHPSG13_1P_64x16_c2`;
restricting its logical address range would not shrink that physical macro.

### Evidence and limits

The physical runs are in `target/librelane/runs/`, which `scripts/librelane/runs` links to. That
folder is gitignored.

- Six full-brick runs at 10.4 ns on the 1724.16 × 710.64 µm die: `TT_FLAT_5`, `TT_FLAT_6`,
  `TT_FLAT_7`, `TT_FLAT_8`, `TT_FLAT_9` and `TT_FLAT_AREA1`. Placement density is 85% in all of them
  except `TT_FLAT_9`, which is 78%. Each run reports DPL-0033 (detailed placement checks) in its
  `flow.log` and `error.log`.
- RSZ-0062 (setup violations left after post-CTS repair) is in the `flow.log` of `TT_FLAT_5`,
  `TT_FLAT_7` and `TT_FLAT_AREA1`, and not in `TT_FLAT_6`, `TT_FLAT_8` or `TT_FLAT_9`.
- In `TT_FLAT_5` the order is: PDN-0233 in the power-grid steps 21 and 22, and the flow continues; RSZ-0062
  in step 39 (post-CTS resizer, `flow.log` line 216); DPL-0033 after it (`flow.log` line 220).
- The last steps reached are CTS (`TT_FLAT_6`, step 35) or post-CTS repair (steps 37 and 39). No run
  reached a DRC, LVS or streamout step, and none ran routing. This checkout has no DRC or LVS result
  for the full brick.
- Model checks that exist: the simulation benches in `tb/`, and the exhaustive comparison of the Spade
  and SystemVerilog ALU over 4,096 inputs in `spade/test/tb_alu.sv`. This revision did not run them.
  The simulation figures in this document come from earlier runs.
- Limits: the bridge and eTPU are not hardened as rotated macros, so no flow checks the rotations. The
  clock and density are configured but not validated by a passing run. Hit rates and timing at 96 MHz
  are not measured. No area or timing figure in this document is a signoff number.

## Matriochki

The brick is the unit that repeats. Plugging bricks together widens the CPU and adds eFPGA and
eTPU capacity, because every brick brings its own:

| Bricks | CPU width | eTPUs | Bridges, each with an eFPGA | Bridge SRAM words |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 32 | 4 | 4 | 256 |
| 2 | 64 | 8 | 8 | 512 |
| N | 32 × N | 4 × N | 4 × N | 256 × N |

The figures are derived from the brick: four eTPUs, and four bridges with a 64 × 16 SRAM each.

The join is at the brick edge. One ASIC is one brick, and a PCB can carry several bricks to scale.
On a technology that can join bricks on silicon instead, the same edge join would make a many-core
array in which each core is a brick, and such an array could serve as an inference GPU. The edge
signals are not designed yet. What a join must carry follows from the grid links:

- The carry, shift, zero and flag wires of a link (8 wires, see [Grid routing](#grid-routing))
  cross the brick edge, so the carry chain runs through all bricks in one EX cycle. That extends
  the path that already decides the clock (see [Grid routing](#grid-routing)).
- The chain is lock-step, so the bricks need a common clock. Each brick's shared instruction memory
  must also be loaded.
- Whether a bridge or an eTPU at a brick edge is shared with the neighbouring brick is open.

Two constraints apply now:

- The Tiny Tapeout template exposes 24 user I/O pins, and the datasheet already uses all of them
  (program load, `pins_in`, `pins_out`, pc and trap). A join cannot go on that pin map.
- Current component estimates are below the 85%-density area budget, but they mix synthesis estimates,
  a measured bridge block and SRAM macro area. They do not establish that the integrated brick fits;
  that requires a matched place-and-route run. The submitted Tiny Tapeout design wraps the full brick
  (`br_brick`), not the core alone. The full-brick place-and-route runs listed in [Area](#area) did not pass.

## Bridge block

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

An eTPU is a small tensor unit for inference. It is a matrix multiplier with a sequencer around
it. The first version is meant to fit a brick corner; the [Floorplan check](#floorplan-check) tests the synthesised size against one corner layout. Its area and timing come from the
an older standalone run of one eTPU; its timing and area predate the current input-register and
configurable-accumulator RTL. See [Area](#area) for the basis of the available area figures.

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
| Memory | none of its own. Reads and writes go through a bridge | design rule: the SRAM is reachable only from the bridge next to it |
| Peak array rate | 4 MACs and 8 arithmetic ops per cycle; 768 MOPS at 96 MHz | arithmetic peak, derived; not the sequencer's sustained rate |

The eTPU registers `op` and `op_data` at its input; operations take effect one cycle after sampling,
including a one-cycle delay from a `READ` operation to `out_valid`. The Rust model matches this
cycle by cycle. `ACC_W` is configurable from 8 to 32 bits and defaults to 32; the parameter passes
through `etpu_dual` and `br_etpu_grid` to every matrix unit. Results remain zero-extended to 32 bits
at the eTPU interface.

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

Yosys estimates by the method in [Area](#area), in µm², macro excluded:

| Block | Area (µm²) | Flops |
| --- | ---: | ---: |
| `etpu_dual` | 56,722.113000 (historical) | 415 |
| `br_etpu_grid`, flattened | 541,840.546800 | 5,056 |

## Grid routing

The four tiny CPUs are to sit in a U (the requirement in [Physical floorplan requirement](#physical-floorplan-requirement); not built). CPU 0 holds bits 7:0, CPU 1 bits 15:8, CPU 2 bits 23:16 and
CPU 3 bits 31:24. The open side of the U faces the W bridge, and the top, right and bottom
sides face the N, E and S bridges. The space between the CPUs is free for bridge wiring.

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

The functional 32-bit RTL (`pe_cpu32`, `SLICES = 8`) ripples the carry through eight nibble slices
in one EX cycle, with the zero reduction and flag return in the same cycle. The default 8-bit core
(`SLICES = 2`) ripples through two. The proposed U-shaped placement and its combined path have not
been placed and routed, so timing at the 96 MHz target is unverified.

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
- Control is shared, so in the current RTL a nibble is a datapath slice, not a CPU that runs a program
  alone. The requirement that a nibble is a 4-bit CPU is in
  [Physical floorplan requirement](#physical-floorplan-requirement); the RTL does not meet it. To use
  the 4-bit CPU as a self-contained cascadable block, each nibble would need its own decoder, program
  counter and instruction memory: eight independent program memories instead of the one shared memory in `pe_cpu32`. This is not the
defined design: all slices use the same PC and instruction stream, with shared control.

## Cache hierarchy

The bridge SRAMs are the only data memory, so every cache level holds data read from them.
Instruction memory is separate: the functional 32-bit core has one shared 64-word instruction memory;
it is not part of the L1/L2/L3 data-cache hierarchy.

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
  four bridges. Every extra line adds to the totals in [Area](#area).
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

Figures are in µm². "Measured" means it came out of the flow. "Yosys estimate" means standard-cell
area after Yosys synthesis and mapping to the CMOS5L typical liberty
(`sg13cmos5l_stdcell_typ_1p20V_25C.lib`), before placement and routing. "Derived" means arithmetic
on measured, estimated or sourced numbers. "Assumed" means a guess to be replaced.

Yosys estimates come from `synth -flatten`, then `dfflibmap` and `abc` with that liberty, then
`stat -liberty`. They are cell area before placement: no buffering, clock tree, fill or routing.
The macro is read as a blackbox from the lint stub `scripts/lint_stubs/RM_IHPSG13_1P_64x16_c2.sv`,
so it is excluded. The raw reports were written to the untracked scratch directories `target/tmp/cache_area/`
(`br_cache`) and `target/tmp/doc_area/` (`br_bridge`, `etpu_dual`, `br_etpu_grid` and the grid hierarchy).
Both are empty in this checkout, so these figures cannot be rechecked from the raw reports.

| Item | Estimate | Basis |
| --- | ---: | --- |
| Placement-density area budget at 85% | 1,026,945 | derived: 0.85 × 1,208,170 (8 × 4 core area) |
| One tiny CPU, standard cells | 147,467 | measured, 30 November 2026 run (LibreLane 3.1.0.dev4, historical) |
| Instruction memory flops in one CPU (64 × 16) | about 50,176 | derived: 1,024 × 49 µm² (mapped average) |
| Instruction memory SRAM in one CPU (64 × 16) | 15,240 | from the pinned CMOS5L PDK LEF (236.8 × 64.36 µm; [verification.md](verification.md#sram)) |
| One tiny CPU, SRAM instruction memory | about 112,531 | derived: 147,467 − 50,176 + 15,240. Upper bound, since the read mux stays |
| `pe_cpu32`, shared-fetch RTL | 134,693 | Yosys estimate, standard cells; pre-placement |
| Four tiny CPUs, flop instruction memory | 589,868 | historical per-CPU estimate × 4; replicated-fetch scenario, not the current RTL |
| Four tiny CPUs, SRAM instruction memory | 450,124 | historical per-CPU estimate × 4; replicated-fetch scenario, not the current RTL |
| Four bridge SRAMs (64 × 16) | 60,960 | derived: 4 × 15,240, same datasheet |
| One bridge, standard cells (fabric, eFPGA client, arbiter, 2-line cache, SRAM glue) | 120,649 | measured: run `br_bridge_A7`, LibreLane 3.1.0.dev8, PDK `e73adb40`, real SDC, excludes fill and the macro ([verification.md](verification.md#fabric-with-the-sram-macro)) |
| Four bridges, standard cells | 482,596 | derived: 4 × 120,649 |
| One eTPU | 54,013 | historical measured area for standalone `etpu`, without `etpu_port`; not representative of current RTL ([verification.md](verification.md#etpu-hardening)) |
| Four eTPUs | 216,052 | historical; derived: 4 × 54,013 |
| One bridge cache, `br_cache` with 2 lines | 8,509 | Yosys estimate, not post-route. See [Bridge cache](#bridge-cache) |
| One bridge cache, placed in `br_bridge_A7` | about 11,088 | measured, attributed per block by `scripts/librelane/br_bridge_block_map.py`; already inside the 120,649 above |
| One `etpu_dual` (one `etpu`, two `etpu_port`s) | 56,722.113000 (415 flops) | historical; Yosys estimate, macro excluded, not in the totals. See [eTPU](#etpu) |
| `br_etpu_grid` (four bridges and four `etpu_dual`s) | 541,840.546800 (5,056 flops) | Yosys estimate, macro excluded, not in the totals. See [eTPU](#etpu) |
| Grid cache hierarchy, `pe_cache_hier` at 1/2/4 lines | 58,868 | Yosys estimate, not in the totals. See [Grid hierarchy](#grid-hierarchy-l1-l2-l3) |

`pe_cpu32` is synthesized as one eight-slice core with shared PC, decoder and instruction memory.
Its 134,693 µm² Yosys estimate is for this shared-fetch RTL, before placement and routing.

The measured bridge run uses the real SRAM macro and a real SDC (`scripts/librelane/br_bridge.sdc`).
Its 120,649 µm² already include the arbiter and the cache, so they are not added again. The block
map attributes about 89,336 µm² (about 74%) to the fabric, 11,088 to the cache, 8,310 to the arbiter
and 5,255 to the bridge glue; the rest is well-tap cells. About 19,893 µm² of the measured area is
timing-repair buffers (967 of them hold buffers).

The earlier Yosys bridge figures (69,454, 79,099, 69,934 and 79,499 µm²) are pre-placement estimates.
They move by a few hundred µm² with how the design is read, so they are not comparable to the
measured 120,649 µm².

The older replicated-fetch arithmetic is retained only as a reference; it does not describe the
implemented CPU or predict brick fit. A component estimate for the current design is:

| Component | Area (µm²) | Basis |
| --- | ---: | --- |
| `pe_cpu32` | 134,693 | Yosys estimate, shared-fetch RTL |
| `br_etpu_grid` | 541,841 | Yosys estimate, four bridges and four eTPUs; SRAM macros excluded |
| Four bridge SRAM macros | 60,960 | 4 × 15,240 from the pinned PDK LEF |
| `pe_cache_hier` (1/2/4 lines) | 58,868 | Yosys estimate |
| **Estimated total** | **796,362** | derived sum of the components above |
| **85%-density area budget** | **1,026,945** | derived: 0.85 × 1,208,170 |
| **Estimated margin to budget** | **230,583** | derived; not a routed-area margin |

This estimate uses mixed methods and omits physical integration effects, including routing and
placement/timing repair. It suggests the current blocks may fit the area budget, but does not prove
that the brick fits. Only a matched place-and-route run can establish that. In the local full-brick runs at 10.4 ns
(`TT_FLAT_5` to `TT_FLAT_9` and `TT_FLAT_AREA1`; 85% density, except 78% in `TT_FLAT_9`), none passed.
Each fails the detailed placement check DPL-0033. In `TT_FLAT_5` the post-CTS repair step logs RSZ-0062
(setup violations it could not repair) before DPL-0033. No run reached DRC or LVS. The evidence and
limits are in [Physical floorplan requirement](#evidence-and-limits). The runs are in
`target/librelane/runs/`, which `scripts/librelane/runs` links to, and are gitignored. The older replicated-fetch
totals below remain as comparison, not as the current design estimate:

| Replicated-fetch scenario | Four CPUs | Four bridge SRAMs | Four bridges | Four eTPUs | Total | Over 85% budget |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Flop instruction memories | 589,868 | 60,960 | 482,596 | 216,052 (historical) | 1,349,476 | 322,532 |
| SRAM instruction memories | 450,124 | 60,960 | 482,596 | 216,052 (historical) | 1,209,732 | 182,788 |

Those totals multiply older per-CPU area by four and use a historical standalone eTPU area that
excludes `etpu_port`; they also omit the grid cache hierarchy and operand ports. They are not a
place-and-route result and do not establish a current fit conclusion.

The current Tiny Tapeout development target is 85% placement density and a 10.4 ns clock period;
these values are configured but have not been validated by a fresh hardening run. An SRAM instruction
memory would use a registered read and add a fetch cycle. The default bridge uses `N_LUT = 4`; size
and the tile area allocated to the brick remain design choices.

The implemented `pe_cpu32` shares its PC, decoder and instruction memory across the eight slices;
that is the CPU configuration used in the current component estimate.

### Floorplan check

This check tests one layout, the one in [Target](#target): the West and East bridges beside the
32-bit CPU as tall rectangles, with an eTPU in each corner. With the die height H (710.64 µm), a corner of width c and height r leaves
a W/E bridge of height H − 2r. Tall means H − 2r > c, so c·r < H²/8, about 63,000 µm². That is the most
area a corner can have at 100 % utilisation. The synthesised eTPU is about 79,000 µm² (46,860 for the
matrix unit and 15,908 for each of two `etpu_port`s, from a Yosys report whose files are not in this
checkout). It
does not fit a tall corner at any utilisation. A Yosys mapping of the same RTL gives about 17 % less
with `ACC_W = 16`, which is still above the bound. The layout is therefore open. Either the W/E
bridges are wide, which the same arithmetic allows, or the eTPU is cut to about 54,000 µm² of cells at
85 % density. That cut is a design change, not a flow setting.

The check is arithmetic on one layout. It does not prove that every layout is impossible. The old
bridge outline of 290 × 401.4 µm (die area of run `br_bridge_B7`, 290000 × 401400 DBU at 1000 DBU per
µm, `target/librelane/runs/br_bridge_B7/26-odb-customioplacement/odb-customioplacement.log`) makes
landscape corner slots incompatible with an eTPU rotated by 90 or 270 degrees, per the physical check.
That rules out that combination with that outline only. An alternative bridge shape is under
investigation, and its fit is not established. The requirement is in
[Physical floorplan requirement](#physical-floorplan-requirement).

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

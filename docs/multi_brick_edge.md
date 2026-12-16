# Multi-brick cascade edge: digital connector contract

`br_cascade_edge` is an opt-in, synthesizable boundary adapter for the existing
`br_brick` / `pe_cpu32` cascade. It packages the existing eight signals between
adjacent bricks into fixed-direction vectors and supplies the endpoint tie-offs.
It is **not** a serializer, pad cell, voltage translator, isolation circuit, or
board-qualified interface. The opt-in `br_cascade_chain` now instantiates it beside
real bricks; no canonical CPU, brick, Tiny Tapeout or FPGA top is changed.

The nested architecture is unchanged: brick -> 32-bit CPU -> four byte datapaths
-> eight nibbles. The adapter sits beside a brick, not inside a replacement CPU.
See the [architecture](architecture.md#cascade-bricks-as-a-longer-cpu),
[generic rules](../coding_rules/generic_rules.md), and
[SystemVerilog rules](../coding_rules/systemverilog_rules.md).

## Implemented logical allocation

Here, lower and upper refer to numerical significance, not board orientation.
For a 64-bit pair, the lower brick holds bits 31:0 and the upper holds bits 63:32.
Attach one [adapter](../systemverilog/rtl/br_cascade_edge.sv) to each brick's public
cascade ports. Its `HAS_LO` and `HAS_HI` parameters must match that brick's
parameters; there is no runtime topology discovery or mismatch detector.

Connect the two adapters as follows:

```text
lower.hi_tx[3:0] ----------------> upper.lo_rx[3:0]
lower.hi_rx[3:0] <---------------- upper.lo_tx[3:0]
```

The following is a logical connector allocation, **not physical package or
connector contact numbers**. Each row needs its own simultaneous signal
conductor if exported off-chip using this parallel contract.

| Channel | Source port on lower/upper brick | Destination port | Adapter vector bit |
| --- | --- | --- | --- |
| U0 | lower `carry_hi_out` | upper `carry_lo_in` | lower `hi_tx[0]` -> upper `lo_rx[0]` |
| U1 | lower `zero_hi_out` | upper `zero_lo_in` | lower `hi_tx[1]` -> upper `lo_rx[1]` |
| U2 | lower `shl_hi_out_f` | upper `shl_lo_in_f` | lower `hi_tx[2]` -> upper `lo_rx[2]` |
| U3 | lower `shl_hi_out_q` | upper `shl_lo_in_q` | lower `hi_tx[3]` -> upper `lo_rx[3]` |
| D0 | upper `shr_lo_out_f` | lower `shr_hi_in_f` | upper `lo_tx[0]` -> lower `hi_rx[0]` |
| D1 | upper `shr_lo_out_q` | lower `shr_hi_in_q` | upper `lo_tx[1]` -> lower `hi_rx[1]` |
| D2 | upper `flag_c_lo_out` | lower `flag_c_hi_in` | upper `lo_tx[2]` -> lower `hi_rx[2]` |
| D3 | upper `flag_z_lo_out` | lower `flag_z_hi_in` | upper `lo_tx[3]` -> lower `hi_rx[3]` |

Thus upward `[3:0] = {shl_q, shl_f, zero, carry}` and downward
`[3:0] = {flag_z, flag_c, shr_q, shr_f}`. F is the current ALU result;
Q is separate state. Their shift wires are not interchangeable.
Each channel has exactly one driver. There is no direction pin, output-enable
protocol, half-duplex turnaround, or time multiplexing.

### Endpoints and reset

| Position | `HAS_LO` | `HAS_HI` | Absent-side behavior |
| --- | ---: | ---: | --- |
| Standalone | 0 | 0 | Both endpoint tie-offs apply |
| Lowest | 0 | 1 | Low receive ignored; `lo_tx = 0` |
| Interior | 1 | 1 | Both neighbors required |
| Highest | 1 | 0 | High receive ignored; `hi_tx = 0` |

An absent low side supplies `{shl_lo_in_q, shl_lo_in_f, zero_lo_in,
carry_lo_in} = 4'b0010`. An absent high side supplies `{flag_z_hi_in,
flag_c_hi_in, shr_hi_in_q, shr_hi_in_f} = 4'b0000`. Bottom carry is still
selected by the CPU's own instruction/flag logic when `HAS_LO=0`; the tied zero
is not a replacement for that logic.

Unused receive vectors cannot affect the attached brick, including X/Z in
four-state simulation. Absent-side transmit vectors are driven **low**, not
high impedance. Do not wire them to another driver. Present-side vectors pass
through unchanged, including X/Z; an unplugged required neighbor is not detected
or made safe by this adapter.

There is no adapter clock, state, or reset. Connected signals are not clamped
during CPU reset; the adapter remains a combinational connection. The CPU's
existing synchronous reset and instruction-memory loading protocol are retained.

## Timing and coordinated execution

The implemented adapter adds **zero RTL clock cycles**. Synthesis reduces it to
wires and constants. That does not mean zero physical propagation delay.
The existing cascade is synchronous logic evaluated within one EX cycle:

- Carry and the zero prefix travel toward the highest brick.
- The highest brick derives global C/Z and passes them back down; each brick
  captures the same flags for subsequent instructions and conditional branches.
- F shift bits can depend on the incoming carry through the ALU. Shift channels
  cannot be treated as unrelated, already-registered data streams.

Inserting serializers, synchronizers, or edge registers would change this
contract. A narrower link needs a revised CPU evaluation/stall protocol that
holds the relevant operands and coordinates completion across every brick.
That protocol, its buffering, and its latency are **not implemented** here.
Slowing a clock alone does not turn serial samples into simultaneous inputs.

Every brick needs the same program image, aligned pipeline phase, coordinated
clock/reset release, and consistent control flow. `WAIT` and pin-dependent
branches require consistent condition inputs. Each brick still owns its own
instruction memory, data SRAM, and arbiter. Different LD/ST response latencies
or independent SRAM contention can break lockstep; this edge supplies no global
stall, resynchronization, trap broadcast, error recovery, or clock-domain crossing.
The original edge integration tests use arithmetic/shift programs with idle
memory clients. The new chain tests additionally expose unequal memory latency
and check fail-stop detection, **not** successful general memory lockstep.

## Opt-in same-clock fail-stop chain

[`br_cascade_chain`](../systemverilog/rtl/br_cascade_chain.sv) instantiates
`BRICKS` real `br_brick` modules (default 2, supported precondition `BRICKS >= 1`)
and their edge adapters. Rank 0 is the least-significant word. One clock, one
synchronous active-low reset, one instruction-loader port and one `pins_in` bus
are broadcast. Each rank retains its own SRAM, arbiter, fabric and accelerator;
its fabric configuration and external inputs remain independently accessible.
`SRAM_HOST` is deliberately disabled so an independent host reset cannot keep a
writer running after an abort. The arithmetic link remains exactly four wires
in each direction, without added registers or serialization.

[`br_cascade_supervisor`](../systemverilog/rtl/br_cascade_supervisor.sv) implements
only the control that the current public API supports:

- Unequal public fetch PCs or any registered CPU trap drive the **common**
  `brick_rst_n` low. Every brick resets on the next rising edge. There is no
  gated clock and no attempt to freeze a clock while waiting for its SRAM.
- On that same edge the supervisor latches `fault`, `fault_desync`, the
  `fault_trap` rank mask, and the pre-reset PC / trap-PC / trap-word vectors.
  Both causes can be recorded together. Rank 0 occupies the low field.
- The first snapshot is sticky and reset remains asserted until **external**
  `rst_n` is sampled low. An internal abort does not erase the snapshot.
  The ordinary `pc`, `pins_out`, `trap`, fabric configuration and accelerator
  state reset; examine `fault_*`, not the now-cleared CPU trap, for diagnostics.
- Instruction memory is still not reset. Load the complete common image while
  held reset and release only after loading. SRAM contents also survive reset;
  reset cancels clients, not previously committed writes.

This is **abort/restart supervision, not a memory-stall coordinator**. It detects
PC divergence after the divergent edge, cannot prove equal pipeline/EX state
from equal fetch PCs, cannot detect every data mismatch, and cannot roll back
stores or other side effects. A registered trap likewise becomes visible only
after its trapping edge. A same-PC trap or memory access on another brick may
already have side effects. Do not use this wrapper to claim precise distributed
traps, atomic cross-brick stores, recovery, or general lockstep. A fault requires
software/operator reinitialization, including any affected SRAM data.

### Required core interface: proposal to the parent owner, not implemented

Inspection at `c6b57e0` finds **no public pipeline hold** in either `pe_cpu32` or
`br_brick`; the latter also hides the CPU memory handshake. Wiring reset is not
a substitute. The minimal integration belongs in these currently unmodified
files:

| File | Required change |
| --- | --- |
| `systemverilog/rtl/protocol_emulator.sv` | Opt-in `CASCADE_SYNC` (default off), input `cascade_advance`, output `cascade_ready`, and pre-edge `cascade_trap_pending` plus its PC/word. Gate all architectural and pipeline updates, including the existing nibble `.run(!trap)` input, with the common advance. |
| `systemverilog/rtl/pe_cpu32.sv` | Pass that parameter and the control/status ports through to the core. |
| `systemverilog/rtl/br_brick.sv` | Expose/pass those CPU ports without stopping the SRAM client, arbiter, fabric or accelerator clocks. Keep reset cancellation for all clients. |

Proposed common port spelling and widths at all three layers:

```systemverilog
parameter bit CASCADE_SYNC = 1'b0
input  logic        cascade_advance
output logic        cascade_ready
output logic        cascade_trap_pending
output logic [5:0]  cascade_trap_pc
output logic [15:0] cascade_trap_word
```

With `CASCADE_SYNC=0`, ignore `cascade_advance` and preserve the standalone
cycle behavior. Existing instantiations should explicitly tie advancement high
and terminate unused status outputs to retain warning-fatal lint cleanliness;
those core-owner call-site updates are not made here. Shared `rst_n` remains
the abort/reset input, so no separate asynchronous stop or clock gate is needed.

Required semantics (a mere `else if (!hold)` around the current core is wrong):

1. `cascade_ready` must be computed independently of `cascade_advance` and mean
   this EX instruction can complete. The coordinator uses the AND of all ranks'
   readiness and vetoes advancement on any pending trap. WAIT/pin conditions and
   DLY service need explicit readiness semantics, not only LD/ST readiness.
2. While architectural state is frozen, request acceptance and memory response
   service must continue. Track acceptance exactly once and **buffer each
   response/data until common advancement**. The current `mem_rsp_valid` is a
   pulse with no backpressure; freezing `mem_inflight` or ignoring that pulse
   loses transactions or deadlocks. Do not repeat a store while held.
3. Hold PC, IF/ID/EX/MEM/WB latches, register writes, Q, flags, output pins and
   forwarding sources coherently. The core already controls the nibble's `run`
   input, so no new nibble test hook is required. Local service counters may run
   only according to the agreed WAIT/DLY semantics. Leave IMEM programming usable
   under reset.
4. A pending trap must be visible **before** the common commit edge, with a
   defined older-WB/side-effect policy. Current registered `trap` is too late for
   precise global trap handling. Shared reset must cancel buffered responses and
   in-flight operations, but cannot undo already accepted halfword writes.

The first opt-in implementation should retain default standalone cycle traces
and add asymmetric response/ready tests, one-cycle response capture during a
long hold, no duplicated halfword stores, traps concurrent with another rank's
memory operation, and reset during each transaction phase. Only after that API
exists can this workstream replace fail-stop behavior with a genuine readiness
barrier without modifying overlapping core files. Generated/source mirrors and
canonical tops remain the parent owner's responsibility.

## Pin budget and Tiny Tapeout limits

One adjacent pair requires **eight simultaneous signal conductors**, four each
way. Each end brick uses eight signal pins for its one neighbor; an interior
brick uses **16 signal pins** for two neighbors. These counts exclude clock,
reset, programming, application I/O, power, and ground/return contacts. They are
not a complete connector pin count. The mapping neither chooses contact
positions nor specifies a PCB connector footprint or package pad assignment.

The current Tiny Tapeout wrapper does not expose this adapter or enable a brick
cascade. In its default run mode all 24 user pins already have roles:

| Existing role | Signal pins |
| --- | ---: |
| `ui_in[7:0]` application input (loader data in load mode) | 8 |
| `uo_out[7:0]` selected output | 8 |
| `uio[0]` load control | 1 |
| `uio[7:1]` PC and trap | 7 |
| Total | 24 |

Keeping those roles while adding one parallel neighbor would require **32
simultaneous user-signal roles**, not 24; two neighbors would require 40.
The wrapper's optional serial SRAM host mode already reallocates some `uio`
roles; those pins are not otherwise free. It is a different protocol, not a
cascade serializer. A future TT cascade mode would have to explicitly give up
or multiplex existing roles, provide a programming/debug plan, and meet timing.
No such TT integration or physical pin allocation is delivered by this adapter.

## Off-chip electrical work: unimplemented and unvalidated

The RTL contract above is suitable for same-die synchronous connections subject
to static timing analysis. Exporting it off-chip additionally requires all of
the following; none is established by the functional tests:

- Pad supply domains, input thresholds and output drive, permitted voltage
  levels, level shifters, ESD protection, and power-off injection/back-powering
  behavior. A logic 0/1 in simulation is not a voltage specification.
- A common reference and engineered ground/return paths, power distribution,
  decoupling, ground-bounce control, and any required isolation. No ground count
  or placement has been selected.
- Clock distribution/skew, coordinated reset release, setup/hold constraints,
  pad/package/board delay, and the complete carry-up/flag-down round-trip budget.
  Both maximum-delay setup and minimum-delay hold checks are needed. The
  project's 10.4 ns target is **not evidence of off-chip timing closure**.
- Package and connector parasitics, PCB geometry/impedance/loss, crosstalk,
  loading, termination, slew control, reflections, and EMI. No trace length,
  termination value, or safe board clock rate is specified.
- Board bring-up and measurements across voltage, temperature, loading and
  reset/power sequences, including signal integrity and timing margin.

No multi-brick layout, extracted timing, IBIS/SPICE channel model, PCB routing,
voltage measurement, or hardware test accompanies this change. Endpoint
constant drive is not electrical isolation or hot-plug protection.

## Board availability gate (not a board implementation)

The existing single-board `fpga/build.tcl` names `xc7a35ticsg324-1L`, and
`fpga/arty_a7.xdc` assigns LVCMOS33 pins for that existing top. Neither file
assigns a cascade connector. Reusing those names or an eight-bit Pmod bus does
not establish a safe cross-board voltage, return-path or timing contract.
No new pin assignment, I/O delay, termination, cable length, or clock frequency
is invented here.

The new read-only gate can establish prerequisites without programming anything:

```sh
shellcheck fpga/check_cascade_board.sh
tclsh fpga/test_cascade_inventory.tcl
VIVADO=/absolute/path/to/vivado sh fpga/check_cascade_board.sh tools
# After obtaining real exact target identifiers and a reachable hw_server:
sh fpga/check_cascade_board.sh hardware
```

`VIVADO` defaults to `vivado`; `CASCADE_PART` defaults to the existing part above
and must match an installed part exactly. Hardware mode additionally requires
`CASCADE_HW_SERVER`, `CASCADE_HW_TARGET_LO`, `CASCADE_HW_TARGET_HI` and
`CASCADE_DEVICE_PART`. The last is the exact expected JTAG device `PART` value,
not an assumption that JTAG identifies the full package/speed grade. Supply
actual exact target strings, not globs: the two targets must differ and each
must contain exactly one matching-device-part device. Board identity and
compatibility with `CASCADE_PART` still require the physical board documentation. It never selects the first
available target, creates a bitstream or calls `program_hw_devices`.

Each invocation has a 60-second Vivado deadline and writes `inventory.log` and
`status.txt` under `target/fpga/cascade_inventory/`. `status.txt` starts BLOCKED,
so an old AVAILABLE verdict cannot survive a new failed check. Missing tools,
parts, targets or an absent expected verdict fail the gate. A successful result
means **availability only**. Tcl unit tests mock Vivado commands to exercise
selection/error handling and are explicitly not hardware evidence.

In this workstream's environment `vivado` is absent, `/dev/serial/by-id` is absent,
and `lsusb` lists no identifiable Digilent/FTDI Arty device. This is not a remote
JTAG inventory; no reachable hardware server or exact target identifiers were
provided. Before hardware integration the parent still needs board revisions,
schematics and actual target identity, a connector/contact/return allocation,
clock/reset topology, pad voltage compatibility and power sequencing, plus
max/min I/O delays and measured/closed round-trip timing. Cross-board supervisor
control would need its own defined transport: the eight arithmetic wires do
**not** carry readiness, trap or reset coordination.

## Reproducible validation

Run from the repository root:

```sh
shellcheck scripts/check_multi_brick_edge.sh
sh scripts/check_multi_brick_edge.sh
cargo xtask sv-check
```

The [focused gate](../scripts/check_multi_brick_edge.sh) requires Icarus Verilog
(`iverilog`, `vvp`), Verilator, Yosys, and `timeout`. It also requires the project's
PDK functional SRAM files `RM_IHPSG13_1P_64x16_c2.v` and
`RM_IHPSG13_1P_core_behavioral.v` under
`target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog`; see
[development setup](development.md). It fails if tools/models are missing,
a command fails, a diagnostic contains `warning`/`sorry`, or simulation lacks
its standalone `PASS` verdict. Every tool invocation has a 120-second deadline.
Tool versions, logs, and synthesized adapters/supervisors are written to
`target/multi-brick-edge/`. The focused gate is separate from,
not automatically registered in, the existing full `sv-check` suite.

- [`tb_br_cascade_edge`](../systemverilog/testbench/rtl/tb_br_cascade_edge.sv)
  tests all 65,536 binary combinations of the 16 driven bits, plus X/Z cases,
  for each of the four topology parameter combinations. It checks before and
  after a rising edge to reject added cycle latency. All four synthesized
  netlists replay the same checks; Yosys asserts that no cells remain.
- [`tb_br_cascade_standalone`](../systemverilog/testbench/rtl/tb_br_cascade_standalone.sv)
  compares an adapter-connected standalone CPU against direct tie-offs, with
  changing and X/Z unused receives, boundary shift/zero branching, and reset/restart.
- [`tb_br_cascade_integration`](../systemverilog/testbench/rtl/tb_br_cascade_integration.sv)
  runs two real `br_brick` pairs: adapter-connected and directly wired. Public
  PC, output pins and trap checks run every cycle; independently expected output
  sequences check 64-bit wrap/carry, low-only and high-only nonzero results,
  global C/Z branches, and independent F/Q shifts in both directions. The bench
  exercises all eight link channels, endpoint tie-offs and direction, plus reset
  during execution and restart. No private CPU state or production test hook is used.

- [`tb_br_cascade_supervisor`](../systemverilog/testbench/rtl/tb_br_cascade_supervisor.sv)
  tests one, two and three ranks: common release, each rank's unilateral trap,
  PC divergence, simultaneous fault causes, sticky first-fault snapshots, and
  reset priority. The same cases run on Yosys synthesized netlists (`-noabc`:
  generic synthesis, not technology mapping).
- [`tb_br_cascade_chain`](../systemverilog/testbench/rtl/tb_br_cascade_chain.sv)
  exercises one, two and three **real** bricks with balanced LD/ST, all four
  loaded bytes per rank, independent data, reset/restart across 28 memory phases,
  and actual illegal-instruction
  traps. It configures each rank's real eFPGA serial SRAM client in turn and
  sweeps 12 request phases against both CPU LD and ST at disjoint addresses.
  Multi-rank collisions are required to produce sticky PC-desync faults;
  noncolliding phases must complete. No private hierarchy, forced signal, fake
  brick or replacement SRAM is used. This deliberately validates the present
  limitation, not successful execution under unequal stalls.

The SRAM models are functional, and the SRAM lint model is only a port stub.
The tests do not validate physical delay, analog behavior or independent clocks.
The new running three-brick tests do not establish general pipeline lockstep or
board qualification. Run checks with one job and a 2 GiB limit; bounded detached
containers should mount only required source trees, the focused runner, PDK model
directory read-only, and their artifact directory writable, not the full workspace.

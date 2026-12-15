# Multi-brick cascade edge: digital connector contract

`br_cascade_edge` is an opt-in, synthesizable boundary adapter for the existing
`br_brick` / `pe_cpu32` cascade. It packages the existing eight signals between
adjacent bricks into fixed-direction vectors and supplies the endpoint tie-offs.
It is **not** a serializer, pad cell, voltage translator, isolation circuit, or
board-qualified interface. No production wrapper instantiates it yet.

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
The directed integration tests deliberately use arithmetic/shift programs with
idle memory clients, not a general distributed-memory execution protocol.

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
its standalone `PASS` verdict. Tool versions, logs, and synthesized adapters
are written to `target/multi-brick-edge/`. The focused gate is separate from,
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

The SRAM models are functional, and the SRAM lint model is only a port stub.
The tests do not validate physical delay, analog behavior, independent clocks,
unequal memory stalls, or a running chain of three or more bricks. Interior
adapter mapping is exhaustively tested in isolation, not board-qualified.

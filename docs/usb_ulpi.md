# Standalone FS/LS ULPI frontend

[`usb_ulpi_fs_frontend`](../systemverilog/rtl/usb_ulpi_fs_frontend.sv) is a
standalone, 8-bit SDR ULPI packet transport for an externally configured,
normal-operating full-speed or low-speed PHY. It is **not a USB controller** and
is not connected to the Brick, a top-level module, physical pins, or a clock-domain
crossing. The [Veryl source](../veryl/src/usb_ulpi_fs_frontend.veryl) is a generated
counterpart of the authored SystemVerilog; change the RTL and regenerate it rather
than editing the generated file. Follow the [coding rules](../coding_rules/README.md).

[`usb_ulpi_fs_packet_buffer`](../systemverilog/rtl/usb_ulpi_fs_packet_buffer.sv)
instantiates that real frontend and adds two packet slots in each direction,
complete-packet TX staging, elastic RX delivery, and backpressured TX results.
It is a standalone **same-clock buffering/controller layer**, not a USB transaction
controller or CDC. The frontend's interface below remains unchanged; the wrapper's
separate application interface is described under [Packet buffer](#packet-buffer).

The optional [`usb_ulpi_fs_cdc_link`](../systemverilog/rtl/usb_ulpi_fs_cdc_link.sv)
now composes that unchanged buffer with concrete FS/LS peripheral PHY setup and
controller-facing CDC channels. See [Opt-in configured CDC link](#opt-in-configured-cdc-link).
It is not connected to a canonical top, CPU, Brick, or physical harness.

## Clock, reset, and PHY interface

All interfaces use the running **60 MHz ULPI clock**, including low-speed USB.
Inputs and receive strobes are sampled on its rising edge; `tx_done` and its status
are registered outputs. There are no internal clock-domain synchronizers.

| Port | Direction | Contract |
| --- | --- | --- |
| `clk` | Input | Running ULPI clock. All state changes use its rising edge. |
| `rst_n` | Input | Synchronous, active-low state reset; also gates bus drive and receive strobes while low. |
| `ulpi_data_i[7:0]` | Input | Data sampled from an external bidirectional pad. |
| `ulpi_data_o[7:0]` | Output | Link data to that pad; `00` when idle. |
| `ulpi_data_oe` | Output | Pad output enable. High only when the link owns the bus outside turnaround/reset. |
| `ulpi_dir` | Input | PHY ownership indication; immediately overrides link output enable and `ulpi_stp`. |
| `ulpi_nxt` | Input | PHY TX acceptance or RX data-versus-command indication. |
| `ulpi_stp` | Output | One-cycle TX termination indication while the link owns the bus. |

Connect the three data signals through an external bidirectional pad, not an
internal tri-state bus. Both DIR transitions exclude a turnaround cycle from
byte/command transfer. The first rising edge after reset release only acquires
DIR. The link drives idle `00` when it owns the bus; it does not stay high-impedance.
Pad delays, clock routing, setup/hold constraints, and physical timing closure
remain integration work.

Reset flushes pending TX/RX work and sticky errors without generating completion
or packet-end events. Coordinate reset with the PHY if a transmission is active;
reset is not a protocol-level abort.

## Transmit interface

| Port | Direction | Contract |
| --- | --- | --- |
| `tx_allow` | Input | Authorizes a **new** packet; has no effect on one already accepted. |
| `tx_valid` | Input | Offers `tx_data` and `tx_last`; acceptance is `tx_valid && tx_ready`. |
| `tx_ready` | Output | Current-cycle byte acceptance capability, subject to ownership and TX state. |
| `tx_data[7:0]` | Input | Full USB PID for the first byte, then raw packet bytes including caller-supplied CRC. |
| `tx_last` | Input | Marks the offered final byte; may mark the PID for a PID-only packet. |
| `tx_abort` | Input | Prevents idle acceptance or requests abort while busy. |
| `tx_busy` | Output | A valid-PID packet is in progress; low during reset. |
| `tx_done` | Output | One-cycle completion indication, unless reset flushes work or the PHY stalls indefinitely. |
| `tx_status[2:0]` | Output | Completion result, meaningful with `tx_done`; values below. |

The PID upper nibble must complement its lower nibble, and the lower nibble must
not be zero. A bad/unsupported PID completes with status 4 without issuing a PHY
command. Other nonzero encodings are transported, not checked for USB packet or
speed-specific legality. The PHY receives `40 | PID[3:0]`, followed by all remaining
bytes unchanged. The command has a mandatory initial cycle before NXT acceptance.

There is one holding byte, **not a packet FIFO**. DATA remains stable during NXT
stalls. For every accepted non-final byte, the source must offer its next byte by
the edge at which the PHY consumes the held byte. Source bubbles during an NXT
stall are allowed; missing that consumption deadline causes underrun. Hold an
offer until acceptance, reset, explicit abort, or an error completion. Do not use
`tx_ready` as a request to begin calculating the next byte.

| Status | Meaning |
| ---: | --- |
| 0 | Successful ULPI handoff; **not** completion on the USB wires. |
| 1 | Explicit abort. |
| 2 | Source underrun. |
| 3 | PHY DIR takeover; no automatic retry or STP. |
| 4 | Invalid PID complement or unsupported zero/NOPID encoding. |

Normal termination is one `00 + STP` cycle. Abort and underrun terminate with one
`FF + STP` cycle, independent of NXT during that stop cycle. Abort is latched during
stalls: the currently held byte (at least the PID) must first be consumed, and no
following source byte is accepted. Abort wins over final-byte completion or
underrun on the byte-consumption edge. An abort first asserted on the STP sampling
edge changes a pending success to status 1 and drives `FF` in that same cycle; it
does not replace an already selected error such as underrun. DIR takeover wins
over abort and suppresses both drive and STP.

The caller must enforce USB scheduling, EOP/inter-packet spacing, and any retry
policy before authorizing another packet. There is no timeout for a PHY that
holds NXT low indefinitely.

## Receive interface

| Port | Direction | Contract |
| --- | --- | --- |
| `rx_start` | Output | Same-edge packet-start strobe; cannot be stalled. |
| `rx_valid` | Output | Same-edge raw byte strobe, including PID and CRC. |
| `rx_ready` | Input | Indicates the sink can retain this byte; does **not** backpressure the PHY. |
| `rx_data[7:0]` | Output | Current raw byte with `rx_valid`, otherwise zero. |
| `rx_end` | Output | Same-edge packet-end strobe; cannot be stalled. |
| `rx_error[1:0]` | Output | Sticky packet errors reported with `rx_end`, otherwise zero. |
| `rx_cmd_valid` | Output | Same-edge raw RxCmd strobe during stable PHY ownership with NXT low. |
| `rx_cmd[7:0]` | Output | Raw RxCmd with `rx_cmd_valid`, otherwise zero. |

These are **not elastic ready/valid channels**. The sink must observe start, end,
and command strobes regardless of `rx_ready`. Each `rx_valid && !rx_ready` loses
that byte, but later bytes continue without replay. At `rx_end`, bit 0 of
`rx_error` reports PHY RxError and bit 1 reports any lost byte. Discard the entire
packet on either error; bytes already streamed to the sink are provisional.

A packet starts on rising DIR with NXT high (the turnaround itself carries no
byte), or on an active RxCmd. It ends on falling DIR or RxEvent `00`, whichever
comes first. An active interval may contain no bytes. Consecutive packets may
start and end through RxCmd while DIR remains high.

Raw command fields are `[1:0]` LineState, `[3:2]` VbusState, `[5:4]` RxEvent,
`[6]` ID, and `[7]` alt_int. RxEvent `01` means active and `11` means active with
error. RxEvent `10` (HostDisconnect) has unspecified RxActive/error bits: this
frontend forwards it but does not use it to start/end a packet or change its
sticky error. Link policy must interpret the raw command separately.

## Packet buffer

The authored `usb_ulpi_fs_packet_buffer` has the same ULPI pad signals, `clk`, and
`rst_n` as the frontend. Every application signal is synchronous to that same
running 60 MHz clock. There is **no asynchronous/system-clock interface**.
`MAX_PACKET_BYTES` is a positive integer, default **128**, counting **all raw
bytes including PID and caller-supplied CRC**, not just payload. Arbitrary positive
capacities, including one and non-powers-of-two, are supported. There are exactly
**two independent packet slots per direction**, each of that capacity. The default
can hold a 64-byte DATA payload plus PID/CRC, but not a maximum FS isochronous
packet (1026 raw bytes); configure capacity for the intended traffic.

### Buffered transmit contract

| Port | Contract |
| --- | --- |
| `tx_valid`, `tx_ready`, `tx_data[7:0]`, `tx_last` | Elastic input stream; a byte transfers on `tx_valid && tx_ready`. `tx_last` commits the packet, including a PID-only packet. Hold an offer stable while stalled. |
| `tx_allow` | Authorizes launch into the frontend, **not input buffering**. Deasserting it does not stop an already launched packet. USB scheduling and inter-packet timing remain the caller's job. |
| `tx_abort` | Passed to the frontend: blocks idle launch or aborts the currently active packet. Does **not** cancel a partial/queued packet or alter a parked result. |
| `tx_active` | The frontend has an active transmission. Does not indicate queued, partial, or result-pending work. |
| `tx_result_valid`, `tx_result_ready` | Elastic ordered completion channel. A result stays valid until accepted. |
| `tx_result_status[2:0]` | Stable with result valid. Frontend codes 0–4 above; **5 = packet exceeds `MAX_PACKET_BYTES`**. Zero when result invalid. |

No byte reaches the PHY until the entire packet is committed, so producer bubbles
cannot cause TX underrun. Input buffering continues during PHY ownership, NXT
stalls, or an earlier pending result when a second slot is available. Both a
partial packet and a packet awaiting result acceptance occupy a slot. Once a
partial packet has reserved a slot, its remainder is accepted without capacity
backpressure. A missing `tx_last` holds that reservation indefinitely until reset.

Overlength input is accepted and discarded through `tx_last`, then returns status
5 in order **without any PHY command**, even when `tx_allow` is low. This avoids
a full-packet deadlock. A capacity-fitting invalid PID reaches the frontend's PID
check only when launch is allowed; it returns status 4 without sending a command,
and the wrapper discards the entire staged tail rather than treating it as another
PID. Length rejection takes precedence over PID rejection. RX bytes and TX CRC
fields are otherwise raw; this is not packet-legality validation.

Only one packet may be in the frontend at a time. Its result becomes visible one
clock after the frontend's registered completion. No next packet launches until
that result is accepted. Result acceptance frees its slot on the same edge, so a
full input queue can accept the first byte of another packet on that edge. Results
are one per committed packet, in order, except for reset or an indefinitely stalled
PHY. Code 2 (underrun) is preserved but should not occur with a correctly functioning
fully staged wrapper. Code 0 still means ULPI handoff, not completion on USB wires;
no automatic retry, timeout, spacing timer, or abort of queued work is provided.

### Buffered receive contract

| Port | Contract |
| --- | --- |
| `rx_valid`, `rx_ready` | Elastic output; transfer on `rx_valid && rx_ready`. Unlike the raw frontend, this channel **can** stall without losing an already retained record. |
| `rx_data[7:0]` | Raw retained byte; zero when invalid or empty. |
| `rx_last` | Final retained byte, or the only beat of an empty record. |
| `rx_empty` | One `valid + last + empty` beat represents a zero-byte RxActive interval; it contains no data byte. |
| `rx_error[1:0]` | Final packet error on **every** output beat: bit 0 = PHY RxError, bit 1 = lost byte/overlength. Zero when invalid. Discard a record with either bit set. |
| `rx_overflow` | Sticky loss indication independent of the output queue. Reports even an entirely unbufferable packet. |
| `rx_overflow_clear` | Synchronous acknowledgement of the sticky indication. A same-edge new loss wins over clear. |
| `rx_cmd_valid`, `rx_cmd[7:0]` | Unbuffered raw frontend RxCmd strobes. They cannot be stalled and must be sampled independently of `rx_ready`. |

A slot is reserved at packet start, and the record is made visible only after the
frontend's end strobe. Thus error bits and the final byte boundary are known before
any byte is delivered. Output fields remain unchanged throughout consumer stalls.
The first beat after a `last` handshake belongs to the next retained record, with
no mandatory idle cycle between queued records.

**The PHY cannot be backpressured.** The finite-buffer loss policy is:

- If no slot is available at packet start, drop that **whole** interval and set
  `rx_overflow` immediately, even if the interval has zero bytes. A last-beat
  handshake on the start edge does make a slot available. Freeing a slot later
  does not cause a suffix of the dropped packet to appear as a new record.
- If a reserved packet exceeds capacity, retain its first `MAX_PACKET_BYTES`,
  drop all excess bytes, set `rx_overflow` on the first excess byte, and publish
  the truncated record at packet end with `rx_error[1] = 1`. There is no overwrite
  or wrap into another packet's storage. Exactly capacity bytes fit without error.
- Every unretained raw byte also sets/reasserts the sticky overflow bit. Clearing
  overflow does not fix the packet, clear its stored error, or flush queues.
  Overflow is a coalescing indication, **not a loss counter or an ordered packet
  descriptor**; applications requiring transaction continuity must resynchronize
  after observing it. A fully dropped packet has no output record because there
  was nowhere to store one.
- PHY errors are retained in records, including empty records. RX PID/CRC and
  speed-specific legality are **not** checked: even an invalid RX PID is delivered
  raw unless the PHY independently reports an error. Error-marked records still
  occupy slots until consumed.

### Reset and implementation limits

Synchronous active-low reset flushes queued packets, partial capture/fill, active
TX, pending results, and sticky overflow, with **no synthetic result or end
record**. While low it also gates all application valid/ready/overflow indications
and the frontend's pad drive. Hold it across a rising edge; coordinate reset with
the PHY, since clearing storage is not a USB-level abort. Memory contents and
per-slot metadata are not reset: reset counts invalidate them, and they cannot
be read through a valid interface until the relevant slot has been written again.

Storage uses synchronous writes and combinational reads. The standalone synthesis
check maps it into positive-edge registers and muxes; it does not establish block
RAM inference, area suitability, or 60 MHz physical timing closure. With capacity
128, raw storage alone is 4096 bits across TX/RX. The layer does not implement USB
transactions, endpoint responses, CRC validation, PHY setup, or CDC, and is not
wired into a CPU, Brick, Tiny Tapeout top, or board harness.

## Scope and limitations

- **No high-speed TX:** `FF + STP` is the FS/LS abort convention, not the HS CRC
  inversion mechanism. Raw RX framing is speed-independent, but that does not
  establish a usable or compliant HS link.
- No PHY register access/configuration, speed negotiation, reset signaling,
  suspend/resume, USB transaction engine, endpoint logic, or inter-packet timer.
- No PID/CRC generation, CRC checking, packet-length enforcement, or USB
  packet-legality validation beyond the initial PID encoding check.
- The bare frontend has no RX/TX packet FIFO. The optional wrapper supplies
  bounded same-clock packet buffering only: no CDC, host-memory interface, board
  integration, or physical/electrical compliance evidence. A slower consumer can
  still overflow it; it must monitor `rx_overflow` and packet errors.

## Verification and reproduction

From the repository root, with native `iverilog`, `vvp`, `verilator`, and `yosys`
on PATH:

```sh
sh scripts/check_usb_ulpi_fs_frontend.sh
```

The [standalone runner](../scripts/check_usb_ulpi_fs_frontend.sh) checks its shell
syntax, compiles and simulates RTL, lints RTL and the bench with Verilator
`-Wall`, synthesizes with Yosys/ABC, and runs the **same public-port scoreboard**
against the synthesized netlist. It rejects warning/unsupported-feature messages
and requires an exact standalone `PASS` from both simulations. Synthesis also
rejects latches, memories, and negative-edge storage. It does not invoke a
container, shared xtask, generator, or top-level build. Logs, full tool identities,
and the netlist are retained under `target/usb-ulpi-front-end/`.

The final focused run checked **1,861 rising edges**, **153 accepted TX source
bytes**, **1,104 retained RX bytes**, and **49 TX completions** in each simulation,
with identical counts for RTL and netlist. It observed 17 RX starts and 16 ends;
the remaining active reception was deliberately reset without an end event.
Both simulations, both lint passes, and synthesis passed without warnings.
The recorded tools were Icarus 13.0 stable (`v13_0-dirty`), Verilator 5.054,
and Yosys 0.66 (`86f2ddebc-dirty`).

The [bench](../systemverilog/testbench/rtl/tb_usb_ulpi_fs_frontend.sv) checks bus
ownership/turnaround, all 15 nonzero PID command encodings, PID-only and payload
TX, NXT stalls, source underrun, abort during stalls/on the final byte/on STP,
DIR takeover, scheduling authorization, raw RxCmd fields, empty RX intervals,
sticky PHY/lost-byte errors and recovery, reset during TX/RX/pending STP, and
1,027 consecutive raw receive bytes. It uses public ports and independently
specified command bytes, not hierarchical DUT state. These are digital transport
checks, not USB conformance or board timing tests.

Separate retained generation evidence in `target/ulpi-veryl-discovery/` records
26 discovered RTL inputs and 26 matching generated outputs, with the existing
25 outputs unchanged, plus a passing `cargo xtask test-veryl-checks` gate. This is
**not part of the standalone command above**. That evidence also records an
Icarus boundary limitation: directly connecting the bench's resolved tri-state
bus to the Veryl-emitted input-variable port caused inout coercion and reset
bus-release failure. A temporary four-state receive buffer allowed authored and
emitted versions to pass the same 1,861-edge scoreboard without changing its
stimulus or expectations. Do not interpret that buffered comparison as a clean
unmodified generated-HDL run against the original bench.

### Packet-buffer checks

```sh
sh scripts/check_usb_ulpi_fs_packet_buffer.sh
```

The [buffer runner](../scripts/check_usb_ulpi_fs_packet_buffer.sh) first runs the
unchanged frontend gate, then tests capacities **1, 2, 3, 5, and 128**. Each
configuration runs warning-fatal Icarus RTL simulation, Verilator `-Wall` RTL/bench
lint, Yosys/ABC synthesis with latch/negative-edge-storage rejection, and the same
public-port bench on the flattened mapped netlist. It compares RTL/netlist summary
counts and rejects warnings and Icarus `sorry` diagnostics. A zero-capacity
elaboration must fail with the module's parameter-contract diagnostic. Logs,
version identities, scripts, JSON, and netlists stay under
`target/usb-ulpi-packet-buffer/`; the frontend keeps its own output directory.

If both `dune` and `veryl` are on PATH, the runner also regenerates the frontend
and wrapper into an isolated project under `target/usb-ulpi-packet-buffer/veryl/`,
formats and builds them, lints the emitted SystemVerilog with Verilator, and runs
the same Icarus bench at all five capacities, comparing summary counts with the
authored RTL. It skips this section when either tool is unavailable. The wrapper's
generated counterpart is checked in as `veryl/src/usb_ulpi_fs_packet_buffer.veryl` and
covered by the separate shared source-parity gate; regeneration here uses scratch output and does not modify the shared generated sources.

The [buffer bench](../systemverilog/testbench/rtl/tb_usb_ulpi_fs_packet_buffer.sv)
checks contiguous input packets, full-queue backpressure, source bubbles before
commit, command/payload NXT stalls, held completion results, bad/unsupported PIDs,
invalid-PID tail disposal, exact/overlength packets, abort, DIR takeover, RX during
queued TX, PHY-error records, raw invalid RX PID forwarding, empty records,
back-to-back RxCmd-delimited packets, continuously drained output packets,
full-queue and overlength overflow, loss-versus-clear priority, rejection of a
dropped packet's suffix, simultaneous enqueue/dequeue, slot wraparound, and reset
during partial TX/RX, queued RX, active/stalled TX, pending STP, pending result,
and sticky overflow. Capacity 1 runs the applicable subset (multi-byte
within-capacity scenarios require capacity greater than 1).

This gate is standalone, not the shared top-level/trace-comparison or shared
generated-HDL gate. There is no claim of HS operation, integrated-harness operation,
formal equivalence, USB conformance, board operation, or physical timing validation.

Protocol references used by the implementation are ULPI 1.1, sections 2.3.1-2.3.3,
3.2, 3.7.2, 3.8.1, and 3.8.2.2-3.8.2.5
([specification mirror](https://cdn.sparkfun.com/assets/4/3/e/3/2/ULPI_v1_1.pdf)),
and Microchip AN19.17, table 2-1, section 5.1, table 5-2, sections 5.2.2 and 5.3
([application note](https://ww1.microchip.com/downloads/en/Appnotes/AN19.17-Application-Note-DS00002944A.pdf)).

## Opt-in configured CDC link

Three separate modules add integration without changing either existing module's
ports, packet semantics, or ULPI timing:

- [`usb_ulpi_phy_config`](../systemverilog/rtl/usb_ulpi_phy_config.sv): startup
  register writes/readback on the PHY clock, with a bounded deadline.
- [`usb_ulpi_cdc_mailbox`](../systemverilog/rtl/usb_ulpi_cdc_mailbox.sv): one
  outstanding elastic bundled-data transfer between independent clocks.
- [`usb_ulpi_fs_cdc_link`](../systemverilog/rtl/usb_ulpi_fs_cdc_link.sv): PHY setup,
  the real packet buffer/frontend, three CDC mailboxes, and sticky status
  synchronizers. It is an integration point for a transaction controller, **not
  an implementation of USB transactions or endpoints**.

### Concrete peripheral configuration

The setup engine assumes an **externally reset, awake, 8-bit SDR ULPI PHY** with
its 60 MHz clock already running and its interface-control defaults intact.
`LOW_SPEED=0` selects FS; `LOW_SPEED=1` selects LS. This parameter does not change
the ULPI clock and is not automatic speed negotiation. Both configurations use
normal OpMode and the peripheral termination. The exact immediate transactions
are:

| Step | Command | Register/data |
| --- | --- | --- |
| 0 | `8A` | Write OTG Control (`0A`) = `00`: no DP/DM pulldowns, no VBUS drive/charge/discharge, internal VBUS indication. |
| 1 | `84` | Write Function Control (`04`) = `45` FS or `46` LS: XcvrSelect FS/LS, TermSelect=1, OpMode=normal, Reset=0, SuspendM=1. |
| 2 | `CA` | Read OTG Control and require `(data & 7F) == 00`. |
| 3 | `C4` | Read Function Control and require `(data & 7F) == 45` or `46`. |

Bit 7 is reserved in both registers and is excluded from verification. This
sequence enables the device pullup; **the board/controller must ensure valid
VBUS and safe attachment before releasing reset**. It is not host configuration
and must not be used to drive host traffic. No vendor-specific registers,
ULPI low-power wakeup, PHY reset pin, or Interface Control recovery are provided.

Commands include a full initial cycle; writes hold data through NXT stalls and
terminate with `00+STP`. Read command acceptance is followed by one DIR turnaround
cycle and a register-data cycle with **NXT low**. DIR/NXT receive preemption
retries the same operation, including during read turnaround/data; it does not
interpret USB data as register contents. DIR assertion in the write-STP cycle
completes the write, as required by ULPI 1.1 §3.8.3.3. Startup traffic is not
published as packet data. During setup the packet frontend tracks actual DIR
history, while its receive data/NXT are masked and TX is disabled. After the final
readback succeeds, the very next same-DIR RxCmd is delivered without another
reset/acquisition bubble. Actual DIR transitions still exclude their turnaround
byte exactly as in the original frontend; the final register byte is not a packet
byte.

`ready` latches high only after both readbacks. `error=0` means no detected
failure, **not** necessarily completion; `1` means deadline expiry, `2` means
readback mismatch, and `3` is unused. Failure is sticky and leaves packet
transport disabled. Only common reset restarts setup. `TIMEOUT_CYCLES` is at
least 16 (default 1024); the wrapper's name for it is `CONFIG_TIMEOUT_CYCLES`.
The deadline covers the entire sequence, including initial bus ownership and
all retries. Expiry latches error 1 on that exact edge, even if a command or data
byte is acknowledged on the edge, and prevents later setup success or another
register access. It does **not** withdraw an outstanding command/data byte:
that offer remains stable until NXT acceptance, with a write finishing through
its data and `00+STP`, or until DIR preempts it. Therefore an already offered
write may complete after error reporting. A PHY that stalls forever can keep the
offer pending forever; coordinated external PHY/link reset is required to cancel
it. The deadline is not a bus-release deadline and cannot detect a stopped clock;
use an external clock supervisor.
Protocol basis: ULPI 1.1 §3.8.3.1–3.8.3.3 and tables 22/24.

### Clock domains, channels, and reset

`sys_clk` and `phy_clk` may have unrelated frequencies and phases. Every `sys_*`
port belongs to `sys_clk`; ULPI pads and all `phy_*` ports belong to `phy_clk`.
`rst_n` is a **common synchronous active-low reset**, sampled by both clocks.
Hold it low across multiple rising edges of **both** clocks. Each mailbox delays
local release by two edges. Both clocks must run during reset; independently
resetting/stopping one side and releasing the other is not supported. Reset gates
valid/ready immediately, discards queued/partial packets, pending CDC words and
results, clears loss/status, and restarts PHY setup. It synthesizes no completion.
Reset during physical TX still requires coordinated PHY handling.

| Wrapper ports | Contract |
| --- | --- |
| `sys_phy_ready`, `sys_phy_error[1:0]` | Two-stage synchronized startup status; application TX is disabled before verified setup. |
| `sys_tx_valid/ready/data[7:0]/last` | Elastic raw packet input, including PID/CRC. `last` and data cross atomically in one 9-bit word. |
| `sys_tx_result_valid/ready/status[2:0]` | Ordered, elastic buffer results 0–5, with the unchanged meanings above. |
| `sys_rx_valid/ready/data[7:0]/last/empty/error[1:0]` | Elastic 12-bit bundled receive record beats with the unchanged complete-packet/error semantics. |
| `sys_rx_overflow` | Synchronized sticky loss indication, cleared **only by common reset** in this wrapper. It is not a packet count or an ordered descriptor. |
| `phy_tx_allow`, `phy_tx_abort` | **PHY-domain** scheduling/abort inputs, not asynchronous system controls. The transaction controller must meet USB scheduling/inter-packet timing here. |
| `phy_tx_active`, `phy_rx_cmd_valid`, `phy_rx_cmd[7:0]` | Raw **PHY-domain** activity and non-elastic RxCmd outputs, deliberately not presented as system-domain pulses. |

Each CDC mailbox uses a request toggle and an acknowledgement toggle with two
receiving stages each. The source holds the entire word from acceptance until
acknowledgement returns; destination backpressure therefore holds data/metadata
stable. There is no independently synchronized changing data bus. Status
synchronizers carry only sticky bits which transition from zero once per reset.

There is just **one outstanding word per mailbox**, in addition to the existing
two packet slots. Round-trip synchronization limits sustained throughput; this
is a conservative integration path, not a bandwidth guarantee. TX remains fully
staged in the PHY domain before launch, so system clock bubbles cannot cause a
PHY byte underrun. RX still cannot throttle the PHY: sustained backpressure
causes the existing whole-packet loss/truncation policy and sticky overflow.
After overflow the controller must resynchronize transaction state or reset.
The wrapper intentionally has no asynchronous overflow-clear pulse or ambiguous
cross-domain per-packet abort. Integrators needing different queue depths or
scheduling should design a separate controller rather than alter these APIs.

### Integration verification

```sh
sh scripts/check_usb_ulpi_integration.sh
```

The runner is sequential, limits address space to **2 GiB**, bounds individual
tools to 120 seconds and each simulation to 20 seconds, and writes all artifacts
to `target/usb-ulpi-integration/` (the unchanged frontend gate also writes to its
existing `target/usb-ulpi-front-end/`). Benches also have simulation-time fatal
deadlines. It never starts a server/container build or changes a canonical top.

It runs warning-fatal compile/lint/synthesis and rejects latches and negative-edge
storage. The 16 new-unit configurations compare every sampled public output
between RTL and flattened ABC-mapped netlists; the five legacy buffer cases run
the existing independent scoreboards and compare their summary counts. The
matrix includes:

- PHY configuration at both speeds: exact command/data values, NXT stalls,
  command/write/read preemption and retry, readback mismatch, deadline on NXT or
  DIR, exact-deadline command/data ACK, stable nonzero command/data after expiry,
  late ACK, late/exact DIR preemption, deadline during STP, write-STP takeover,
  sticky success/failure, and reset during setup.
- CDC widths **1, 3, 9, 12**, with source/destination half-periods **3/11 and 11/3**
  and a phase offset: independent ordered-word scoreboard, backpressure,
  destination clock pause, reset discarding in-flight data, and recovery.
- Integrated capacities **1, 3, 5**, both speeds, system half-periods **3 or 17**
  versus PHY half-period **5** with a phase offset: setup gating, full queues,
  NXT stalls, ordered held results, invalid PID/overlength rejection without a
  command, abort and DIR takeover, RX normal/empty/error/truncated/dropped records,
  sticky overflow, reset with queued RX/TX, active TX and parked results, fresh
  setup after reset, synchronized setup timeout failure, final-C4-read followed
  immediately by same-DIR RxCmd `10` and the complete `C3,5A` record (capacities
  3/5), and exclusion of an actual DIR-turnaround byte. Capacity 1 checks the
  corresponding one-byte handoff record without requiring impossible storage.
- Unchanged frontend regression and packet-buffer capacities **1, 2, 3, 5, 128**.
  Invalid mailbox width, deadline and packet capacity must fail elaboration.

The independent scoreboards use public handshake/pad signals, not DUT hierarchy.
Simulation trace equality alone is finite-stimulus evidence, not analog CDC or
USB compliance proof. The gate additionally requires formal equivalence for
both configuration modes and all mailbox widths. These `check_config_*_formal.log`
and `check_cdc_*_formal.log` proofs use explicit FSM recoding maps and
`clk2fflogic` to model separate clock edges, with `equiv_status -assert` requiring
no unproven cells. This proves digital implementation equivalence, not
metastability behavior. **The integrated wrapper has trace equivalence, not a
completed unbounded formal proof**: before the handoff/timeout fixes, an
exploratory four-step induction for capacity 1 left 106 cells unproven; an
eight-step undefined-state attempt exceeded
its 40-second per-tool bound. Those diagnostics are retained in
`check_link_1_0_formal.log` and `formal_link_extended.log`, not reported as passes.

The runner requires `dune` and `veryl` and regenerates all five ULPI modules in
an isolated target tree. Generated build, warning-fatal lint and formatted-source
parity are mandatory, including the checked-in
[`usb_ulpi_cdc_mailbox.veryl`](../veryl/src/usb_ulpi_cdc_mailbox.veryl),
[`usb_ulpi_fs_cdc_link.veryl`](../veryl/src/usb_ulpi_fs_cdc_link.veryl), and
[`usb_ulpi_phy_config.veryl`](../veryl/src/usb_ulpi_phy_config.veryl). The 16 new-unit
configurations and five buffer capacities also compare their authored and
emitted-HDL traces using the same public-port scoreboards. There is no
unsupported-generation success branch or missing-tool skip.

Six source metadata attributes record the intentional boundaries: one
`veryl_shared_sync_reset` input in each multi-clock module, three `veryl_cdc`
reads in the mailbox (request, acknowledgement and held data), and the wrapper's
first status-synchronizer capture. The shared emitter validates these contracts,
retains distinct source/destination clock domains, and emits narrowly scoped
continuous identity nets for only those crossings. Ordinary reads and second
synchronizer stages remain domain-checked. These attributes preserve the
existing RTL/reset timing; they do not add synchronizers, authorize arbitrary
CDC, or replace physical constraints. No generated HDL is hand-edited.

### Remaining PHY/board/controller blockers

No actual board or external PHY was exercised. Before physical use:

1. Select the PHY/board, validate reset/clock-startup and the register assumptions,
   wire data through I/O pads, constrain the 60 MHz ULPI clock and all input/output
   delays, and prove turnaround/electrical compatibility on hardware.
2. Provide board-specific CDC constraints: mark both request/ack stages and the
   sticky status stages as synchronizers, prevent retiming/merging, constrain
   bundled-data maximum delay/skew relative to the receiving clock, analyze
   reset crossings, and perform CDC/MTBF review. The source CDC-intent metadata
   supplies none of these physical properties; they remain explicit board
   constraints rather than implications of simulation or generic synthesis.
3. Provide VBUS/attach/reset/suspend policy, legal PID/CRC generation/validation,
   endpoint/transaction state, USB inter-packet timing and response deadlines,
   retry policy, and recovery from finite RX overflow. No existing synthesizable
   transaction controller was available to connect within this workstream.
4. Implement eventual top-level integration in a separately authorized
   workstream, preserving the documented reset and CDC contracts. Generated
   digital equivalence is not board signoff. Canonical TT tops, `br_brick`, CPU
   firmware, and physical baseline inputs are untouched here.

There is **no 480 Mbit/s, high-speed transport, USB conformance, electrical
compliance, or physical timing-closure claim**. These additions remain opt-in
FS/LS digital transport components.

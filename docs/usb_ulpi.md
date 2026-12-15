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

# Standalone FS/LS ULPI frontend

[`usb_ulpi_fs_frontend`](../systemverilog/rtl/usb_ulpi_fs_frontend.sv) is a
standalone, 8-bit SDR ULPI packet transport for an externally configured,
normal-operating full-speed or low-speed PHY. It is **not a USB controller** and
is not connected to the Brick, a top-level module, physical pins, or a clock-domain
crossing. The [Veryl source](../veryl/src/usb_ulpi_fs_frontend.veryl) is a generated
counterpart of the authored SystemVerilog; change the RTL and regenerate it rather
than editing the generated file. Follow the [coding rules](../coding_rules/README.md).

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

## Scope and limitations

- **No high-speed TX:** `FF + STP` is the FS/LS abort convention, not the HS CRC
  inversion mechanism. Raw RX framing is speed-independent, but that does not
  establish a usable or compliant HS link.
- No PHY register access/configuration, speed negotiation, reset signaling,
  suspend/resume, USB transaction engine, endpoint logic, or inter-packet timer.
- No PID/CRC generation, CRC checking, packet-length enforcement, or USB
  packet-legality validation beyond the initial PID encoding check.
- No RX FIFO, TX packet FIFO, CDC, host-memory interface, board integration, or
  physical/electrical compliance evidence. A slower receive consumer needs
  buffering outside this block or a different architecture.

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

Protocol references used by the implementation are ULPI 1.1, sections 2.3.1-2.3.3,
3.2, 3.7.2, 3.8.1, and 3.8.2.2-3.8.2.5
([specification mirror](https://cdn.sparkfun.com/assets/4/3/e/3/2/ULPI_v1_1.pdf)),
and Microchip AN19.17, table 2-1, section 5.1, table 5-2, sections 5.2.2 and 5.3
([application note](https://ww1.microchip.com/downloads/en/Appnotes/AN19.17-Application-Note-DS00002944A.pdf)).

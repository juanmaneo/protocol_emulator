# CPU-fed Full-Speed serializer (opt-in hardware)

This path is **not USB CPU bitbanging**. `usb_cpu_tx.asm` feeds the standalone
[`usb_cpu_tx`](../systemverilog/rtl/usb_cpu_tx.sv) peripheral over GPIO. The
peripheral owns the eight-clock NRZI bit grid and output enable. Neither the
canonical CPU nor the TT top is modified to include it.

At 96 MHz, eight clocks per slot are nominal USB Full-Speed timing. This is a
logical timing demonstration, not electrical/timing closure or USB certification.
Follow the repository [coding rules](../coding_rules/README.md) when changing it.
It requires an external appropriate USB driver/transceiver. It has no High-Speed
mode, clock recovery, receive path, PID/CRC validator, endpoint state machine, or
automatic USB replies. CRC, stuffing, SYNC and NRZI are prepared **on the host**.

The old `usb_fs_stream_tx.asm` and its API remain unchanged: they still require
exactly five EX clocks per memory operation and remain unsupported on cached RTL.
This example does not turn that old image into a production-equivalent image.

## Connections

Connect the unchanged TT's `uo_out[7:0]` to peripheral `cpu_out[7:0]`.
During execution, connect TT `ui_in` as follows:

| CPU input | Source |
| --- | --- |
| 7 | peripheral `cpu_in[7]`: acknowledge |
| 6 | producer record request |
| 5:4 | zero |
| 3 | peripheral sticky external-abort result |
| 2 | peripheral sticky underflow result |
| 1 | peripheral done |
| 0 | peripheral busy |

Use the ordinary TT loader while loading, before switching `ui_in` to these
connections. The peripheral and CPU use the same clock/reset. `abort_request` is
a separate synchronous peripheral input. Producer/loader handshakes are synchronous
here; asynchronous board inputs need an external CDC boundary. USB outputs are **only** peripheral
`usb_pins[1:0]` (bit 0 D+, bit 1 D−) and `usb_oe`. CPU GPIO is a token protocol,
never D+/D− or an electrical output-enable signal.

## Storage and producer protocol

`compile_usb_cpu_transmitter()` assembles 51 instructions into the existing
64-word IMEM. The firmware reserves four of the existing 32 CPU SRAM words:

| CPU word | Physical 16-bit addresses | Use |
| --- | --- | --- |
| 0 | 0, 1 | first staging word |
| 1 | 2, 3 | second staging word |
| 2 | 4, 5 | accepted-record sequence (initially zero) |
| 3 | 6, 7 | terminal result (initially zero) |

Thus SRAM consumption is **16 of 128 bytes**, not a packet buffer. The added
peripheral has a separate **16 × 7-bit register FIFO**, current-token register,
pointers and control state. This is explicit additional hardware, not hidden
SRAM or an ideal-memory adapter.

Use `UsbCpuTxPacket::new(&packet)` and send `chunks()` in order. The constructor
accepts FS OUT/IN/SETUP, SOF, DATA0/DATA1 and ACK/NAK/STALL; rejects HS-only PIDs
and DATA over 1023 bytes. The host allocation is bounded by that packet limit.
Endpoint-specific limits still apply: 1023-byte DATA is for FS isochronous use,
not bulk/control/interrupt endpoints.

1. Initialize sequence and result words to zero; request input 6 starts low.
2. Write the two staging words using the ordinary shared-SRAM host interface.
3. Raise input 6 and hold it until sequence advances (starting at one).
4. Lower input 6. The CPU has already loaded **both** words into registers before
   publishing acceptance; SRAM may now be replaced with the next record.
5. Repeat, including the final `[1, 1]` record. Even after an error, send the
   remaining records to allow the CPU to drain and publish the final result.

A held request is acknowledged only once. Acceptance permits SRAM replacement,
not packet completion. The CPU waits for request low before emitting the record.
No memory operation is included in USB slot timing. No fixed cache-hit/miss or
shared-arbiter latency is assumed. Reset/reload the one-shot CPU before another
packet; the standalone peripheral also supports rearming with START after DONE.

## Peripheral token protocol and deadlines

Output bit 7 is request-valid; bits 6:0 carry a token. Hold the complete request
until acknowledge goes high, then lower request and wait for acknowledge low.
Token 1 is START, 0 is END. Other tokens encode one to six chronological J/K
samples in low bits followed by a high sentinel: 1 means J, 0 means K. Each SRAM
word holds up to four seven-bit tokens, low token first, followed by a high
sentinel. Empty words are 1. The final record's first word being 1 means END.

START clears the prior result and arms without driving the bus. Transmission
starts once four tokens are queued, or when END is queued for a short packet.
FIFO-full requests wait for space. Once started, slots are eight clocks each;
token and SRAM-word boundaries insert **no padding**. END generates exactly two
SE0 slots, then one J slot, then deasserts OE and sets done.

Live streaming still requires bounded producer service. A full data record can
cover at most 48 slots / 384 clocks; the FIFO can hold 16 tokens, not an entire
1023-byte packet. Partial records cover less time. Keep supplying records rather
than waiting for completion. A successor token must be queued **before** its
consumption edge: there is deliberately no empty-FIFO same-edge bypass. A late
arrival at that edge is an underflow even if acknowledged. Arbitrarily slow
service is safe but cannot promise successful delivery.

## Errors and safe termination

`UsbCpuTxOutcome::try_from(result)` accepts only complete terminal words:

| Raw word | Typed result |
| --- | --- |
| 2 | `Complete` (not a USB peer ACK) |
| 6 | `Underflow` |
| 10 | `Aborted` |
| 14 | `UnderflowAndAbort` |

Zero still means waiting; reserved, busy or acknowledge bits are errors.

On starvation after launch, the peripheral holds the current J/K for 64 clocks,
then emits two SE0 slots and one J slot and releases OE. This deliberately
violates bit stuffing. Merely truncating and appending EOP could accidentally
produce a CRC-valid shorter packet, so it is **not** the abort policy. External
abort while transmitting uses the same invalid-stuffing tail. An external abort
during the underflow tail is sticky but does not restart that tail. Holding abort high
cannot prevent completion. Abort while armed completes without ever driving USB.
Post-error data offers are acknowledged and discarded, never replayed.
START with abort already asserted is acknowledged as cancelled, rather than
blocking the feeder. Reset releases OE on its clock edge and clears control/FIFO
metadata. END consumption commits a normal packet; abort during its already
committed EOP/J tail or after DONE is ignored and does not falsely report that
previously transmitted data was cancelled.

## Reproduction and boundaries

From the repository root, with cached Rust dependencies, Icarus, Verilator,
Yosys and the project's real IHP SRAM models installed:

```sh
CARGO_BUILD_JOBS=1 cargo test --offline -p protocol_emulator --test usb_firmware_peripheral_tx
CARGO_BUILD_JOBS=1 cargo test --offline -p protocol_emulator --test usb_firmware_peripheral_tx -- --ignored --nocapture
```

The second command prepares target-only firmware/vectors and invokes
[`check_usb_cpu_tx.sh`](../scripts/check_usb_cpu_tx.sh). It runs standalone RTL
and synthesized-netlist scoreboards, compares their complete traces, and then
composes the **manifest-listed production TT top and real PDK SRAM** with the
external peripheral. The TT bench loads instructions and stages/polls SRAM
through pins only; it never reads or writes DUT memory/register hierarchy.
It checks every clock of USB data/EOP/OE, not only changed pins, and exercises
shared-arbiter contention. Artifacts and exact production source hashes stay in
`target/usb-cpu-tx/`; there is no xtask dispatch or cached-RTL equivalence claim.
Run long checks in a detached container capped at one job / 1 GiB as required by
the coordinating workstream; the runner has no lifetime timeout.

General streaming RX beyond the existing 90-slot capture remains unimplemented.
It needs a deterministic capture front end, an explicitly bounded FIFO and sink
service contract, overflow/abort publication, and pin-level tests under the real
shared arbiter. On-target CRC/PID/transaction validation and automatic replies
also remain separate work (the ULPI workstream), not claims of this TX peripheral.

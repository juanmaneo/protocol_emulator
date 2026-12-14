# QDF/1: implemented examples and host models

The [QDF/1 draft specification](quaternion_depth_feed_spec.md) defines the wire format. The examples below bit-bang the existing 32-bit Brick: **DATA = output 0, SCK = output 1, CS = output 2**, with outputs 3–7 low. They require no CPU, [ISA](isa.md), or [nested U-shaped topology](architecture.md#u-shaped-placement) change. They demonstrate packet replay, not an autonomous market-data publisher or hardware receiver.

## Preloaded, one-shot examples

Run from the repository root; stdout is the `cycle PC pins` trace and stderr is the summary:

```sh
mkdir -p target/qdf
cargo run --quiet -p protocol_emulator --example qdf_preloaded -- qdf_1001 > target/qdf/1001.trace
cargo run --quiet -p protocol_emulator --example qdf_preloaded -- examples/qdf_1002.hex > target/qdf/1002.trace
cargo run --quiet -p protocol_emulator --example qdf_preloaded -- examples/qdf_1003.asm examples/qdf_1003.mem > target/qdf/1003.trace
```

A bare stem selects `examples/<stem>.asm` and `.mem`. An `.asm` or `.hex` path selects the adjacent `.mem`, unless a second path supplies it explicitly. Each run creates a fresh Brick, preloads all required data before clock 1, sends exactly one packet, then holds idle. There is **no runtime feeder, SRAM write, or input handshake** in these programs. Reset/reload to replay.

| Program | Instructions | Preloaded SRAM | Packet bytes | RTL CS-low time at assumed 96 MHz |
| --- | ---: | ---: | ---: | ---: |
| [qdf_1001.asm](../examples/qdf_1001.asm) | 62 | 64 B | 47 | 438.365 µs |
| [qdf_1002.asm](../examples/qdf_1002.asm) | 47 | 32 B | 18 | 168.688 µs |
| [qdf_1003.asm](../examples/qdf_1003.asm) | 47 | 32 B | 22 | 205.813 µs |

The same-stem `.hex` files reproduce the public assembler output. All transmitted bytes, including CRCs, match the [three specification vectors](quaternion_depth_feed_spec.md#9-test-vectors): 1001 defines instrument 42 and sets its best level, 1002 is a heartbeat, and 1003 contains a lone clear. Their wire CRC bytes are respectively `39 b8`, `b0 5e`, and `97 a2`.

To inspect the startup SRAM image or assemble without running:

```sh
cargo run --quiet -p protocol_emulator --example qdf_preloaded -- --preload qdf_1001
cargo run --quiet -p protocol_emulator --example qdf_preloaded -- --assemble examples/qdf_1001.asm
```

Hardware IMEM loading must fill all 64 words, padding the shorter program with `E000` (NOP). The preloaded runner and RTL test do this. The assembly headers also list the exact required SRAM words.

## Reusable, externally fed serializer

[The streaming program](../examples/qdf_stream.asm) uses **43 instructions and 20 SRAM bytes**, independent of packet size:

```sh
cargo run --quiet -p protocol_emulator --example qdf_runner -- examples/qdf_1001.mem examples/qdf_1002.mem examples/qdf_1003.mem > target/qdf/stream.trace
cargo run --quiet -p protocol_emulator --example qdf_runner -- --assemble
```

[`qdf_runner`](../crates/protocol_emulator/examples/qdf_runner.rs) validates **all** input packets with `Packet::decode` before starting, then explicitly feeds their mailbox chunks through the Rust Brick model. It is not a preload-only program. It sends the supplied packets in order, without scheduling from their timestamps.

| CPU SRAM word | Streaming meaning |
| --- | --- |
| 0–2 | Up to three transformed bytes per word: at most 9 bytes per submission |
| 3 | Final-chunk flag: `1` releases CS; `0` continues the same packet |
| 4 | CPU status: BUSY=`0`, READY=`1`, ACCEPTED=`2` |

Initialize status to BUSY and input pin 7 low. Wait for READY, fill words 0–3, raise input 7, and hold the words unchanged until ACCEPTED. Lower input 7 and wait for READY before refilling. The CPU sets BUSY while consuming a submission. Never interleave or reorder chunks. Only the final chunk releases CS; abandoning an incomplete packet requires reset. Input 7 is a **local producer handshake**, not an extra QDF receiver signal. A 512-byte packet needs 57 submissions.

[`QdfTxPacket::new`](../crates/protocol_emulator/src/qdf_firmware.rs) checks only size, PacketLen, and CRC; it intentionally permits malformed message content for serializer tests. It is not a substitute for the runners' strict `Packet::decode` validation. Packet construction, CRC, and byte transformation remain host responsibilities.

## Raw `.mem` versus serializer SRAM

The shared `examples/qdf_100{1,2,3}.mem` files contain **raw packet bytes**, packed into little-endian hexadecimal `u32` lines, with zero padding only in the last word. For example, `0102002F` expands to wire bytes `2f 00 02 01`. The runners check the padded length, remove padding using PacketLen, and validate the packet. These files are **not direct SRAM images** for either serializer.

For each group of `n = 1..3` bytes, the host reverses each byte's bits, packs those bytes low-byte first, and adds a sentinel at bit `8*n`. Thus the first three bytes `2f 00 02` become SRAM word `014000F4`. Firmware shifts out the low bit first, restoring MSB-first wire order, and stops before the sentinel. A zero word denotes an unused slot, not a transmitted zero byte.

The preloaded programs use four-word batches at fixed `LD` addresses, with trailing unused words zeroed. The streaming program reuses its three data slots. Addresses here are **32-bit CPU word addresses**; each maps to two physical 16-bit SRAM cells. See the [shared SRAM map](architecture.md#shared-sram-interface).

## Timing and scope of the measurements

The [physical-layer rule](quaternion_depth_feed_spec.md#2-physical-layer) requires at least 500 ns for each SCK phase and CS setup, hold, and interpacket idle. At 96 MHz this is 48 clocks; `DLY 49` occupies 50 clocks. Actual Brick RTL traces have **52-clock SCK high phases and a minimum 59-clock low phase**: about 541.7 ns and 614.6 ns. The preloaded RTL runs have 139-clock CS setup, 64-clock hold, and 52-clock initial idle. Their table durations include setup, bit transfer, dispatch/load overhead, and hold while CS is low.

SRAM accesses and dispatch stretch low phases; streaming host pauses can stretch them arbitrarily. **There is no fixed 1 MHz rate, maximum packet duration, or throughput/deadline guarantee.** The 4.096 ms for 512 bytes at exactly 1 MHz is only a bit-transfer budget, not an implementation upper bound. Neither runner implements the [one-second heartbeat or five-second refresh scheduler](quaternion_depth_feed_spec.md#8-publisher-rules). The vectors' one-second timestamp increments do not cause wall-clock waits.

Rust Brick and RTL memory latency differ; do not equate their exact cycle counts. The numbers above are RTL simulation at an **assumed** 96 MHz, not evidence of board operation or [physical timing closure](STATUS.md#physical). Reset drives the output bus to zero; captures arm after firmware first establishes CS-high idle.

## Host codec and receiver semantics

[`qdf`](../crates/protocol_emulator/src/qdf.rs) is host software, not firmware running in the 64-word IMEM:

- `Packet::decode` strictly checks the complete packet, including known message content. `WireCapture` reconstructs mode-0 frames and checks byte/CS boundaries and size, but has no timestamp input for electrical timing checks.
- `BookReceiver` implements the [receiver rules](quaternion_depth_feed_spec.md#7-receiver-rules) with whole-packet structural validation before changes, including sequence tracking. A well-framed but semantically invalid `L` stales only its addressed book; valid sibling messages can still apply. This is the implemented distinction between rules 2 and 6.
- Draft interpretations: instrument IDs are channel-local; the first accepted sequence establishes a baseline; subsequent deviations from wrapping `+1`, including duplicates/reordering, stale that channel before processing the packet. A rejected packet never advances trusted sequence; a missing packet becomes observable only when a later packet arrives.
- Initial `I → L(last)` is accepted, as in vector 1001. Identical definitions preserve state; changed definitions require recovery. `C` starts a pending event but does not publish an empty book: use `C → all-zero L0(last)` for that. Only a last-marked `L` publishes the completed snapshot, even when the event spans packets. Thus vector 1003 alone is not a completed empty-book publication.
- Bounded nonminimal uvarints are accepted and encoded canonically; price sums and event times are widened rather than wrapped. Cross-level ordering is a publisher obligation. These policies resolve draft ambiguities; they are not additional unambiguous wire requirements.

## Hardware limits and verification

The current [TT command loader](info.md) loads IMEM, eFPGA configuration, and output selection; it has **no data-SRAM preload/refill command**. Load mode resets the Brick, so it cannot refill an active packet. Current runners use model memory setters; the RTL test preloads the SRAM array while reset is asserted. Neither is a delivered hardware preload/feeder path. Real hardware use still needs a verified external access path and pin coordination, with other SRAM writers kept inactive.

The real SRAM is **128 B** (32 CPU words), not the ISA's full encoded address range. A complete 512-byte packet cannot reside there. One uncompressed ten-level quaternion book already needs 160 B before definitions/metadata; separate published and pending copies need 320 B. Autonomous many-instrument publishing or transactional receiving therefore needs more/external memory or a reduced/compressed scope, plus scheduling and processing work. The sample solution leaves that state on the host; it does not require changing the CPU, ISA, or nested topology to replay these vectors.

```sh
cargo test -p protocol_emulator --test qdf_preloaded --test qdf_firmware --test qdf_codec --test qdf_receiver
# Optional real-RTL check; requires iverilog and vvp:
cargo test -p protocol_emulator --test qdf_preloaded rtl_preloaded -- --ignored --nocapture
```

The [preloaded tests](../crates/protocol_emulator/tests/qdf_preloaded.rs) compare exact bytes, CRCs, semantic values, every wire edge, fixed-address SRAM reads, unchanged memory, and one-shot completion. The optional test retains its full-Brick RTL harness, images, and traces under `target/qdf_preloaded/rtl/`. [Streaming tests](../crates/protocol_emulator/tests/qdf_firmware.rs) also exercise a 512-byte packet and long refill pauses. Host codec/receiver tests do not establish an autonomous hardware implementation.

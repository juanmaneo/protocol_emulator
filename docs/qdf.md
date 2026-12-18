# QDF/1: implemented examples and host models

The [QDF/1 draft specification](quaternion_depth_feed_spec.md) defines the wire format. The examples below bit-bang the existing 32-bit Brick: **DATA = output 0, SCK = output 1, CS = output 2**, with outputs 3–7 low. They require no CPU, [ISA](isa.md), or [nested U-shaped topology](architecture.md#u-shaped-link-topology) change. The [Tiny Tapeout serial SRAM host](info.md#serial-sram-host-port) provides a real pin-accessible preload and live-refill path, verified through the production TT top and synchronous SRAM model. The existing assembly examples remain host-fed serializers, not autonomous on-chip publishers or hardware receivers. The public Rust `Publisher` described below now provides host-side monotonic heartbeat/refresh scheduling and full-depth multi-instrument storage; it uses the unchanged serializer/refill contract.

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

Hardware IMEM loading must fill all 64 words, padding the shorter program with `E000` (NOP). The preloaded runner and RTL tests do this. The assembly headers also list the exact required SRAM words. The `--preload` output is a converted CPU-word image suitable for splitting into host halfword writes; it does not itself drive hardware pins. Older assembly/runner comments that say TT cannot preload SRAM predate the interface documented here.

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

Explicitly initialize status word 4 to BUSY (`0`, physical cells 8 and 9) and input pin 7 low; **hardware SRAM is not cleared by reset**. Wait for READY, fill words 0–3, raise input 7, and hold the words unchanged until ACCEPTED. Lower input 7 and wait for READY before refilling. The CPU sets BUSY while consuming a submission. Never interleave or reorder chunks. Only the final chunk releases CS; abandoning an incomplete packet requires reset. Input 7 is a **local producer handshake**, not an extra QDF receiver signal. A 512-byte packet needs 57 submissions.

[`QdfTxPacket::new`](../crates/protocol_emulator/src/qdf_firmware.rs) checks only size, PacketLen, and CRC; it intentionally permits malformed message content for serializer tests. It is not a substitute for the runners' strict `Packet::decode` validation. Packet construction, CRC, and byte transformation remain host responsibilities. `QdfTxChunk::host_write_commands()` additionally encodes the eight existing TT serial-host writes as 23-bit integers: `{1, physical_addr[5:0], halfword[15:0]}`, in physical-cell order 0..7, low half before high half. Shift each command MSB first, wait for DONE, consume its 16 response bits and deselect for a clock before sending the next. This prepares real port commands; it does not drive board pins or make the batch atomic.

## Raw `.mem` versus serializer SRAM

The shared `examples/qdf_100{1,2,3}.mem` files contain **raw packet bytes**, packed into little-endian hexadecimal `u32` lines, with zero padding only in the last word. For example, `0102002F` expands to wire bytes `2f 00 02 01`. The runners check the padded length, remove padding using PacketLen, and validate the packet. These files are **not direct SRAM images** for either serializer.

For each group of `n = 1..3` bytes, the host reverses each byte's bits, packs those bytes low-byte first, and adds a sentinel at bit `8*n`. Thus the first three bytes `2f 00 02` become SRAM word `014000F4`. Firmware shifts out the low bit first, restoring MSB-first wire order, and stops before the sentinel. A zero word denotes an unused slot, not a transmitted zero byte.

The preloaded programs use four-word batches at fixed `LD` addresses, with trailing unused words zeroed. The streaming program reuses its three data slots. Addresses here are **32-bit CPU word addresses**; each maps to two physical 16-bit SRAM cells: cell `2*a` holds the low half and cell `2*a+1` the high half. For example, preload CPU word 0 = `014000F4` by writing physical cell 0 = `00F4`, then cell 1 = `0140`. Serial command/halfword bits are MSB first; firmware serialization still shifts its transformed data LSB first to produce MSB-first wire bytes. See the [host transaction format](info.md#serial-sram-host-port) and [shared SRAM map](architecture.md#shared-sram-interface).

## Timing and scope of the measurements

The [physical-layer rule](quaternion_depth_feed_spec.md#2-physical-layer) requires at least 500 ns for each SCK phase and CS setup, hold, and interpacket idle. At 96 MHz this is 48 clocks; `DLY 49` occupies 50 clocks. Actual Brick RTL traces have **52-clock SCK high phases and a minimum 59-clock low phase**: about 541.7 ns and 614.6 ns. The preloaded RTL runs have 139-clock CS setup, 64-clock hold, and 52-clock initial idle. Their table durations include setup, bit transfer, dispatch/load overhead, and hold while CS is low.

SRAM accesses and dispatch stretch low phases; streaming host pauses can stretch them arbitrarily. **There is no fixed 1 MHz rate, maximum packet duration, or throughput/deadline guarantee.** The 4.096 ms for 512 bytes at exactly 1 MHz is only a bit-transfer budget, not an implementation upper bound. Neither replay runner implements the [one-second heartbeat or five-second refresh scheduler](quaternion_depth_feed_spec.md#8-publisher-rules). Use the host `Publisher` below for scheduling; the replay vectors' one-second timestamp increments do not cause wall-clock waits.

Rust Brick and RTL memory latency differ; do not equate their exact cycle counts. The numbers above are RTL simulation at an **assumed** 96 MHz, not evidence of board operation or [physical timing closure](STATUS.md#physical). Reset drives the output bus to zero; captures arm after firmware first establishes CS-high idle.

## Host publisher and monotonic scheduling

[`Publisher`](../crates/protocol_emulator/src/qdf/publisher.rs) is a public **HOST software** API, not a program running in Brick IMEM. One instance owns one channel, its wrapping `u32` sequence, all registered instrument definitions and ten-level books, and a pending refresh snapshot. Separate instances have independent channel deadlines and sequences. No CPU/ISA/RTL/SRAM changes are required.

- Construct with `Publisher::new(channel, first_sequence, monotonic_now)`. Use elapsed `Duration` from a single `std::time::Instant` epoch for every call, not UTC. Construction starts the idle interval.
- `set_book(definition, [Quaternion; 10])` atomically inserts or replaces a complete book. Non-empty bid prices must decrease and ask prices increase, including across empty positions. Invalid ordering changes nothing. Identical updates are no-ops; changed definitions or levels become immediately due.
- Call `poll(monotonic_now, utc_nanoseconds_since_midnight)` at `next_deadline()`. `poll` autonomously chooses traffic: dirty or five-second-due instruments first, otherwise a zero-message heartbeat after one idle second. UTC can roll back at midnight without moving deadlines. Regressing monotonic time returns a typed error without consuming sequence, queued messages, or deadlines.
- Drain `Some(packet)` results **in order**, sending each before polling for the next. An idle call returns `None` and consumes no sequence. A returned packet is committed: retain/retry that exact packet on backpressure, rather than dropping it or allocating an unbounded transmit queue. There is no transport acknowledgement or retransmission in QDF itself.
- Each refresh emits `I`, `C`, then the non-empty levels in positional order, with only the last `L` marked. An empty book emits a zero `L0(last)` after `I,C`. Messages never split across packets; complete events may span packets. Every packet is at most 512 bytes, with exact MsgCount/PacketLen, canonical varints, wrapping `+1`, and CCITT-FALSE CRC through the existing codec.
- The five-second interval starts when the packet containing that instrument's `I` is returned, **not** when its final `L` is returned or when the refresh is queued. A later continuation cannot postpone the next `I`. Updates while a refresh is draining do not mutate that captured event: the new book follows in a separate `I,C,L...` event. Each instrument keeps its own deadline; other instruments' traffic cannot postpone it.
- The API owns deadline decisions but **does not spawn a thread**. The production event loop sleeps for `next_deadline().saturating_sub(epoch.elapsed())`, calls `poll(epoch.elapsed(), utc_ns)`, and services the serializer. A real `Instant`/sleep integration test runs this loop through a periodic refresh without caller-generated heartbeat/refresh messages. The deterministic tests use the same public API, not a clock injection hook.
- Late service coalesces to one current refresh/heartbeat, never replays a backlog of obsolete timer ticks. A pending snapshot is always completed before the next refresh, even if a transport stall has already made the next `I` overdue; drain it and then emit one current refresh immediately, without resetting the deadline at the old final `L`. Scheduler and transport latency, host pauses, too many instruments for available throughput, or a stalled refill can unavoidably miss real wire deadlines. Packet timestamps describe host packet generation; this does not establish board-level delivery deadlines. At `Duration::MAX`, deadline arithmetic saturates safely; a saturated deadline cannot represent further time progress.

### Scheduler / serializer / receiver proof

[`qdf_publisher` public integration tests](../crates/protocol_emulator/tests/qdf_publisher.rs) retain two complete ten-level books on the host, with large five-byte varints and distinct quantities. Their first refresh packs into **exactly 512 + 48 bytes**; a heartbeat is **18 bytes**; the five-second refresh repeats **512 + 48 bytes**. Sequence starts at `u32::MAX` and wraps to zero. CRC is checked with an independent bit-wise implementation before transmission.

A delayed-drain regression emits both full books' `I` messages in the 512-byte packet at t=0 and the continuation at t=2, then requires both next `I` messages at t=5 (not t=7). A third instrument, queued initially but whose `I` is emitted at t=2, is due at t=7. Regressing time changes neither anchor; dirty replacements still follow the captured event. A separate long-stall case completes the old tail at t=20, retains the overdue t=5 deadline, and emits one current refresh rather than historical timer bursts.

Each packet goes through `QdfTxPacket` and its real nine-byte mailbox chunks, the unchanged assembled transmitter, the Rust Brick's SRAM/CPU cycle model, `WireCapture`, and `BookReceiver`. The 512-byte packet needs **57 submissions**. Tests decode the physical host-write commands back into halfwords, reconstruct the four mailbox words, and check the captured packet against every original byte. SRAM words 5..31 remain sentinels: no packet or book has been hidden in extra model SRAM. The receiver publishes the exact two ten-level snapshots; packet loss, bad CRC, pending-event isolation, and refresh recovery remain transactional.

This is a **Rust host/model proof**, not a pin-driven RTL or board test of the new scheduler. The existing pin-only TT bench separately covers the same fixed serializer/host contract. No new scheduler-specific RTL/physical signoff is claimed.

The earlier publisher-only workstream verification used one Cargo job and a 2 GiB process address-space limit. GNU BFD was used for host linking because LLD's virtual address reservation exceeded that limit. `cargo check -p protocol_emulator`, focused QDF `cargo clippy --lib --test ... -- -D warnings`, and formatting checks for the changed Rust files passed. All **54 QDF tests passed**, including the pre-existing optional preloaded RTL test (`--include-ignored`); none were skipped in the final run. The subsequent combined workspace gate passed at that earlier revision; see [verification](verification.md#rust-model) for its scope and evidence. The board-path validation below supersedes the local QDF totals, not that workspace-wide gate.

The unfiltered LLVM JSON report and strict QDF scope audit were recorded on an earlier run whose artifacts were removed on 2026-12-16; the command below regenerates the report. Every executable QDF source (`codec`, `publisher`, `receiver`, `wire`, and `qdf_firmware`) was present: **701/701 lines, 711/711 regions, 72/72 functions**. The `qdf.rs` facade contains only module declarations/re-exports. No coverage exclusions, production test hooks, or lowered thresholds were introduced. The report also contained unrelated crate sources; their coverage is not claimed by this QDF-only test run.

To regenerate the unfiltered report without deleting prior artifacts (the optional RTL test requires `iverilog`/`vvp`):

```sh
CARGO_BUILD_JOBS=1 cargo llvm-cov --locked --no-clean -p protocol_emulator \
  --test qdf_host --test qdf_publisher --test qdf_codec --test qdf_receiver \
  --test qdf_firmware --test qdf_preloaded \
  --json --output-path target/qdf-coverage.json -- --include-ignored --test-threads=1
```

Audit all `src/qdf/*.rs` files plus `src/qdf_firmware.rs` in the JSON `data[].files[]`: require each file to be present and `summary.{lines,regions,functions}.covered == count`, with no filename exclusions. The totals above describe this implementation revision; regenerate them after edits.

## Host codec and receiver semantics

[`qdf`](../crates/protocol_emulator/src/qdf.rs) is host software, not firmware running in the 64-word IMEM:

- `Packet::decode` strictly checks the complete packet, including known message content. `WireCapture` reconstructs mode-0 frames and checks byte/CS boundaries and size, but has no timestamp input for electrical timing checks.
- `BookReceiver` implements the [receiver rules](quaternion_depth_feed_spec.md#7-receiver-rules) with whole-packet structural validation before changes, including sequence tracking. A well-framed but semantically invalid `L` stales only its addressed book; valid sibling messages can still apply. This is the implemented distinction between rules 2 and 6.
- Draft interpretations: instrument IDs are channel-local; the first accepted sequence establishes a baseline; subsequent deviations from wrapping `+1`, including duplicates/reordering, stale that channel before processing the packet. A rejected packet never advances trusted sequence; a missing packet becomes observable only when a later packet arrives.
- Initial `I → L(last)` is accepted, as in vector 1001. Identical definitions preserve state; changed definitions require recovery. `C` starts a pending event but does not publish an empty book: use `C → all-zero L0(last)` for that. Only a last-marked `L` publishes the completed snapshot, even when the event spans packets. Thus vector 1003 alone is not a completed empty-book publication.
- Bounded nonminimal uvarints are accepted and encoded canonically; price sums and event times are widened rather than wrapped. Cross-level ordering is a publisher obligation. These policies resolve draft ambiguities; they are not additional unambiguous wire requirements.

## Hardware limits and verification

### Real TT host path

The [TT loader](info.md) retains its IMEM/configuration/output commands and adds header `30` to
enable the independent serial SRAM host (`31` disables it). Headers are recognized only between
loader commands, with load high. Host mode persists across load transitions and clears on global
reset. The host shares the existing four-way round-robin arbiter: CPU=0, eTPU=1, eFPGA=2, host=3.
It does not replace or bypass the real single `64 × 16` SRAM or change the CPU/ISA/nested topology.

| Pins | Use with SRAM host enabled |
| --- | --- |
| `uio[0]`, `uio[1]`, `uio[7]` | Existing load input, trap output, `pc[5]` output |
| `uio[2]`, `uio[3]`, `uio[4]` | Host SELECT, STEP, MOSI inputs |
| `uio[5]`, `uio[6]` | Host DONE, MISO outputs |
| `uo[0]`, `uo[1]`, `uo[2]` | QDF DATA, SCK, CS (select CPU output view 0) |
| `ui[7]` | Streaming producer request; never used for SRAM serial data |

Host mode changes `uio_oe` from `FE` to `E2`, sacrificing PC debug bits 0–4, **not QDF wires**.
The external driver must wait for enable before driving `uio[4:2]` and release those pins before
disable/global reset. SELECT/STEP need defined levels (for example, pull-downs during turnaround).
This interface is synchronous to the common `clk`, not asynchronous SPI; the port itself adds no
CDC synchronization. The separate Arty host described below forwards that common clock and drives
these pins synchronously; it does not turn this interface into asynchronous SPI.

Each selected transaction sends 23 bits `{write, physical_addr[5:0], data[15:0]}` MSB first, with
STEP enabling each rising clock. Then hold STEP low until DONE and read 16 MISO bits, sampling
**before** each response STEP edge. Deselect for a sampled edge between commands. Writes echo
their value; reads return the SRAM cell. DONE is four clocks after command bit 23 without
contention, at most seven with the other clients contending; poll DONE rather than assuming a
fixed delay. The SRAM output and arbiter response remain registered, not combinational shortcuts.
Partial/ungranted requests can be aborted by deselect; a granted write cannot be rolled back.

For **preload**, keep load high, enable the host, and initialize the converted image via halfword
writes while the CPU remains reset. Leave `ui=FF` as a loader NOP during transfers. Load all 64
IMEM words as above; when finished, deselect, restore runtime `ui` (especially bit 7 low), and drop
load. Keep eFPGA/eTPU writers inactive; global reset clears their active/retained configuration.

For **live refill**, initially load `qdf_stream.hex` and initialize word 4 to zero. Then leave load
low and follow READY → fill words 0–3 → raise `ui[7]` → ACCEPTED → lower `ui[7]` → READY. All
polls/refills use the serial host pins, **without CPU reset**. Individual 16-bit accesses are
arbitrated, but 32-bit words and batches are not atomic: the host must obey this ownership
handshake and not write while the CPU consumes a submission. Longer pauses merely stretch SCK
low. Raw `.mem` still needs validation and transformation on the host; no packet validation, CRC
calculation or byte reversal happens in this SRAM interface.

Load does reset the CPU/eFPGA/eTPU, but not an in-flight host transaction or the arbiter. Thus
raising load is an **abort/restart**, never a live refill. To recover an incomplete packet, discard
its truncated wire frame, reset the CPU with load, finish/deselect the host, explicitly reinitialize
status word 4, restore input 7 low and restart. Global reset additionally disables host mode.
Both resets retain committed SRAM contents; neither undoes an accepted halfword write. See
[full pin sequencing and reset semantics](info.md#qdf-preload-and-live-refill).

### Storage and physical-build limits

The real SRAM is **128 B** (32 CPU words), not the ISA's full encoded address range. A complete 512-byte packet cannot reside there. One uncompressed ten-level quaternion book already needs 160 B before definitions/metadata; separate published and pending copies need 320 B. Autonomous **on-chip** many-instrument publishing or transactional receiving therefore still needs more/external memory or a reduced/compressed scope, plus scheduling and processing hardware/firmware. The implemented Rust publisher and receiver keep that state on the **HOST**; they do not enlarge CPU SRAM or change the CPU, ISA, or nested topology.

The new host RTL is functionally verified, **not physically signed off**. Root `info.yaml` points
to the canonical `tiny_tapeout/info.yaml`, whose nine physical sources use the hardened `MACROS.vh`
views instead of duplicate behavioral modules. `tiny_tapeout/behavioral_sources.f` lists the 17
sources used by RTL simulations, including `br_cpu_sram_client.sv` and `etpu_single.sv`. The
runner reads that behavioral list directly: it gates standalone production-top elaboration, then
both pin benches, against the same manifest-listed design sources and real SRAM model. There is no
parallel hardcoded design source list in the runner.

Physical follow-up has fixed `tiny_tapeout/src/config.json` to the single
`brick/data_sram/u_macro`, and its static configuration-contract tests pass; the old four-macro
configuration warning is obsolete. **This is not physical signoff.** Neither static contracts nor
manifest-driven RTL elaboration prove implemented placement/power connectivity, DRC/LVS,
area or timing closure. The host-enabled RTL is a new revision, not physically qualified by
earlier accepted-stage results or diagnostics. See [build limits](info.md#build-and-verification-limits).

### External storage contract and remaining board requirements

Inspection of the actual production path (`tt_um_protocol_emulator.sv` → `br_brick.sv` → `br_efpga_client.sv` / `br_sram_arbiter` → `br_sram_macro`) confirms that “external” means an **external producer accessing the same internal 64 × 16 SRAM**, not external packet RAM, a DMA ring, or an on-chip 512-byte FIFO. The serial client has a 23-bit command and 16-bit response shift register; these do not add addressable book/packet storage. There is no implemented external DRAM/SRAM/flash controller for QDF state. `host_write_commands` encodes the existing 23-bit port. The additional `TtHost` / dedicated Arty bridge below now execute those transactions on physical pins. Neither is an invented external-memory interface.

The concrete board-capable implementation is now:

- [`TtHost`](../crates/protocol_emulator/src/qdf/host.rs): production duplex-byte-stream driver; initializes all 64 IMEM words (NOP padding), enables the host, initializes **both** status halfwords, starts the CPU, checks write echoes, and follows READY → eight writes → request-high → ACCEPTED → request-low → READY. Every transaction uses the existing physical halfword interface.
- [`HostPublisher`](../crates/protocol_emulator/src/qdf/host.rs): owns `Publisher`, the driver and **one retained ≤512-byte HOST packet**. It polls only when the driver is ready and retains committed bytes before doing transport I/O. Dirty updates, emitted-I refresh anchors, monotonic rejection, message atomicity, CRC and sequence wrap still belong to the unchanged publisher/codec. Books and snapshots remain in host RAM; the retained packet is not put in ASIC SRAM or silently queued ahead.
- [`qdf_board`](../crates/protocol_emulator/examples/qdf_board.rs): real Linux serial `File` backend configured with `stty`, elapsed `Instant` scheduling and UTC timestamps. It demonstrates two ten-level books, sleeps until `next_deadline`, then drains ordered packets. Use the dedicated **1,000,000-baud** image, not the 115200-baud OLED/demo loader. Take exclusive port ownership and reset the adapter before starting; see [board wiring and startup](arty_a7.md#dedicated-qdf-host-image).
- [`arty_a7_qdf_bridge.sv`](../fpga/arty_a7_qdf_bridge.sv): synthesizable UART-to-TT pin controller, with a **registered 10 MHz forwarded clock** from Arty's 100 MHz E3 input. No async SPI assumption. It stages 128 bytes of IMEM in **external-host FPGA RAM**, not packets or books; its buffers do not enlarge the ASIC's single 128-byte SRAM. It waits for host-enable turnaround before driving shared pins, polls DONE with STEP low, samples MISO before stepping, and inserts a deselected TT cycle.

### Error and deadline policy

The adapter accepts one CRC-protected local command at a time and acknowledges it only after completion. This is a **local control protocol, not new QDF wire semantics**. Rust checks the echoed opcode, wrapping local command ID, response CRC, reserved bits and status. Invalid QDF envelopes/message contents are rejected before any pin operation. IMEM cannot boot until all 64 staged words are present.

A physical DONE timeout after 32 TT clocks deselects the host and raises load to stop the CPU. A truncated UART request expires after 100 ms without touching the pins. A lost/corrupt reply, bad echo/status, OS I/O error or absolute transfer deadline poisons `TtHost`: there is **no automatic retry**, including when the sender cannot tell whether the final chunk completed. `HostPublisher::pending_packet()` retains the exact committed bytes and stops further sequence consumption. The CLI saves uncertain packets under `target/qdf-board/` before exiting. These files are evidence, **not replay instructions**. Reset the adapter/TT, discard any truncated receiver frame, and explicitly begin a new session; receivers recover books through fresh I/C/L events. If a persistent receiver is retained, the operator must choose a continuation sequence using the public `Publisher` API; the demo CLI restarts at `u32::MAX` and is not a persistent-session manager.

OS reads must be bounded: the Linux backend uses raw 8N1, no flow control, VMIN=0/VTIME=5 (500 ms per read call, not per complete response). A fragmented `read_exact` can span multiple such waits. The monotonic deadline is checked before status-poll iterations and mailbox writes; it cannot preempt an OS read/write or stop an already accepted hardware command. In particular, the last handshake can finish successfully after the deadline. The example's two-second transfer budget is a stop policy, **not** proof of a two-second wire bound. Start lateness is returned in `HostDelivery`; a late poll coalesces current state and never bursts historical heartbeats/refreshes. USB-UART/OS scheduling, an overloaded instrument set and hardware stalls can still violate one-/five-second delivery goals.

### Current implementation proof and remaining hardware gates

The runner explicitly requires Bash for `ulimit -v` / `ulimit -c`; `shellcheck fpga/check_qdf_host.sh` and `bash -n fpga/check_qdf_host.sh` pass without suppression. `bash fpga/check_qdf_host.sh` passed warning-gated top lint, mapped Xilinx synthesis and the production-rate UART/pin simulation, one job under a 1 GiB address-space limit. The bench uses the manifest-selected **latest cascade-aware production TT top**, with cascade opt-in disabled, and the real synchronous IHP SRAM model; there are no memory setters, replacement CPUs or new production test hooks. `target/fpga/qdf-host/sources.sha256` and `source-stability.log` identify and check the source snapshot across the run.

At **100 MHz Arty / 10 MHz TT / 1 Mbaud**, a valid 512-byte packet passed byte-for-byte with **57 refills**, **1,761,748 TT clocks (176.1748 ms)** total including post-transfer checks and an injected producer pause. CS-low was **1,732,033 clocks (173.2033 ms)**; the minimum observed SCK/setup phase was **52 clocks (5.2 µs)**. A sentinel at physical cell 63 remained unchanged. The bench also checks frame boundaries, DATA stability while SCK is high, CS hold, no runtime reset/load, incomplete/corrupt command rejection, IMEM interlock, write echoes, safe pin ownership, status-high initialization and timeout stop/deselect. These are digital simulation measurements, not electrical timing measurements or a fixed throughput guarantee. The earlier accelerated-UART run is not the basis of these production-rate numbers.

Recorded driver-implementation validation: **62 QDF public tests**, including the optional preloaded RTL test, passed. The subsequent complete GNU workspace run also passes all ordinary tests and all three opt-in production integrations, including QDF preload; see [verification](verification.md#rust-model). The coverage command above now includes `qdf_host`; use an absolute root `target/` directory, one job, no debug info/incremental compilation, and the existing BFD host-linker wrapper when reproducing under the 1 GiB limit (LLD reserves excessive virtual address space). The host service tests exercise 512+48-byte two-instrument refreshes, sequence wrap, delayed-drain I anchors, monotonic rejection, no historical burst, retained failure evidence, stream/protocol/status/echo errors, and real monotonic deadline expiry. The scoped unfiltered LLVM report and strict audit covered all executable QDF library sources: **841/841 lines, 897/897 regions, 84/84 functions**; they were recorded on an earlier run whose artifacts were removed on 2026-12-16. No exclusions, coverage exemptions or production test hooks were added. The facade has only module exports. The unchanged aggregate `cargo xtask coverage` has since passed with 100% lines, regions and functions in 56 source files; see [verification](verification.md#rust-model).

Still required for physical operation:

1. A supported external TT carrier with accessible common clock/reset, all eight `ui` pins, host/load pins, and the three QDF outputs; select/enable the correct TT design. Provide host RAM for books/snapshots and ≥512 retained packet bytes. No external DRAM controller was added to the ASIC.
2. Verify TT I/O voltage, shared ground, level shifters, cable/clock skew and power sequencing. Arty's selected pins are **LVCMOS33**, which is not a claim that direct connection to an arbitrary TT board is safe. The controller launches TT controls 40 ns before its rising clock and samples return pins 60 ns after it; qualified board/ASIC timing must fit, and routed STA must still pass.
3. Supply real board timing budgets to `fpga/arty_a7_qdf.xdc`, review CDC/unconstrained paths/setup/hold/DRC, implement with Vivado and program the exact selected device. No Vivado executable, Arty/FTDI JTAG device or serial port was found in the current environment; no bitstream, routed timing report or physical run is claimed.
4. Confirm that the actual USB-UART backend supports 1 Mbaud and characterize host scheduling/refill throughput for the intended instrument population, then measure QDF electrical timing and recovery on the receiver.
5. For optional ULPI integration, supply the actual PHY part, power/reset/VBUS plan and pin map first. The available `usb_ulpi_fs_cdc_link` interface has separate `sys_clk`/`phy_clk`, sys TX/RX handshakes, result status and PHY-side controls, but no physical part/pin assignment was found. This image does **not** instantiate it or invent a 60 MHz clock, CDC exceptions or electrical constraints. The standalone enumerating FS device is documented separately in [ULPI](usb_ulpi.md); it has no qualified connection to this board image.

### Verification entry points

```sh
# Manifest-driven production TT elaboration + pin-only QDF/legacy tests with real SRAM:
# Requires iverilog/vvp, timeout and the project's IHP PDK models.
# Run cargo xtask tt-precheck pdk first if the PDK is not installed.
sh tiny_tapeout/test/run_qdf.sh

# Full generic RTL lint/synthesis/simulation/trace gate:
cargo xtask sv-check

# Separate host/model/codec/receiver checks:
CARGO_BUILD_JOBS=1 cargo test -p protocol_emulator --test qdf_host --test qdf_publisher --test qdf_preloaded --test qdf_firmware --test qdf_codec --test qdf_receiver -- --test-threads=1

# Older full-Brick harness, NOT evidence of a pin-accessible hardware preload:
cargo test -p protocol_emulator --test qdf_preloaded rtl_preloaded -- --ignored --nocapture
```

[`tb_tt_qdf.sv`](../tiny_tapeout/test/tb_tt_qdf.sv) drives only production TT pins, including IMEM
loading and every SRAM read/write. It uses the real Brick clients, unchanged arbiter and IHP
synchronous SRAM model, with no hierarchical access, SRAM injection, substitute memory or
production test hook. Both benches use the manifest-derived source list; missing production
modules therefore fail before the QDF path can pass. The runner treats compiler/simulator
warnings as failures and requires standalone `PASS` lines. The extracted source list,
elaboration/compile/simulation logs and executables remain in `target/tt-qdf/`.

Coverage includes:

- One-shot 1001/1002/1003: exact specification bytes and CRC fixtures, all SCK/CS timing minima,
  full SRAM readback unchanged after serialization, and no replay.
- Live 1001/1002/1003 plus a 512-byte packet: all 57 refills of the latter, valid forward-compatible
  framing with unknown message types, long host pauses, held request/no replay, no load/reset
  during transfer, and no collision with QDF wires. Eight complete frames total include recovery.
- First/last cells, low/high halfword order, registered response latency, all partial command
  lengths 0–22, ungranted cancellation, committed-write retention, global reset, disable on a
  grant edge, harmless extra response shifts, command/response survival across load transitions,
  payload/header separation, and zero legacy views even with a nonzero host response. An added
  edge sweep checks SELECT/reset/disable at every edge from pre-grant through response-ready,
  including immediate reuse without stale responses.
- Retained lane-0 configuration and output selection with the host enabled: partial host commands
  survive lane-0 loading, pending responses survive ignored lane 1–3 payloads, and host
  enable/disable does not invalidate the loader's retained configuration. Global reset still forgets
  it while preserving committed SRAM.
- Simultaneous CPU, eTPU, eFPGA and host activity through real pin/config paths: contended but
  bounded host completion, isolated responses, correct eTPU result and CPU memory behavior.
- Partial QDF packet abort by load, explicit status reinitialization and successful restart; the
  existing TT loader's `+SELFTEST` is run separately against the same real SRAM model.

The older [preloaded tests](../crates/protocol_emulator/tests/qdf_preloaded.rs) also compare exact
bytes, CRCs, semantic values and wire edges. Their optional full-Brick harness **does** inject
startup SRAM data hierarchically and retains artifacts under `target/qdf_preloaded/rtl/`; that
harness is unchanged and is not the basis for the hardware-host claim above. The Rust runners
still use model memory setters. [Streaming model tests](../crates/protocol_emulator/tests/qdf_firmware.rs)
and host publisher/codec/receiver tests remain distinct from pin-level RTL and do not establish autonomous
hardware operation.

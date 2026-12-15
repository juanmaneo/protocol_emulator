# QDF/1: implemented examples and host models

The [QDF/1 draft specification](quaternion_depth_feed_spec.md) defines the wire format. The examples below bit-bang the existing 32-bit Brick: **DATA = output 0, SCK = output 1, CS = output 2**, with outputs 3–7 low. They require no CPU, [ISA](isa.md), or [nested U-shaped topology](architecture.md#u-shaped-placement) change. The [Tiny Tapeout serial SRAM host](info.md#serial-sram-host-port) provides a real pin-accessible preload and live-refill path, verified through the production TT top and synchronous SRAM model. These are host-fed packet replay/serialization examples, not an autonomous market-data publisher or hardware receiver.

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

[`QdfTxPacket::new`](../crates/protocol_emulator/src/qdf_firmware.rs) checks only size, PacketLen, and CRC; it intentionally permits malformed message content for serializer tests. It is not a substitute for the runners' strict `Packet::decode` validation. Packet construction, CRC, and byte transformation remain host responsibilities.

## Raw `.mem` versus serializer SRAM

The shared `examples/qdf_100{1,2,3}.mem` files contain **raw packet bytes**, packed into little-endian hexadecimal `u32` lines, with zero padding only in the last word. For example, `0102002F` expands to wire bytes `2f 00 02 01`. The runners check the padded length, remove padding using PacketLen, and validate the packet. These files are **not direct SRAM images** for either serializer.

For each group of `n = 1..3` bytes, the host reverses each byte's bits, packs those bytes low-byte first, and adds a sentinel at bit `8*n`. Thus the first three bytes `2f 00 02` become SRAM word `014000F4`. Firmware shifts out the low bit first, restoring MSB-first wire order, and stops before the sentinel. A zero word denotes an unused slot, not a transmitted zero byte.

The preloaded programs use four-word batches at fixed `LD` addresses, with trailing unused words zeroed. The streaming program reuses its three data slots. Addresses here are **32-bit CPU word addresses**; each maps to two physical 16-bit SRAM cells: cell `2*a` holds the low half and cell `2*a+1` the high half. For example, preload CPU word 0 = `014000F4` by writing physical cell 0 = `00F4`, then cell 1 = `0140`. Serial command/halfword bits are MSB first; firmware serialization still shifts its transformed data LSB first to produce MSB-first wire bytes. See the [host transaction format](info.md#serial-sram-host-port) and [shared SRAM map](architecture.md#shared-sram-interface).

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
This interface is synchronous to the common `clk`, not asynchronous SPI; no CDC synchronization
or physical host controller is supplied.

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

The real SRAM is **128 B** (32 CPU words), not the ISA's full encoded address range. A complete 512-byte packet cannot reside there. One uncompressed ten-level quaternion book already needs 160 B before definitions/metadata; separate published and pending copies need 320 B. Autonomous many-instrument publishing or transactional receiving therefore needs more/external memory or a reduced/compressed scope, plus scheduling and processing work. The sample solution leaves that state on the host; it does not require changing the CPU, ISA, or nested topology to replay these vectors.

The new host RTL is functionally verified, **not physically signed off**. Root `info.yaml` points
to the canonical `tiny_tapeout/info.yaml`, now fixed to list the 17 current one-brick dependencies,
including `br_cpu_sram_client.sv` and `etpu_single.sv`, with obsolete cache/bridge/grid sources
removed. Its description and labels now cover the serial host and independent QDF pins. The
runner reads that source list directly: it gates standalone production-top elaboration, then both
pin benches, against the same manifest-listed design sources and real SRAM model. There is no
parallel hardcoded design source list in the runner.

Physical follow-up has fixed `tiny_tapeout/src/config.json` to the single
`brick/data_sram/u_macro`, and its static configuration-contract tests pass; the old four-macro
configuration warning is obsolete. **This is not physical signoff.** Neither static contracts nor
manifest-driven RTL elaboration prove implemented placement/power connectivity, DRC/LVS,
area or timing closure. The host-enabled RTL is a new revision, not physically qualified by
earlier accepted-stage results or diagnostics. See [build limits](info.md#build-and-verification-limits).

### Verification entry points

```sh
# Manifest-driven production TT elaboration + pin-only QDF/legacy tests with real SRAM:
# Requires iverilog/vvp, timeout and the project's IHP PDK models.
# Run cargo xtask sv-check 1 first if the PDK is not installed.
sh tiny_tapeout/test/run_qdf.sh

# Full generic RTL lint/synthesis/simulation/trace gate:
cargo xtask sv-check

# Separate host/model/codec/receiver checks:
cargo test -p protocol_emulator --test qdf_preloaded --test qdf_firmware --test qdf_codec --test qdf_receiver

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
and host codec/receiver tests remain distinct from pin-level RTL and do not establish autonomous
hardware operation.

# Live-refill Full-Speed TX: constrained uncached-Brick increment

This is **not** a general USB controller or a replacement for the existing
contention-tolerant staged transmitter. It removes the 155-slot *TX* capacity
limit on the current **uncached Rust Brick**, provided the caller meets a strict
memory-service and producer deadline contract. The 90-slot RX path is unchanged.
Follow the [repository rules](../coding_rules/README.md).

## Implemented interface

`usb::firmware::FullSpeedTxStream::new` accepts OUT/IN/SETUP, SOF,
ACK/NAK/STALL, and DATA0/DATA1 with at most 1023 payload bytes. It rejects
HS-only PIDs and oversized DATA with typed errors. The endpoint's packet-size
limit remains the caller's responsibility: 1023-byte packets are appropriate
only for FS isochronous traffic, **not** bulk/control/interrupt traffic.

The host prepares CRC, stuffing, NRZI, and EOP. `chunks()` returns bounded
host-side storage as 16-bit chunks, eight two-bit D+/D- samples per chunk,
chronological least-significant pair first. The waveform starts with SYNC,
not preceding idle. The last chunk includes SE0/SE0/J and is padded with J.
Zero is reserved as an end descriptor, not included in `chunks()`.
`packet_slots()` excludes padding and includes SYNC through EOP J.

`compile_full_speed_stream_transmitter()` assembles
[`usb_fs_stream_tx.asm`](usb_fs_stream_tx.asm), a **52-word** one-shot image.
Its generated listing is [`usb_fs_stream_tx.hex`](usb_fs_stream_tx.hex).

| CPU word | Physical 16-bit SRAM words | Purpose |
| --- | --- | --- |
| 0 | 0, 1 | Initial chunk, zero upper half |
| 1 | 2, 3 | Live next-chunk mailbox, zero upper half |
| 2 | 4, 5 | Consumption sequence, initially zero |

Only **12 of 128 SRAM bytes** are reserved, independently of packet size. There
is no packet-sized target FIFO, hidden extra SRAM, DMA, or changed CPU instruction.
Four CPU registers are used. All existing firmware APIs and images are unchanged.

1. Reset the Brick; input 7 must start low. Load the image. Firmware drives idle J.
2. Preload chunk 0 at CPU word 0 and chunk 1 at word 1 (zero if absent). Clear
   word 2. Both data upper halves must stay zero for the entire transfer.
3. Raise input 7. External hardware must supply USB bus ownership/output enable.
4. The CPU emits the current chunk, loads its successor from word 1 during slot 0,
   and stores sequence 1, 2, ... during slot 1. After sequence n, refill word 1
   with chunk n+1 or zero at the end. Write **only physical SRAM word 2**; never
   change a chunk during its load or write either status half.
5. The next zero descriptor ends the stream after the current chunk. Status becomes
   `FULL_SPEED_STREAM_TX_COMPLETE` (`0x0000ffff`) after at least eight J clocks.
   This value fits in the low physical half: observing it does not depend on a
   torn 32-bit read. The firmware parks; a held start signal does not replay.
6. Reset the CPU/Brick before another packet. Loading IMEM alone does not reset PC.

**Only outputs 0 and 1 are USB pins. Outputs 2..7 carry future packed samples.**
Do not connect those upper outputs as output-enable, status, or unrelated GPIO.

## Timing, producer, and arbitration contract

Every in-packet CPU `LD` and `ST` must occupy **exactly five EX clocks**, as on
an uncontended uncached Rust `Brick`. Both physical halfword requests must win
immediately. The CPU still uses the real shared arbiter; the producer may access
SRAM between those requests. This is *scheduled sharing*, not tolerance of
arbitrary competing SRAM traffic.

For the first output edge of a chunk at time t:

- slot 0 is at t; the successor load runs in the five-cycle budget there;
- slot 1 is at t+8; the consumed-mailbox sequence is published there;
- slot 2 is at t+16; the demonstrated external serial producer starts its refill;
- the next chunk starts at t+64, which is the next mailbox read deadline.

A 23-bit serial eFPGA write command, GO edge, and response complete within this
window. The tests use visible SYNC to anchor an external 64-clock feeder cadence,
then perform all initial writes, refills, and the zero terminator through the
**existing serial eFPGA client and shared arbiter**. They do not use `set_word`
or `set_sram`. Their public SRAM reads only assert status; they do not schedule
the producer or supply data. A hardware feeder must likewise account for every
clock spent observing status: **zero-cost host polling is not a hardware design**.
The tests keep eTPU idle during successful transfers and verify an actual eTPU
request can stretch the waveform when that contract is violated.

With the contract met, all slots are eight clocks, including live loads/stores,
chunk boundaries, EOP, and padding. At a nominal 96 MHz CPU clock this is FS
12 Mb/s, not physical timing-closure or USB compliance evidence.

There is **no underrun detector**. Missing a refill repeats stale slots; arbitrary
contention stretches slots; a producer-supplied premature zero ends the stream.
These are caller contract violations, not safely handled USB error paths. Do not
use the image on `IdealMemory`, a narrower CPU, or the **cached production RTL**:
cache hits/misses and coherence change the load/store timing. No RTL implementation
or signoff is claimed for this increment.

## Verification

From the repository root (cached dependencies, one build job):

```sh
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR=target cargo check -p protocol_emulator --offline
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR=target cargo test -p protocol_emulator --offline --test usb_firmware_stream_tx
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR=target cargo clippy -p protocol_emulator --offline --lib --test usb_firmware_stream_tx -- -D warnings
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR=target cargo xtask examples usb_fs_stream_tx
```

The six integration tests exercise an independent CRC/NRZI/stuffing wire oracle,
exact per-cycle pin levels and output edges, live successor loads, all three
reserved SRAM words, held-start non-replay, full-speed token/handshake/SOF packets,
and DATA0/DATA1 payload lengths 0, 1, 8, 16, 64, and 1023 (all `ff`, stressing
stuffing). Additional cases reject HS-only PIDs and 1024-byte DATA, demonstrate
stale replay on missing refill, and show broken timing under unscheduled eTPU
contention. A listing-equivalence test prevents stale checked-in machine code.

Targeted LLVM coverage for the new production module reaches 100% lines, regions,
and functions; there are no coverage exclusions, new test hooks, or lint
suppressions. The subsequent combined workspace run and unchanged strict coverage
gate also pass; see [verification](../docs/verification.md#rust-model) for the
aggregate scope and retained evidence.

## Exact remaining requirements

- A timing-safe production-RTL memory contract (for example an agreed uncached
  port or deterministic local staging) and a proven arbitration budget before
  this image can run on the cached Brick/TT top. No canonical top/cache edits
  were made here, and no equivalent RTL timing is implied.
- A production feeder/controller with explicit deadlines, underflow detection,
  safe abort and bus ownership; the current stream deliberately trusts its feeder.
- Streaming RX beyond 90 slots, with bounded publication/drain policy and an
  overrun detector. The old contention-tolerant register capture stays intact.
- Target-side SYNC/PID/stuffing/CRC/length validation and endpoint/token state;
  then automatic replies within measured FS turnaround limits. None are present
  in this TX-only increment; host encoding must not be called target validation.
- PHY/electrical integration, clock tolerance/recovery, output-enable control,
  and physical timing/USB compliance checks. No HS capability is introduced.

The separate ULPI and SuperSpeed workstreams are not modified or integrated here.

# Bounded Full-Speed CPU capture

[`usb_fs_capture.asm`](usb_fs_capture.asm) is executable firmware for the existing **32-bit**
Brick CPU. [`usb_fs_capture.hex`](usb_fs_capture.hex) is its generated 63-word instruction image.
It receives runtime pin levels, not a packet compiled into the instruction image.

## Running and loading

From the repository root:

```sh
cargo xtask examples usb_fs_capture
cargo test -p protocol_emulator --test usb_firmware_capture -- --nocapture
# Requires iverilog/vvp and the project's IHP PDK under target/pdk:
cargo test -p protocol_emulator --test usb_firmware_tt_capture -- --include-ignored --nocapture
```

The model integration tests execute the actual Rust `Brick` with its shared SRAM, CPU port,
eTPU and serial eFPGA client; they do not substitute `IdealMemory`.

The separate `usb_firmware_tt_capture` suite runs the **production Tiny Tapeout top** and
synchronous IHP SRAM model. Its runner, `tiny_tapeout/test/run_usb_fs_capture.sh`, derives
behavioral sources from `tiny_tapeout/behavioral_sources.f`. Firmware is loaded using the byte loader, the mailbox
is initialized and read using serial SRAM host pins, and waveforms enter on `ui_in[1:0]`.
There are no hierarchical memory reads/injections or replacement CPU/SRAM modules. All 29
vectors check exact raw samples; Rust then validates the packets/errors on the host. One
hostile phase probe checks sampling at clock four of each eight-clock slot across all six
registers. Phased serial requests also exercise arbitration during publication. Artifacts
and logs stay in `target/tt-usb-fs-capture/`. This is digital RTL simulation, not a physical-board
or timing-closure claim.

`cargo xtask sv-check 1` and both cocotb wrapper suites require these dedicated model/RTL
prerequisite tests rather than treating this example as a constant-input program. Missing
Icarus/PDK prerequisites fail the gate; the opt-in RTL test is not silently skipped there.

For a simulator/loader integration, use `usb::firmware::compile_full_speed_receiver()` and
`Brick::load()`, or load the hex image into the same 64-word instruction memory. Use a fresh/reset
CPU; loading instruction words alone does not restart its program counter.

1. Reserve CPU SRAM words **0 through 6** (physical 16-bit SRAM words 0 through 13). Initialize
   CPU word 6 to zero. Other clients may use the rest of SRAM, but must not write this mailbox.
2. Disable the external USB output driver. Supply D+ on input 0 and D- on input 1. The firmware
   drives only output 7 as a local armed indication; it is **not** a USB output-enable signal.
3. Wait for output 7 to rise, then hold idle J (`01`) for at least eight clocks before SYNC's
   first K (`10`). A first D- high triggers capture; framing is not checked by the CPU.
4. The CPU samples exactly 90 slots at eight-clock spacing, including SYNC and any EOP. It stores
   all samples only after the fixed capture window, then publishes **3** in CPU SRAM word 6.
5. Once word 6 is 3, read words 0 through 5. `unpack_full_speed_rx_capture()` returns the raw
   chronological samples. `decode_full_speed_rx_capture()` validates the first packet **on the
   host** and returns a packet or typed error. Status 3 means capture complete, not packet valid.
6. Reset the CPU/Brick and reload before receiving another packet. The parked program never
   rearms or overwrites the completed capture.

Each capture word contains 15 two-bit pin samples: earliest in bits 30:29, latest in bits 2:1;
bits 31 and 0 are zero. Sample bit 0 is D+, bit 1 is D-. SE0 (`00`) and SE1 (`11`) are retained,
not normalized into J/K. Unrelated input pins are masked out by the CPU.

## Why SRAM stalls cannot stretch the sampling grid

The older per-slot-store handshake program samples twelve clocks apart on an uncontended Brick,
not eight: each 32-bit store requires two 16-bit SRAM accesses and at least five EX cycles.
This firmware instead packs all samples into R2 through R7, with no LD/ST during sampling.
Its taken loop branch costs three clocks; the final not-taken branch plus initialization of the
next register costs the same three clocks. Tests check the exact sampling phase across every
register boundary, not just whether a decoded packet happens to match.

Only publication uses SRAM. Contention can delay completion, but cannot change the captured
samples. The status store follows all six completed sample stores; its low-half publication is
safe to observe even before its own high-half write finishes.

## Limits

- Nominal Full Speed requires a **96 MHz CPU clock**, for eight clocks per 12 Mb/s bit. There is
  no physical timing-closure, asynchronous input synchronization, clock recovery or jitter claim.
- Capacity is **90 slots including SYNC, stuffing, PID, CRC and EOP**. This covers ACK/NAK/STALL,
  OUT/IN/SETUP tokens, SOF, every DATA0/DATA1 payload up to five bytes and some six-byte payloads.
  Seven-byte payloads cannot fit. It does not support maximum-size USB packets.
- The host checks SYNC, PID/complement, stuffing, CRC5/CRC16, SE1 and the first SE0/SE0/J EOP.
  It rejects missing/truncated EOP with `CaptureWindowExceeded`; that error cannot distinguish an
  overlong packet from an absent EOP. The CPU always stores the bounded prefix without wrapping.
- The fixed window continues after a short packet. Host decoding ignores samples after its first
  valid EOP, so this is not a multi-packet receiver. Waiting for a start has no timeout.
- No on-CPU PID/CRC/stuffing validation, autonomous response, endpoint state, enumeration,
  transaction turnaround, bus reset handling or general USB compliance is implemented.

The dedicated model and TT RTL tests inject valid and invalid waveforms through the CPU pins,
check the stored samples, and only then invoke host validation. They also exercise exact-capacity/overflow cases,
one-shot behavior, unrelated input bits, and competing real Brick SRAM clients.

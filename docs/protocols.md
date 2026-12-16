# Protocol programs: pin maps and timing

Each protocol is a program in `examples/` (source `.asm`, listing `.hex`). The emulator
only sees logic levels on its pins. Electrical details (level shifting, open-drain
buffers, line termination) belong to the board and are outside this document.

Pins are numbered by bit: `pins_out` bit 0 is pin 0, and so on. `pins_in` uses the same
numbering. Bits that a program does not use stay 0 on the output.

## Summary

| Protocol | Example | `pins_out` | `pins_in` |
| --- | --- | --- | --- |
| UART 8N1 transmitter | `uart_tx.asm` | bit 0 TXD | none |
| RS-232 echo 8N1 | `rs232_echo.asm` | bit 0 TXD | bit 0 RXD |
| SPI master, mode 0 | `spi_master.asm` | bit 0 MOSI, bit 1 SCK, bit 2 CS# | bit 7 MISO |
| I2C master, write | `i2c_write.asm` | bit 0 SDA, bit 1 SCL | bit 0 SDA, bit 1 SCL |
| I3C master, SDR write | `i3c_write.asm` | bit 0 SDA, bit 1 SCL | bit 0 SDA, bit 1 SCL |
| GPIB talker (IEEE-488 source handshake) | `gpib_talker.asm` | bits 0..6 DIO1..DIO7, bit 7 DAV | bit 0 NRFD, bit 1 NDAC |
| Camera Link base serializer | `camera_link.asm` | bits 0..3 X0..X3, bit 4 CLK | none |
| Wait and echo (test pattern) | `wait_echo.asm` | copies `pins_in` | `pins_in` |
| USB 1.1 low-speed ACK | `usb_ls.asm` | bit 0 D+, bit 1 D− | none |
| USB 1.1 full-speed OUT token | `usb_fs_token.asm` | bit 0 D+, bit 1 D− | none |
| USB 1.1 full-speed IN token | `usb_fs_in.asm` | bit 0 D+, bit 1 D− | none |
| USB 2.0 full-speed SOF | `usb_fs_sof.asm` | bit 0 D+, bit 1 D− | none |
| USB 2.0 full-speed DATA0, one byte | `usb_fs_data0_ff.asm` | bit 0 D+, bit 1 D− | none |
| USB 2.0 full-speed DATA0, two bytes | `usb_fs_data0_ff_ff.asm` | bit 0 D+, bit 1 D− | none |
| USB 2.0 full-speed DATA1, one byte | `usb_fs_data1_ff.asm` | bit 0 D+, bit 1 D− | none |
| USB 2.0 full-speed DATA1, two bytes | `usb_fs_data1_ff_ff.asm` | bit 0 D+, bit 1 D− | none |
| USB 1.1 full-speed ACK | `usb_fs_ack.asm` | bit 0 D+, bit 1 D− | none |
| USB 1.1 full-speed NAK | `usb_fs_nak.asm` | bit 0 D+, bit 1 D− | none |
| USB 1.1 full-speed STALL | `usb_fs_stall.asm` | bit 0 D+, bit 1 D− | none |
| USB 2.0 bounded full-speed capture | `usb_fs_capture.asm` | bit 7 armed; external USB output drivers disabled | bit 0 D+, bit 1 D−; SRAM result mailbox |
| USB full-speed external serializer | `usb_cpu_tx.asm` | token/valid bus to added `usb_cpu_tx` peripheral, not D+/D− | peripheral acknowledgement/status and producer request |
| QDF/1 packet replay | `qdf_1001.asm`, `qdf_1002.asm`, `qdf_1003.asm` | bit 0 DATA, bit 1 SCK, bit 2 CS | none; requires SRAM preload |
| QDF/1 streaming serializer | `qdf_stream.asm` | bit 0 DATA, bit 1 SCK, bit 2 CS | bit 7 local feeder request; SRAM mailbox |

QDF uses packet/edge comparisons with explicit SRAM prerequisites, described [below](#qdf1-depth-feed).
The [bounded USB capture](../examples/usb_fs_capture.md) requires live input and serial-host readback;
its dedicated suites run on the Rust Brick and production Tiny Tapeout RTL. The other protocol fixtures are checked cycle by cycle in `crates/protocol_emulator/tests/proto_*.rs` (see
[verification.md](verification.md#rust-model)). Test names say what is checked, for example
`each_bit_is_twenty_three_cycles_with_sck_high_for_ten` (SPI) and
`bit_period_off_by_one_fails_to_decode` (UART and RS-232).

## Start-up

The pipeline fill is described in [isa.md](isa.md#4-pipeline). The first pin change in the
examples is at cycle 6 or later: the UART idles high at cycle 6, and SPI and I2C drive
their idle levels at cycle 7. A peer must ignore the pins before cycle 7.

## UART and RS-232

- Frames are 8N1: a start bit (0), eight data bits LSB first, and a stop bit (1). Each bit
  takes 16 cycles, so a frame takes 160 cycles.
- `uart_tx.asm` sends "Hi" (0x48, 0x69) back to back on TXD and repeats the pair every 320
  cycles.
- `rs232_echo.asm` waits for a start edge on RXD, samples each data bit at its centre, and
  sends the same byte back on TXD with the same bit period. The
  echoed start bit begins 160 cycles after the received start edge, and the receiver
  ignores its input until cycle 322 after that edge.
- Only logic levels are modelled. There is no RS-232 voltage, no RTS/CTS, no parity.
  A MAX232-class transceiver inverts and level-shifts, so logic 1 (idle, mark) on the pin
  becomes the negative RS-232 level.

## SPI, mode 0

- SCK idles low. CS# is active low and idles high.
- MISO is sampled while SCK is high.
- Frames are 8 bits, MSB first. Each frame sends the byte received in the previous frame,
  so MISO data appears on MOSI one frame later.
- A bit takes 23 cycles. SCK is high for 10 of them. MOSI changes only while SCK is low.

## I2C master (write)

- Both lines are open drain: write 0 to pull a line low, and 1 to release it to the pull-up.
  The input pins read the bus levels.
- The program writes 0xAB to register 0x10 of the device at 7-bit address 0x50, then sends
  STOP and starts again. A NACK on any byte (for example from a busy EEPROM) sends STOP and
  restarts the transaction.
- Modelled: START, STOP, the 8-bit address with R/W = 0, ACK checks, MSB first.
- Not modelled: clock stretching, multi-master arbitration, repeated START, reads.

## I3C master (SDR private write)

- Same pins and open-drain convention as I2C.
- The header is 0x54 (dynamic address 0x2A << 1, write). It is acknowledged like an I2C
  address. Two data bytes follow: 0x3C and 0x07.
- Each data byte has a ninth bit T, the odd parity of the byte: T = 1 for 0x3C (four ones)
  and T = 0 for 0x07 (three ones). The target does not acknowledge data bytes.
- A NACK on the header sends STOP and restarts, as in I2C.

Not verified against the MIPI I3C specification:

- Whether the target must acknowledge the header with the 9th bit pulled low, and whether the
  master should check it. The example and the test model both do this.
- Whether SDR traffic uses push-pull drive after the header. The example keeps open-drain drive
  for every bit.

Not modelled: broadcast addressing (0x7E), CCC commands and dynamic address assignment. The
example addresses the target directly.

## GPIB talker (IEEE-488 source handshake)

- The data is 7 bits, on DIO1..DIO7 (DIO8 is not driven), so the counter runs 0x00..0x7F.
- DAV, NRFD and NDAC are 1 when asserted: data valid, listener not ready, and data not yet
  accepted.
- Positive logic inside the chip. An external transceiver converts to the bus's negative,
  open-collector logic.
- Each byte follows the handshake in order: wait for NRFD low; put the data and DAV on the
  lines together; wait for NDAC low; release DAV with the data still held; wait for NDAC
  high. With a prompt listener a byte takes 15 cycles.
- Not modelled: EOI, ATN, listener-side states, and the 8th data line.

## Camera Link base configuration

- Each pixel clock has 7 slots of 6 cycles (42 cycles per pixel clock). In slot s the data
  lanes carry bit s of their 7-bit lanes, LSB first, and CLK is 1111000 over slots 0..6.
  The 28-bit word is 0x96CD555, so X0..X3 carry 0x55, 0x2A, 0x33 and 0x4B.
- The bit order and clock pattern follow the Channel Link serializer convention as remembered by
  the author. They are **not verified against the Camera Link specification**; check them against
  the standard before real hardware use.
- Only the transmit side is modelled. There is no LVDS, no camera control (CC) lines and
  no serial communication channel.

## USB 1.1 low-speed ACK

`usb_ls.asm` sends one fixed ACK handshake packet and then leaves the bus at J:

- D+ is `pins_out` bit 0 and D− is bit 1. For low speed, J is `10`, K is `01`, and SE0 is `00`.
- The trace contains an idle-J bit time, the SYNC field (`0x80`), ACK PID (`0xD2`, LSB first), two bit times of SE0, and one J bit time.
- Bits use NRZI: a zero changes J/K state and a one keeps the current state. The ACK data has no run of six ones, so it does not need a stuffed bit.
- Each bit is exactly 64 CPU cycles, checked in `proto_usb_ls.rs`: `out` plus `dly 62` when the
  line changes, `dly 63` when it holds. Assuming a nominal 96 MHz clock, that is 666.7 ns and
  1.5 Mbit/s (derived, not measured). The ±1.5% low-speed tolerance corresponds to 94.56–97.44 MHz
  for this 64-cycle bit time; the configured clock has not been physically verified.
- Rust checks the 20 slots against `UsbPacket::low_speed_line_states`; the CPU example emits each
  for 64 cycles. `UsbPacket::decode_low_speed_clock_samples` decodes normalized J/K/SE0 samples on
  the aligned 64-clock grid, without clock recovery. `usb::firmware::compile_low_speed_packet` also
  compiles supported OUT/IN/SETUP, DATA0/DATA1 and ACK/NAK/STALL packets into unrolled CPU programs
  when they fit the 64-word memory; it rejects SOF and High-Speed-only PIDs. Firmware tests check the
  generated polarity, timing and decoded packet. The CPU example remains transmit-only. These checks
  do not establish clock tolerance or electrical compliance.
- Logic levels only. The board must provide the low-speed pull-up, open-drain behaviour and
  electrical protection. The example does not receive tokens, wait for a host or retry.

This is the first USB increment, not general USB support. The USB 2.0 specification sets a
12.000 Mb/s full-speed transmit rate (±0.25% for full-speed-only functions) and limits source
jitter to ±2 ns between consecutive differential transitions and ±1 ns for paired transitions
(sections 7.1.11 and 7.1.13.1.1). No test checks the jitter limits or the ±0.25% and ±1.5% rate tolerances. The specification is available from the
[USB-IF USB 2.0 document archive](https://www.usb.org/sites/default/files/usb_20_20250603.zip).

## USB 1.1 full-speed

`usb_fs_token.asm` sends an OUT token to address 7, endpoint 0, `usb_fs_in.asm` sends an IN token to the same address and endpoint, and `usb_fs_ack.asm`, `usb_fs_nak.asm` and `usb_fs_stall.asm` send the ACK, NAK and STALL handshakes. Both drive D+ on `pins_out` bit 0 and D− on bit 1, with full-speed levels: J is `01` (D+ high), K is `10` and SE0 is `00`. A bit is 8 cycles: 83.3 ns at the nominal 96 MHz clock, exactly one 12 Mb/s bit time. The line is NRZI-encoded, and the token is bit-stuffed. The token program is 54 words and the ACK is 32 words, both within the 64-word memory.

The reusable Rust model in `crates/protocol_emulator/src/usb.rs` encodes and decodes OUT/IN/SETUP, SOF, DATA0/DATA1 and ACK/NAK/STALL packets, including PID checks, CRC5/CRC16, bit stuffing, NRZI and EOP. The shared Full-Speed decoder limits DATA payloads to 1023 bytes (USB 2.0 §8.4.4), including for clock samples and firmware pin captures; a CRC-valid 1024-byte payload is rejected. It also rejects High-Speed-only PING, DATA2, MDATA and NYET PIDs. High-Speed framing accepts those PIDs, but does not implement link negotiation, timing or PHY behavior.

`UsbPacket::decode_full_speed_clock_samples` also decodes normalized J/K/SE0 samples taken once per emulator clock at eight clocks per bit. It requires the emulator's aligned clock grid and does not perform clock recovery or model receiver tolerance; it is not CPU receive firmware.

`FullSpeedReceiver` incrementally accepts one normalized J/K/SE0 sample per nominal 96 MHz clock. A J-to-K edge anchors the eight-clock bit grid, with each bit sampled at its center. Its capture is bounded by the largest stuffed 1023-byte DATA packet. It emits packets only after EOP and shared SYNC, PID, stuffing and CRC validation, discards partial state after success or error, and can receive subsequent packets. `finish` rejects an incomplete finite capture; `reset` discards partial state. Idle/reset SE0 outside a packet is ignored, not interpreted as a bus reset. This is a software stream decoder, not CPU firmware, physical clock recovery, receiver-tolerance validation or electrical compliance.

`FullSpeedDevice` routes tokens by address and endpoint, pairs OUT/SETUP tokens with data, returns IN data or NAK/STALL for non-isochronous endpoints, and retires those IN packets on host ACK. `FullSpeedHost` can send bulk OUT transfers in maximum-sized DATA packets and collect bulk IN packets until a short packet or the caller's length limit; this packet-bus API does not model retry timing. Its control endpoint serves one device descriptor, indexed configuration descriptors and configured UTF-16LE string descriptors for up to 126 language IDs. It supports SET_ADDRESS, GET/SET_CONFIGURATION, GET/SET_INTERFACE, GET_STATUS for device, interface and endpoint recipients, SET/CLEAR_FEATURE(ENDPOINT_HALT), and the device remote-wakeup feature. Interface selections and remote-wakeup state are applied after the status ACK. Descriptor-declared endpoints gate non-control traffic by the active configuration and alternate setting; the application must separately configure each endpoint's packet state. Full-speed isochronous endpoints use DATA0 without ACK/NAK handshakes or retries; `bInterval` means `2^(bInterval-1)` frames. An IN poll with no queued payload gets no response but consumes its interval. Configuration and alternate-setting changes reset affected endpoint halts and DATA toggles. Halt changes also take effect after the status-stage ACK, and clearing a halt resets that endpoint's DATA toggle to DATA0. `FullSpeedHost` reads every indexed configuration during enumeration, validates its interface alternate settings and endpoints, and selects the first configuration. Its standard-request helpers can read and change the current configuration and interface alternate settings; it can also explicitly fetch and validate language-ID and string descriptors, but does not request them during enumeration. `FullSpeedHost` also provides endpoint GET_STATUS and SET/CLEAR_FEATURE(ENDPOINT_HALT) helpers; clearing a halt resets the host-side toggle. It tracks DATA toggles, ACKs non-isochronous received data, suppresses duplicates and offers bounded non-isochronous OUT/IN and control-stage retries after no response. It can also complete multi-packet class/vendor IN and OUT control requests when the device has the exact request configured; retry variants bound attempts for missing responses at each stage. Completed OUT payloads are exposed to the application; class-specific behavior is not built in. NAK is returned to the caller without retry; timed polling and wall-clock timeouts are not modeled. The host emits SOF frames with a cyclic 11-bit number on demand and schedules interrupt and isochronous IN/OUT transfers using transfer-type-specific descriptor intervals against caller-supplied frame numbers. The caller controls SOF cadence, and each periodic transfer must use the latest frame returned by that host's SOF call. Packet-level bus reset restores the device address, configuration, interface selections, endpoint halts and DATA toggles, and clears host toggles; an unacknowledged non-control IN payload is retained for retransmission. Electrical reset signaling and duration are outside the model. USB class-specific behavior, timed polling, timeouts and the electrical PHY are not implemented; applications must configure class/vendor control requests explicitly.

`proto_usb_fs.rs` checks the fixed CPU examples against the packet encoder cycle by cycle. DATA0 and DATA1 each have fixed one-byte (`0xFF`) and two-byte (`0xFF 0xFF`) payload examples. `usb::firmware::compile_full_speed_packet` also compiles supported packet values into unrolled 8-bit CPU programs, as long as the image fits the 64-word instruction memory; some payloads exceed that limit. `cargo xtask usb-fs-data data0 FF 01` prints a NOP-padded 64-word DATA0 image; use `data1` for DATA1 and omit bytes for a zero-length packet. This is generated transmit firmware, not runtime-variable transfer support or packet reception.

`usb::firmware::compile_full_speed_transmitter` instead builds a reusable **59-word, 32-bit CPU**
program. `FullSpeedTxBuffer` prepares a runtime-selected packet's CRC, stuffing and NRZI samples
in host software, packing up to **155 bit slots** into CPU data words 0–4. The firmware publishes
READY in word 5; the producer writes all five words while READY and request pin 7 is low, then
holds the request high until COMPLETE. The CPU stages every word from shared SRAM before SYNC
and transmits entirely from registers. Lowering the request rearms it without replacing the
instruction image; a held request never retransmits. The status and waveform words must not be
overwritten by another SRAM client during this handshake.

Tests on the actual Rust `Brick`, including simultaneous eFPGA/eTPU SRAM contention, check eight
clocks per bit across register boundaries, exactly sixteen clocks of SE0, and at least eight
clocks of J before completion. Stalling loads/stores occur outside the timed packet. Capacity
is stuffing-dependent and does not cover arbitrary maximum-sized DATA packets. This is bounded
runtime-variable transmission at a nominal **96 MHz**, not target-side CRC generation,
USB response-turnaround assurance or physical timing closure. External hardware still
controls output enable and bus ownership; the firmware drives J while idle.

The separate [`usb_fs_stream_tx`](../examples/usb_fs_stream_tx.md) experiment uses 52 instructions
and 12 SRAM bytes to stream DATA0/DATA1 payloads through 1023 bytes, with host-side CRC, stuffing
and NRZI generation. `FullSpeedTxStream` feeds an eight-slot live-refill window through the Rust
Brick's real shared arbiter. **Every memory access must take exactly five EX clocks**, as on the
scheduled, uncached Rust Brick. This is not production-RTL support: contention stretches slots,
late refill replays stale data, and there is no safe underrun detection. Outputs 2–7 expose
lookahead data. The conformance runners require its dedicated model suite rather than claiming
cached RTL equivalence.

The [`usb_cpu_tx`](../examples/usb_cpu_tx.md) path instead uses **51 instructions and 16 SRAM
bytes** with an explicit external **16 × 7-bit FIFO peripheral**. `UsbCpuTxPacket` prepares
host-side CRC/stuffing/NRZI tokens; the unchanged production CPU feeds them through GPIO while
the peripheral owns the eight-clock bit grid, EOP and output enable. Cache/arbitration stalls
therefore do not stretch a slot. Starvation or abort after launch produces an invalid-stuffing
tail before EOP/OE release rather than replaying stale data or accidentally accepting a shorter
packet. A held request cannot replay a record. Pin-only tests compose the actual TT manifest
and IHP SRAM with this additional hardware for DATA0/DATA1 through 1023 bytes. Producer service
must still meet the finite FIFO budget; this is peripheral-assisted TX, not CPU-only bitbanging,
a canonical-top change or an automatic USB transaction engine.

Separately, `usb::firmware::compile_full_speed_handshake_receiver` generates a 64-word, one-shot CPU capture program for runtime-selected ACK, NAK or STALL waveforms. It waits for idle D+ and then K/D−, captures 19 bit slots eight clocks apart into data-memory words 0–18, sets word 19 from zero to one on completion, and parks without rearming. The packet must arrive after arming. **The timing requires single-cycle stores, as in `Cpu` with `IdealMemory`; memory stalls invalidate it.** The program emits no OUT instructions, so external hardware must disable the output driver. `decode_full_speed_capture` validates the captured D+/D− bytes in software, rejects SE1 and ignores unrelated upper pin bits. That decoder can also process larger externally acquired token/DATA captures within the Full-Speed DATA limit, but the CPU program captures handshakes only. On the actual stalling `Brick`, its samples are twelve clocks apart even without contention, not eight. There is no timeout, general CPU token/DATA receiver or automatic response.

The newer [`usb_fs_capture.asm`](../examples/usb_fs_capture.md) is a **63-word, 32-bit CPU**
program that captures **90 raw two-pin slots** entirely in registers, eight clocks apart, then
publishes six SRAM words and completion status 3 in word 6. It therefore tolerates SRAM contention
without stretching the sampling grid. The caller initializes status to zero, disables the external
USB output driver, waits for output 7 (armed), and supplies idle J before the packet. Host software
unpacks the samples and checks PID, stuffing, CRC and EOP. The window fits handshakes, tokens, SOF,
all DATA payloads through five bytes and some six-byte payloads; a missing EOP or longer packet
returns a capture-window error. It is one shot, not continuous reception or target-side validation.
Real-Brick tests and **29 pin-only production-wrapper vectors** check capture, publication and
host decoding through the actual loader/SRAM host, without hierarchical memory access.

The tests do not check USB timing compliance; the cycle-level model shows the bit grid only. One cycle is about 10.4 ns, greater than the ±2 ns source-jitter limit, and the ±0.25% full-speed rate tolerance corresponds to 95.76–96.24 MHz (derived). The configured clock has not been physically verified, and the board must provide the D+ pull-up and electrical protection. The packet-level bus-reset API does not model the required electrical reset state or duration.

## Higher USB speeds

The Rust packet model encodes and decodes USB 2.0 High-Speed packet slots with 32-bit SYNC and eight-bit EOP, including PING, DATA2, MDATA and NYET. `usb::high_speed::HighSpeedBulkOutEndpoint` models a bounded bulk OUT receive queue: it accepts DATA0/DATA1, suppresses duplicate delivery, reports ACK/NAK/NYET/STALL, and responds to PING according to available buffer space. `HighSpeedBulkOutDevice` pairs OUT tokens with DATA packets for one configured address and endpoint and routes PING readiness responses. `HighSpeedBulkOutHost` segments payloads at 512 bytes and manages packet-level DATA toggles, NAK retransmission and PING polling after NYET. `HighSpeedBulkInEndpoint` and `HighSpeedBulkInDevice` queue one endpoint's payloads, repeat unacknowledged DATA packets and advance the toggle only after ACK. `HighSpeedBulkInHost` ACKs DATA, suppresses duplicates, retries NAK, and ends a read on a short packet or its requested byte count; it reports when a final packet exceeds that count. The composite `HighSpeedBulkDevice` routes bulk, interrupt and isochronous endpoint directions configured directly or parsed from the default alternate settings of a selected High-Speed configuration descriptor. Descriptor parsing validates endpoint topology and High-Speed packet sizes; bulk endpoints require 512-byte packets. High-bandwidth interrupt descriptors retain their one-to-three transaction count, and the host can issue those transactions by repeating a call with the same microframe ordinal. Interrupt traffic uses DATA toggles and handshakes. `HighSpeedHost` schedules interrupt and isochronous transactions from descriptor `bInterval` against monotonic `HighSpeedMicroframe` ordinals, suppressing transfers before they are due; it does not generate the physical 125 μs microframe cadence. The same host performs packet-level endpoint-zero enumeration, reads every configuration descriptor, assigns an address and selects the first configuration, and exposes standard configuration, interface, endpoint status and endpoint-halt requests, plus device status and remote-wakeup requests; `HighSpeedControlDevice` serves these requests, and acknowledged endpoint-halt changes are reflected in the active bulk and interrupt runtime; isochronous endpoints cannot be halted. `HighSpeedDevice` combines endpoint-zero control with descriptor-selected non-control endpoints: successful SET_CONFIGURATION and SET_INTERFACE requests activate them. Configuration and alternate-setting changes recreate the endpoint runtime, clearing queues and DATA toggles. The standalone `HighSpeedBulkDevice` can also be configured directly. Host retry limits are caller-configurable, but default host instances are unbounded; retry timing is not modeled. Chirp negotiation and a High-Speed PHY are also not modeled.

High-Speed isochronous descriptors support a maximum of one to three transactions per microframe, with an actual burst count at or below that maximum. Periodic intervals are `2^(bInterval-1)` microframes; high-bandwidth isochronous descriptors require `bInterval == 1`. The DATA PID sequences are:

| Actual transactions | IN | OUT |
| --- | --- | --- |
| 1 | DATA0 | DATA0 |
| 2 | DATA1 → DATA0 | MDATA → DATA1 |
| 3 | DATA2 → DATA1 → DATA0 | MDATA → MDATA → DATA2 |

The first IN token snapshots queued packets up to the descriptor maximum or the first short packet; late enqueues wait for the next microframe. The host ends IN polling for that endpoint's current microframe on DATA0, a short packet, silence, invalid/oversized data or a transport error. `HighSpeedHost::send_isochronous_out_burst` splits an aggregate payload at the endpoint packet size and chooses the actual count, including one DATA0 zero-length packet for an empty payload. It rejects payloads above the total microframe capacity and consumes the whole opportunity before bus I/O, without retrying or continuing after failure. The per-transaction `send_isochronous_out` API instead requires exactly the descriptor's maximum transaction count in the same microframe. Isochronous traffic has no ACK/NAK, retries or duplicate suppression.

**Isochronous OUT publication is deferred until the microframe boundary, even after a valid terminal PID.** `HighSpeedIsochronousOutEndpoint::begin_microframe()` closes the previous burst: complete valid bursts become observable through `pop_received_payload`, while incomplete, invalid or overflowed bursts are discarded as a whole. An extra DATA transaction after the terminal PID invalidates all current-microframe data before any of it is observable (USB 2.0 §5.9.2). Buffered-packet counts exclude staged data. At the device level, `HighSpeedBulkDevice::begin_microframe(ordinal)` or `UsbPacketBus::set_high_speed_microframe` on `HighSpeedDevice` advances the boundary only for a strictly newer ordinal; equal or older ordinals neither publish nor reset it. New boundaries also cancel pending tokens. Callers must advance boundaries even when no transfer is due, or the last burst remains staged. These APIs model caller-supplied transaction boundaries, not physical microframe timing.

`usb::superspeed` implements the USB 3.2 Gen 1 8b/10b symbol tables, running disparity, symbol encode/decode, and Gen 1 data-scrambler behavior for data, training, COM and SKP symbols. `usb::superspeed::ordered_sets` adds exact complete-set encoding/decoding for 32-symbol TSEQ, 16-symbol TS1/TS2 and two-symbol SKP (two K28.1 symbols), following USB 3.2 Revision 1.1 §6.4.1.1/§6.4.3.1 and Tables 6-3 through 6-6 and 6-12. Training data bypasses scrambling, COM resets the seed and SKP does not advance it. TS1/TS2 transmit the reserved byte as zero and accept/ignore any data byte there on receive, but reject control symbols. Raw link-configuration bytes are preserved; reserved bits 1, 6 and 7 do not affect matching or effective controls. `LinkConfiguration::effective_bits` ignores all controls when Reset and Loopback are asserted together.

`Gen1TrainingReceiver` starts after symbol lock with caller-provided running disparity. It incrementally validates complete sets across arbitrary chunks using a bounded 32-symbol buffer, reports typed coding/layout/truncation errors, and resynchronizes on candidate prefixes. It counts up to eight consecutive TS1 or TS2 sets of the same kind and defined configuration bits. Complete SKP sets preserve the run; TSEQ, ordinary traffic and errors break it. Reserved-byte or reserved-configuration-bit differences do not interrupt matching. `finish` reports a partial set, and `reset(disparity)` restarts after new symbol lock. `active_handshake_complete()` is a receive-only predicate for the current run, not a latched LTSSM transition or authorization to enter U0. The receiver does not descramble normal traffic.

`usb::superspeed::configuration::Gen1ConfigurationHandshake` adds the bidirectional Gen1x1 Polling.Configuration exit handshake (USB 3.2 Revision 1.1 §7.5.4.9.2). Construct it on Configuration entry with the current receive disparity, feed code groups through `receive`, and call `ts2_transmitted` exactly once after each successful complete local TS2 send. Encoding, queueing, failed/partial sends and SKP do not earn transmit credit. Accounting follows completion-event order, including a send that began earlier but finishes after the first complete received TS2. The caller must transmit identical, legally configured TS2 sets using its own encoder/scrambler and transport. No transport is built into this unit.

Before eight consecutive matching TS2 sets qualify, a changed defined configuration, non-SKP interruption, malformed set, coding error or truncated stream discards the candidate and its transmit credit. Reserved fields and complete inter-set SKP do not interrupt matching. After eight qualify, that receive evidence and the eighth set's raw configuration are latched until `reset`, so a peer advancing to Idle does not erase progress while local transmission finishes. Later RX errors still propagate for caller-owned abort policy. `ready_for_idle` becomes true only after qualification and sixteen complete TS2 sends after the first received set of that qualifying run, and remains true until reset. `peer_configuration` exposes the qualified raw configuration without acting on its control bits. `finish` checks stream truncation; it is not a chunk-boundary operation. `reset(disparity)` clears all handshake evidence and pending receive data; TX coding state remains caller-owned.

The Configuration unit is handshake-only, not a complete Gen 1 link or LTSSM. Its timer and transitions are external to that unit; the bounded downstream Polling model below supplies them for one role. PHY lock, polarity correction, TSEQ transmit repetition, SKP scheduling and multi-lane coordination remain external. Readiness for Polling.Idle alone does not authorize U0.

`usb::superspeed::idle::Gen1IdleHandshake` accounts for the two Gen1x1 Polling.Idle handshake conditions in USB 3.2 Revision 1.1 §7.5.4.10.2: eight consecutive received Idle Symbols and sixteen complete local Idle sends after the first received Idle. Construct it with the **current** RX `Decoder` and `Gen1Scrambler`, plus an explicit `Gen1IdleScrambling` policy resolved by the caller from TS2/direction (§7.5.4.10.1). Entry does not reset disparity or seed the LFSR (§6.3.1.2–3). `receive(codeword, context)` decodes and, when enabled, descrambles ordinary traffic. Only unframed data zero counts as Gen 1 Idle (§7.2.3, Table 7-6); `Gen1IdleContext::Framed` excludes packet/link-command bytes, and `Training` bypasses XOR for residual training. Framing is a required caller input, not detected by this API. All successfully decoded symbols are returned for caller processing, including early peer Header Sequence Number Advertisement traffic; command framing/CRC/interpretation are not implemented here.

Every presented non-idle symbol, including SKP, interrupts an unqualified receive run. This deliberately applies strict consecutiveness at this API boundary: §6.4.3.1 explicitly exempts SKP for TS1/TS2 detection, not Idle detection. The unit does not implement an elasticity buffer, strip SKP or validate SKP pairs; presented SKP still leaves the LFSR unchanged. Receive qualification latches at eight. Unlike Configuration, interruptions do **not** discard transmit credit or reopen its window. Call `idle_transmitted()` exactly once per successful complete local Idle send, in completion-event order; earlier sends, encoding/queueing, partial/failed sends and SKP earn no credit. TX codec/scrambler and transport remain caller-owned. `handshake_complete()` reports historical evidence only, never a U0 transition.

An Idle receive coding failure preserves its typed `CodecError` source, clears an unqualified receive run and leaves historical sends/qualification intact. Further receive calls and `into_coding_state()` report `CodingStateLost` until `reset` supplies externally re-established coding state; the unknown symbol's LFSR effect is not guessed. Successful `into_coding_state()` transfers RX state without reseeding, even for an incomplete attempt. `reset` clears all evidence and replaces RX state and scrambling policy. The 2 ms Idle timer and transitions are external to this handshake unit. Early-command handling, transport recovery and PHY behavior are not implemented here. This is bounded software handshake accounting, not a physical/U0 compliance claim.

`usb::superspeed::polling::Gen1HostPolling` composes the existing Active, Configuration and Idle
handshakes for a downstream Gen1x1 port, with independent **12/12/2 ms** timers, monotonic caller
timestamps, timeout history, Disable/Warm Reset exits and continuing receive coding state. Successful
handshakes reach a modeled U0 exit; U0 initialization remains external. It assumes prior receiver
detection, LFPS, equalization and symbol lock. Reset/Loopback peer controls require external policy;
Disable/Warm Reset remain available while that policy is pending. Coding errors enter explicit
recovery states in Active, Configuration and Idle; external reacquisition supplies replacement
coding state without restarting the phase deadline. Deadline-first ordering is an explicit model
convention, not a claim of normative event priority. Public-API tests cover recovery, timing,
transitions and coding-state handoff. This is not a complete LTSSM, link controller or PHY.

`usb::superspeed::framing::Gen1Framing` encodes and recognizes Gen1x1 HPSTART, DPPSTART, DPPEND, DPPABORT and LCSTART (USB 3.2 Revision 1.1 Tables 6-2, 7-9 and 7-10). Each canonical layout has three identical framing K-symbols followed by EPF. Recognition requires exactly four aligned, decoded/descrambled symbols and tolerates one arbitrary symbol substitution; it does not find stream boundaries.

`usb::superspeed::link_commands::Gen1LinkCommand` implements all 22 SuperSpeed command values: LGOOD_0–7, LCRD_A–D, LRTY, LBAD, LGO_U1/U2/U3, LAU, LXU, LPMA, LUP and LDN. Each eight-symbol command contains LCSTART and two identical little-endian 16-bit words. Both words must independently pass CRC-5 and match exactly, including reserved bits; one good copy is insufficient for Gen 1. Reserved fields transmit as zero and are ignored only after validation on receive; reserved command values and SuperSpeedPlus-only credit series are rejected. Header sequence numbers are checked for the range 0–7, not wrapped.

`Gen1LinkDecoder` accepts exactly one four-code-group framing set or eight-code-group command using caller-supplied, continuing RX decoder/descrambler state, including state handed off from Polling.Idle. TX encoding likewise preserves coding state; normal scrambling covers both command copies, while explicit disabled scrambling bypasses XOR without stopping LFSR advancement. Length errors consume nothing; framing/command validation errors consume the complete bounded input and preserve actual coding effects, including substituted COM/SKP symbols. An 8b/10b failure retains its typed cause and blocks decoding and state handoff until `reset` supplies externally re-established state. These are bounded codecs, not packet-body processing or a link controller: command placement, sequence/credit accounting, port-role and power-management policy, timers, SKP scheduling, recovery and LTSSM transitions remain caller-owned.

`usb::superspeed::packet` adds header CRC16, link-control CRC5, data CRC32 and packet framing/
abort validation. `header_link` owns four header buffers, modulo-eight sequence numbers,
independent acknowledgement/credit accounting, LBAD/LRTY retries and retained Recovery work.
`port::Gen1Port` consumes a completed downstream Polling handshake, schedules contiguous
DPH/DPP transfers and commands, and enforces the 10 µs/5 ms link timers. Progress is credited
only by actual connector-completion callbacks. Idle/SKP encoding preserves continuing disparity
and scrambling state; the physical adapter still owns legal SKP cadence and insertion.

`endpoint` implements non-stream bulk IN/OUT bursts with modulo-32 endpoint sequencing,
endpoint-ACK retention, retries, NRDY/ERDY, short/EOB processing and host resumption. Those
endpoint sequences are separate from header-link sequence numbers. `power` and `Gen1Port`
implement downstream U1/U2/U3 negotiation and entry/exit/presence deadlines, draining active
transmissions before changing state. These are downstream Gen1 operational software models,
not a complete LTSSM or PHY: actual LFPS/detection/Recovery observations come from the adapter.
The public module contracts identify the supported role and endpoint scope.

The Gen 2 module implements 128b/132b data-block encoding/decoding, 128-bit training/SYNC/SDS control-block scrambling modes, and raw 192-bit SKP control-block framing. Gen 2 SKP payload fields are not validated; Gen 2 ordered-set sequencing, SKP insertion policy, link training and its link state machine are not implemented. The Gen 4 module can encode and decode one 480-symbol data block: it adds 24 RS(504,480) parity symbols, converts symbols between 11-bit binary and seven-trit forms, and corrects up to 12 symbol errors. A software marker carries data/control identity. Ordered-set placement, transmitter distribution, physical ternary signaling and the Gen 4 link state machine are not implemented. These software primitives do not run at USB4 line rate on the 96 MHz CPU.

`usb::usb4` implements bounded host routing with at most 63 non-control adapters per router,
per-ingress HopIDs, enabled/disabled entries, HopID rewrite and header HEC correction. Independent
Appendix A vectors check byte order and integrity. `TunneledPacket`/`PacketReceiver` assemble
1–256 unpadded bytes; `wire` separately supplies transport-DW framing, padding, Credit Grant/
Sync, HEC/ECC and per-record error reporting. `credits` implements all four egress credit
schemes, atomic path/shared accounting and bounded dedicated ingress. `host_frame` handles
1–4096-byte Host Interface frames with SOF/EOF and CRC32C.

`Usb4Transport` still provides a distinct host queue/receipt contract; a receipt is not an
on-wire credit. `configuration` owns observed topology and serialized CRC-checked Read/Write
transactions. `discovery` walks bounded Router/Adapter capabilities through actual replies;
`notifications` validates ordered events/duplicates and builds exact acknowledgements.
`initialization::RouterSetup` inventories a genuinely observed router and its effective adapters
under a restricted TMU-Off policy. `capabilities::NotificationSetup` verifies Get/Set/Get
negotiation with monotonic deadlines, including late replies.

`path` performs response-confirmed Lane Path setup, Valid-clear and actual Pending Packets
polling with exclusive reservations and a **2 µs** quiet interval. `tunnel::GenXTunnel`
composes four real path entries and protocol-enable writes into an **adjacent-router USB3
Gen X** lifecycle, with independent **2 µs quiet / 500 ms replacement** limits. Ambiguous errors
and cancellation retain reservations; they do not authorize unsafe reuse. The routing snapshot
is updated separately after confirmed setup. Callers dispatch requests at the supplied timestamps
and return genuine hardware responses: register acknowledgements do not prove traffic delivery.
These host software facilities neither implement a physical USB4 controller nor run at line rate
on the 96 MHz CPU.

## Standalone ULPI transport

The [FS/LS ULPI frontend](usb_ulpi.md) transports caller-supplied packets to an external PHY and
reports raw receive bytes and errors. Its `usb_ulpi_fs_packet_buffer` holds two complete packets
per direction, stages TX before launch, and provides backpressured ordered completion and RX
records with sticky overflow reporting. These blocks share the **60 MHz PHY clock domain**.

The opt-in `usb_ulpi_fs_cdc_link` adds FS/LS peripheral PHY register setup/readback and independent
system/PHY clock domains. One-outstanding bundled-data mailboxes carry TX, RX and results;
common synchronous reset is required. RTL, netlists and generated Veryl are compared, including
backpressure, timeout/write stability and immediate receive traffic after configuration. Explicit
CDC intent in the source preserves independent generated clock domains; it is not physical CDC
signoff. These lower transport blocks do not themselves validate RX CRC or implement transactions.

The standalone `usb_ulpi_fs_bulk_device` adds PID/CRC5/CRC16 validation, store-forward OUT,
ACK/NAK/STALL, duplicate suppression, DATA toggles and IN retention until host ACK. The higher
`usb_ulpi_fs_device` adds EP0 enumeration, concrete descriptors, standard configuration/address/
interface/endpoint-halt requests, VBUS-qualified attachment and bus-reset/session cancellation.
State changes commit only after the status ACK. Its ordered dual-clock reset barrier handles
pending IN and backpressured OUT without splicing old-session data into a new session. Sustained
SE0 qualifies after **1 ms nominal** by default, before a minimum legal 10 ms host reset ends;
parameter guards reserve detection margin. The [ULPI contract](usb_ulpi.md) specifies the allowed
range and required real-PHY clock/reporting-latency budget.

These tops are not wired into the canonical ASIC or an attached board. Default VID/PID are
explicitly unassigned; a product needs allocated values. Their full-speed digital verification
does not establish High-Speed, suspend-current, electrical, physical CDC or board timing compliance.

## QDF/1 depth feed

The [QDF guide](qdf.md) runs all three vectors from the [invented feed specification](quaternion_depth_feed_spec.md).
The one-shot programs fit the 64-word instruction memory and preload 32 or 64 bytes of SRAM.
Their real-Brick RTL traces reproduce the exact bytes/CRCs with at least 500 ns clock and CS phases
at an assumed 96 MHz. The reusable 43-instruction serializer instead accepts nine bytes per SRAM
mailbox submission. The production Tiny Tapeout wrapper now provides a synchronous serial SRAM
host: loader header `30` reallocates five debug pins for preload while the CPU is reset and live
refill while it runs; `31` restores PC observation. It uses the common CPU clock, not an independent
SPI clock. Pin-only tests load all three vectors and stream a **512-byte** packet through the real
SRAM and arbiter without memory backdoors. Refills stretch SCK low, so neither mode claims fixed
1 MHz operation. The Rust host `Publisher` separately supplies monotonic one-second idle
heartbeats and five-second per-instrument refreshes; it does not run inside the serializer.

No CPU/ISA or nested-topology change is needed for these examples. The optional host is a wrapper/
arbiter integration change, not extra memory: the brick still has 128 bytes of SRAM. The external
producer supplies packet encoding/CRC, scheduling and refill. The implemented host publisher
stores full books and packetizes refreshes, but these CPU programs do not hold transactional
books or a full 512-byte packet locally.

The board-capable `TtHost`/`HostPublisher` driver retains each committed host packet until delivery,
poisons uncertain sessions instead of automatically replaying partial frames, and uses the
existing serial SRAM pins. The Linux `qdf_board` example drives the dedicated Arty UART bridge
at **1 Mbaud**, with a **10 MHz forwarded TT clock**. Production-rate digital simulation delivers
512 bytes through 57 refills in **176.1748 ms** including post-transfer checks and a producer pause;
this is not a measured board throughput guarantee or nominal 1 MHz QDF SCK. Books, snapshots and
retained packets remain in host RAM. See the guide for physical wiring/voltage prerequisites,
soft OS-I/O deadlines, the raw `.mem` versus serializer-image distinction and storage limits.

## Full brick

Ten legacy protocol fixtures run on the Rust model of the full brick, in `crates/protocol_emulator/tests/brick_examples.rs`. Each run uses the stimulus of that example's `proto_*.rs` test, and the test compares pc and pins_out with the 8-bit CPU cycle by cycle. All ten match for those stimuli. The test does not run the RTL (`systemverilog/rtl/br_brick.sv`).

Four examples needed width fixes for the 32-bit CPU: `i2c_write` and `i3c_write` (a borrow from 0x7F, not a carry), and `spi_master` and `rs232_echo` (masked lanes).

## Wait and echo

`wait_echo.asm` waits for pin 0 to go high and then copies `pins_in` to `pins_out` forever.
It is a test pattern for the `WAIT` and `IN` instructions, not a protocol.

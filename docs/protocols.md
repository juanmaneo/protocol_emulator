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

Each protocol program is checked cycle by cycle in `crates/protocol_emulator/tests/proto_*.rs`. The test names say
what is checked, for example `each_bit_is_twenty_three_cycles_with_sck_high_for_ten` (SPI)
and `bit_period_off_by_one_fails_to_decode` (UART and RS-232).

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

Open points, not verified against the MIPI I3C specification:

- Whether the target must acknowledge the header with the 9th bit pulled low, and whether
  the master should check it. The example and the test model both do this.
- Whether SDR traffic uses push-pull drive after the header. The example keeps open-drain
  drive for every bit.
- Broadcast addressing (0x7E), CCC commands and the dynamic address assignment procedure
  are not modelled. The example addresses the target directly.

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
- The bit order and the clock pattern follow the Channel Link serializer convention as
  remembered by the author. They are **not verified against the Camera Link specification**.
  Check them against the standard before using this on real hardware.
- Only the transmit side is modelled. There is no LVDS, no camera control (CC) lines and
  no serial communication channel.

## USB 1.1 low-speed ACK

`usb_ls.asm` sends one fixed ACK handshake packet and then leaves the bus at J:

- D+ is `pins_out` bit 0 and D− is bit 1. For low speed, J is `10`, K is `01`, and SE0 is `00`.
- The trace contains an idle-J bit time, the SYNC field (`0x80`), ACK PID (`0xD2`, LSB first), two bit times of SE0, and one J bit time.
- Bits use NRZI: a zero changes J/K state and a one keeps the current state. The ACK data has no run of six ones, so it does not need a stuffed bit.
- At the current optimistic 50 MHz target, each bit is 33 CPU cycles (660 ns, about 1.515 Mbit/s). This is about 1.01% above the nominal 1.5 Mbit/s low-speed rate. The exact interval is checked in `proto_usb_ls.rs`.
- This is a logic-level waveform only. Board hardware must provide USB low-speed pull-up/open-drain behavior and suitable electrical protection; the example does not receive tokens, wait for a host, or implement retries.

This is the first USB increment, not general USB support. Full-speed is not feasible with the current
50 MHz timing base. The USB 2.0 specification sets a 12.000 Mb/s full-speed transmit rate (±0.25%
for full-speed-only functions) and limits source jitter to ±2 ns between consecutive differential
transitions and ±1 ns for paired transitions (sections 7.1.11 and 7.1.13.1.1). At 50 MHz, pin
changes are quantized to 20 ns: four-cycle and five-cycle bit intervals are 80 ns and 100 ns,
corresponding to 12.5 Mb/s and 10 Mb/s. Mixing those intervals can approximate an average but
cannot meet the per-transition timing limits. A compliant full-speed example needs a finer,
deterministic timing source or a USB PHY; this CPU cannot provide it as-is. The specification is
available from the [USB-IF USB 2.0 document archive](https://www.usb.org/sites/default/files/usb_20_20250603.zip).

High-speed USB, SuperSpeed, and USB4 also require PHY/SerDes hardware that this bit-banging core
does not provide.

## Wait and echo

`wait_echo.asm` waits for pin 0 to go high and then copies `pins_in` to `pins_out` forever.
It is a test pattern for the `WAIT` and `IN` instructions, not a protocol.

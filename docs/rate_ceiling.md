# Bit-banging rates

How fast the CPU can drive a serial line in firmware. A line rate is the clock frequency divided by
the cycles one bit takes: `rate = f_clk / cycles_per_bit`.

## Clocks

| Target | Clock | State |
| --- | --- | --- |
| Tiny Tapeout brick (32-bit CPU) | 10.4 ns, 96.15 MHz (`tiny_tapeout/src/config.json`) | Met on all three corners in the routed Tiny Tapeout build (slow-corner setup +0.450 ns); see [verification](verification.md#tiny-tapeout). |
| Arty A7 demo | 10.0 ns, 100 MHz board clock (E3, no MMCM) | Vivado timing has not run; see [Arty A7](arty_a7.md#clock-and-timing). |

No clock is constrained or measured for 2 or 4 slices. The rates below therefore use the two
clocks above for every width.

## Cycles per bit of the examples

Cycle counts come from the Rust model and do not depend on the datapath width. For each program,
2, 4 and 8 slices give the same pins_out trace, cycle for cycle. One slice is not a valid build:
`OUT` reads bits 7:0, so `protocol_emulator` requires at least 2 slices.

| Example | Bit | 1 slice | 2, 4 and 8 slices | At 96.15 MHz | At 100 MHz | IMEM words |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| `uart_tx` | 8N1 bit | not buildable | 16 | 6.01 Mb/s | 6.25 Mb/s | 45 |
| `rs232_echo` | 8N1 bit, receive and send | not buildable | 16 | 6.01 Mb/s | 6.25 Mb/s | 31 |
| `spi_master` | SCK period, full duplex | not buildable | 23 | 4.18 Mb/s | 4.35 Mb/s | 31 |
| `i2c_write` | SCL period, data bit | not buildable | 19 | 5.06 MHz | 5.26 MHz | 62 |
| `usb_ls` | NRZI bit, fixed packet | not buildable | 64 | 1.50 Mb/s | 1.56 Mb/s | 38 |
| `usb_fs_ack` | NRZI bit, fixed packet | not buildable | 8 | 12.02 Mb/s | 12.50 Mb/s | 32 |

- The SPI and I2C figures are data bits. The SPI frame adds one bit time of CS# idle between
  frames, and the I2C ACK slot takes 16 cycles.
- The examples pad their loops with `dly` to reach these periods. `i2c_write` runs SCL far above
  the 1 MHz of I2C Fast-mode Plus; real use needs a longer `dly`.
- The UART, SPI and I2C loops compute each bit at run time. The USB packets are unrolled: each
  bit is a precomputed `out` and a `dly`, so they show the fastest waveform the examples reach.

## Ceiling

- **Fixed bursts:** `out` can change the pins every cycle, so a precomputed waveform can reach one
  bit per cycle (96 Mb/s at 96.15 MHz). Every bit is then an instruction, so the 64-word
  instruction memory limits a burst to about 60 bits. This is derived from the
  [pipeline timing](isa.md#4-pipeline), not run as an example.
- **Data-dependent loops:** the measured examples take 16 to 23 cycles per bit, 4 to 6 Mb/s.
- **Measured fastest:** 8 cycles per bit, 12 Mb/s, for the unrolled USB full-speed packets.

Given a suitable PHY or front end, the CPU can run the control logic of a protocol whose
bit-banged part fits these rates. Bit-banging tops out at 12 Mb/s for the measured examples at the
96.15 MHz target. Multi-gigabit lanes such as USB4 need a SerDes and PHY; the CPU does not
bit-bang them.

## Checks

`crates/protocol_emulator/tests/bit_rates.rs` runs each program at 2, 4 and 8 slices, requires
identical traces and checks the cycles per bit in the table:

```sh
cargo test -p protocol_emulator --test bit_rates
```

The IMEM word counts are the instruction lines of each `examples/<name>.hex`.

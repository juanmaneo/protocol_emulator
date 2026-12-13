# How it works

One Tiny Tapeout ASIC is one Matriochki brick: a 32-bit protocol CPU, one eFPGA, one shared
64 × 16 data SRAM and one eTPU. The CPU has eight 32-bit registers, a 32-bit Q register and a
64-word instruction memory. CPU, eFPGA and eTPU access the same data SRAM through an arbiter;
the CPU maps addresses 0–31 to pairs of 16-bit SRAM words, while addresses 32–127 read as zero
and ignore writes. See `docs/architecture.md` for the target and `docs/isa.md` for the instruction
set.

Firmware drives and reads the logical pin bus under cycle-exact control, so protocols such as
UART, SPI and I2C can run in software. The eTPU starts on a rising edge of eFPGA `ext_out[0]`.
The clock target is 10.4 ns (about 96 MHz); final timing depends on physical implementation.
See `docs/STATUS.md` for implementation and validation status.

The pin and loader details below describe the checked-in Tiny Tapeout wrapper; they are not the
final pin map for the target brick. The wrapper still exposes four fabric slots and legacy status
views, while the architecture target has one eFPGA and one eTPU. See `docs/architecture.md` for the
target and `docs/STATUS.md` for implementation and signoff status.

The 24 wrapper pins are shared by a run mode and a load mode, chosen by `uio[0]` (load).

**Run mode** (`uio[0]` low):

- `ui[7:0]` is `pins_in` of the CPU, and also `ext_in` of all four eFPGAs.
- `uo[7:0]` shows the view chosen by `out_sel` (table below); after reset it is `pins_out`.
- `uio[7:2]` is `pc`, `uio[1]` is `trap`, `uio[0]` is an input.

**Load mode** (`uio[0]` high): the whole brick is held in reset, and `ui[7:0]` carries a command
stream, sampled on each rising clock edge. Each command starts with a header byte:

| Header | Command | Data that follows |
| --- | --- | --- |
| `00` | Instruction memory | 128 bytes, one per clock: high byte then low byte of word 0, then word 1, ... word 63. |
| `10`–`13` | eFPGA chain of bridge b = header[1:0] | 22 bytes, each held for 8 clocks (only the first is sampled). |
| `20`–`2F` | `out_sel` = header[3:0] | none |
| any other | no operation | none |

The byte after the last data byte is the next header, so several commands can follow one another
in one load. Dropping `uio[0]` aborts a command in progress.

eFPGA chain bit order: the 176-bit configuration vector of `systemverilog/rtl/br_efpga.sv` is sent most
significant bit first. Byte 0 bit 7 is vector bit 175, byte 0 bit 0 is bit 168, and byte 21 bit 0
is bit 0. A chain is marked valid only when all 22 bytes are in; a new `1b` header clears it.

eFPGA update: the eFPGAs are in reset during load, so the valid chains are copied into the active
configurations on the first clock after `uio[0]` falls, the same clock on which the CPU starts.
The chains keep their contents, so every later load re-applies them. Reset (`rst_n`) or a new
header for that bridge forgets a configuration.

Output select (`out_sel`, cleared by reset, not by load):

| `out_sel` | `uo[7:0]` |
| --- | --- |
| 0 | `pins_out` |
| 1–4 | `ext_out` of bridge 0–3 |
| 5 | `{etpu_busy[3:0], etpu_done[3:0]}` |
| 6 | `{00, trap_pc[5:0]}` |
| 7 | `trap_word[15:8]` |
| 8 | `trap_word[7:0]` |
| 9–15 | `00` |

Changing `out_sel` needs a load, which resets the CPU. To read the trap views, select them, then
run the program again: the instruction memory keeps its contents.

# How to test

1. Reset. Hold `uio[0]` high.
2. Put `00` on `ui[7:0]` and clock once. Then, for each word 0 to 63 of an example's `.hex` listing
   (one 16-bit hex word per line that is not a comment), put the high byte and clock once, then the
   low byte and clock once. Load any word past the end of the listing as NOP (`E000`): the
   instruction memory powers up unknown, and reset does not clear it.
3. Optionally, configure an eFPGA (`1b` + 22 bytes, 8 clocks each) and select a view (`2s`).
4. Drop `uio[0]` low and set `ui[7:0]` to the input pins. The CPU starts at address 0.
5. Watch `uo[7:0]` and `uio[7:2]` (pc) with a logic analyser.

`uio[1]` goes high on an illegal instruction. The CPU then stops: no further instruction runs and
`pc` holds its value.

Example eFPGA configuration, bridge 1 with `ext_out[j] = ext_in[j]`: vector bits `132 + 4j` to
`135 + 4j` hold `j + 1`, all other bits are 0. Send `11`, then the 22 bytes
`00 08 76 54 32 10` followed by 16 bytes `00`, then `22` to show it on `uo`; after the load, `uo`
follows `ui`.

The bench `tiny_tapeout/test/tb_tt_um_protocol_emulator.sv` runs a program and prints
`<cycle> <pc> <pins_out>` (`+HEX=`, `+CYCLES=`, `+PINS=`), or checks the eFPGA, output-select and
trap views with `+SELFTEST`.

# Examples

The programs are in `examples/`. Each `<name>.asm` is the source and `<name>.hex` is the listing
to load. `pins_in` bit n is `ui[n]`, and `pins_out` bit n is `uo[n]` (with `out_sel` = 0).

The CPU is 32 bits wide. `i2c_write`, `i3c_write`, `spi_master` and `rs232_echo` needed width fixes
for it, and the ten protocol examples in `crates/protocol_emulator/tests/brick_examples.rs` match the
8-bit CPU cycle by cycle on the Rust brick model. `carry` relies on an 8-bit carry and gives a
different trace; its 32-bit trace is that of `protocol_emulator --slices 8`.

| Example | What it does |
| --- | --- |
| `toggle` | Square wave on pin 0 with a 15-cycle period. |
| `wait_echo` | Waits for pin 0 to go high, then copies `pins_in` to `pins_out`. A test pattern. |
| `pin_branch` | Mirrors pin 1 onto pin 0 with a branch on the input. |
| `carry` | 16-bit add written for the 8-bit CPU. At 32 bits the carry out of the low byte goes into bit 8 of R1, not into C, so the ADC adds no carry and it outputs 00 then 01, and repeats. |
| `mem_rw` | Stores 5A at valid CPU word address 3 and C3 at out-of-range address 69; the brick reads back 5A then 00. |
| `trap` | Outputs 5, then reaches an illegal word. `uio[1]` goes high and the CPU stops. |
| `uart_tx` | 8N1 UART transmitter that repeats "Hi" on pin 0. |
| `rs232_echo` | 8N1 receiver on pin 0 that sends each byte back on pin 0. |
| `spi_master` | SPI master, mode 0. Each frame sends the byte received in the previous frame. |
| `i2c_write` | I2C master. Writes 0xAB to register 0x10 of device 0x50, then STOP, and repeats. |
| `i3c_write` | I3C master. SDR private write to dynamic address 0x2A. |
| `gpib_talker` | IEEE-488 talker. Sends a 7-bit counter, 0x00 to 0x7F, with the source handshake. |
| `camera_link` | Camera Link base configuration serializer. One 28-bit word per pixel clock. |
| `usb_ls` | USB 1.1 low-speed ACK handshake on pins 0 (D+) and 1 (D−), then the bus is left idle. |
| `usb_fs_token` | USB 1.1 full-speed OUT token to address 7, endpoint 0, on pins 0 (D+) and 1 (D−), then the bus is left idle. |
| `usb_fs_in` | USB 1.1 full-speed IN token to address 7, endpoint 0, on pins 0 (D+) and 1 (D−), then the bus is left idle. |
| `usb_fs_sof` | USB 2.0 full-speed SOF packet for frame 0x123 on pins 0 (D+) and 1 (D−). |
| `usb_fs_data0_ff` | USB 2.0 full-speed DATA0 packet with the fixed payload byte 0xFF. |
| `usb_fs_data1_ff` | USB 2.0 full-speed DATA1 packet with the fixed payload byte 0xFF. |
| `usb_fs_ack` | USB 1.1 full-speed ACK handshake on pins 0 (D+) and 1 (D−), then the bus is left idle. |
| `usb_fs_nak` | USB 1.1 full-speed NAK handshake on pins 0 (D+) and 1 (D−), then the bus is left idle. |
| `usb_fs_stall` | USB 1.1 full-speed STALL handshake on pins 0 (D+) and 1 (D−), then the bus is left idle. |

`carry_64` and `shift_64` are for two bricks linked as one 64-bit CPU; on this single brick they
run with the link inputs tied off. The protocol examples work at logic levels. Their pin maps and
the parts they do not model are in `docs/protocols.md`. `trap` is a test of the trap path, not of
a protocol.

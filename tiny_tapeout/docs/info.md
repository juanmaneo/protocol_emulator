# How it works

The chip is one tiny protocol-emulator CPU, a bit-banging engine. It has a five-stage pipeline,
an 8-bit datapath built from two 4-bit slices, eight 8-bit registers and a 64-word instruction
memory. The program drives `pins_out` and reads `pins_in` under cycle-exact control, so UART,
SPI and I2C can be written in firmware instead of fixed logic. The instruction set is in
`docs/isa.md` in the repository.

The CPU is a building block, not the whole design. The planned 32-bit CPU is four of these CPUs,
with bridges and eTPUs around them, but that grid is not in this submission. The chip has only the
CPU, its loader and its pins. Each 4-bit slice is one part of the 8-bit datapath; there is no
separate 4-bit CPU.

The chip has no data memory and no subroutine call. The program is loaded through the input pins
(see below) and then runs from address 0. Most instructions take one clock cycle. The stall and
branch rules are in `docs/isa.md`, section 4.2.

# How to test

1. Hold `uio[0]` (load) high. The core is held in reset while it is high, and `ui[7:0]`
   carries program data, not `pins_in`.
2. Take the words from an example's `.hex` listing (see Examples). Each line that is not a
   comment holds one 16-bit word in hex. Put the high byte of word 0 on `ui[7:0]` and clock once.
   Then put the low byte on `ui[7:0]` and clock once. Repeat for words 1 to 63. That is 128 clock
   cycles. Load all 64 words every time, because flops power up with unknown values. Load any
   word past the end of the listing as NOP (`E000`).
3. Drop `uio[0]` low to start the core at address 0.
4. Watch `uo[7:0]` (pins_out) and `uio[7:2]` (pc) with a logic analyser.

`uio[1]` goes high on an illegal instruction. The core then stops: no further instruction runs and
`pc` holds its value. Reset clears the core and the loader. Reset does not clear the instruction
memory.

# Examples

The programs are in `examples/`. Each `<name>.asm` is the source and `<name>.hex` is the listing
to load. `pins_in` bit n is `ui[n]`, and `pins_out` bit n is `uo[n]`.

| Example | What it does |
| --- | --- |
| `toggle` | Square wave on pin 0 with a 15-cycle period. |
| `wait_echo` | Waits for pin 0 to go high, then copies `pins_in` to `pins_out`. A test pattern. |
| `pin_branch` | Mirrors pin 1 onto pin 0 with a branch on the input. |
| `carry` | 16-bit add, 0x01FF + 0x0001. Outputs the low byte (00), then the high byte (02), and repeats. |
| `trap` | Outputs 5, then reaches an illegal word. `uio[1]` goes high and the core stops. |
| `uart_tx` | 8N1 UART transmitter that repeats "Hi" on pin 0. |
| `rs232_echo` | 8N1 receiver on pin 0 that sends each byte back on pin 0. |
| `spi_master` | SPI master, mode 0. Each frame sends the byte received in the previous frame. |
| `i2c_write` | I2C master. Writes 0xAB to register 0x10 of device 0x50, then STOP, and repeats. |
| `i3c_write` | I3C master. SDR private write to dynamic address 0x2A. |
| `gpib_talker` | IEEE-488 talker. Sends a 7-bit counter, 0x00 to 0x7F, with the source handshake. |
| `camera_link` | Camera Link base configuration serializer. One 28-bit word per pixel clock. |
| `usb_ls` | USB 1.1 low-speed ACK handshake on pins 0 (D+) and 1 (D−), then the bus is left idle. |

The protocol examples work at logic levels. Their pin maps and the parts they do not model are in
`docs/protocols.md`. `trap` is a test of the trap path, not of a protocol.

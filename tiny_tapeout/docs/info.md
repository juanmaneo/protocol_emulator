# How it works

The chip is a 32-bit protocol emulator, a bit-banging engine built from four identical tiny CPUs
in a U, running in lock-step. Each tiny CPU is an 8-bit datapath (two 4-bit slices), a five-stage
pipeline, eight 8-bit registers and a 64-word instruction memory. Around the four CPUs sit four
bridges, each with a 64 × 16 SRAM and a cache, and four eTPUs (small tensor units for inference)
at the corners. The full design is in `docs/architecture.md`.

Every tiny CPU sees `pins_in` and runs the same program at the same program counter. Only tiny
CPU 0 drives `pins_out`. The program drives `pins_out` and reads `pins_in` under cycle-exact
control, so UART, SPI and I2C can be written in firmware instead of fixed logic. The instruction
set is in `docs/isa.md` in the repository.

The ISA has no data memory, no load or store and no subroutine call. A program therefore cannot
yet read the bridge SRAMs. Most instructions take one clock cycle. The stall and branch rules are
in `docs/isa.md`, section 4.2. The working clock target is 96 MHz. The final figure comes from
post-route timing, see `docs/STATUS.md`.

# Build status

The submitted hardware is one tiny CPU, its loader and its pins: `tt_um_protocol_emulator` wraps
one `protocol_emulator` core. The rest of the design is not in this submission:

- the 32-bit grid: the three CPU-to-CPU links and the shared buses;
- the bridges, eTPUs, caches and their eFPGA fabrics: present in separate RTL and simulation, but
  not included in or connected to this submitted Tiny Tapeout core.

The test steps and examples below describe this single tiny CPU. The open items and their status
are in `docs/STATUS.md`, under "Hardware not built".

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

In the grid, the same load writes all four copies of the program.

# Examples

The programs are in `examples/`. Each `<name>.asm` is the source and `<name>.hex` is the listing
to load. `pins_in` bit n is `ui[n]`, and `pins_out` bit n is `uo[n]`.

The examples are written for the single 8-bit CPU. They are being rewritten for the grid, and
their behaviour on the grid is not verified.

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

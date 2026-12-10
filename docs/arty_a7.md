# Arty A7-35T: one Matriochki brick

The Arty top, `fpga/arty_a7_top.sv`, runs one Matriochki brick (`rtl/br_brick.sv`): a 32-bit CPU
with its cache hierarchy, four bridges (each with an eFPGA, an SRAM arbiter, a cache and a 64 x 16
SRAM) and four eTPUs. The brick takes its program over USB-UART, in the byte protocol of the Tiny
Tapeout top (`tiny_tapeout/src/tt_um_protocol_emulator.sv`), and then runs it. The program's SPI
bus appears on JC, and an OLED shows it.

Status: the design lints, elaborates and simulates, and it synthesises with Yosys. Vivado has not
been run, nothing has been programmed onto a board, and no timing has been closed. See
[Not validated](#not-validated).

## Controls and LEDs

| Control | Function |
| --- | --- |
| SW3 (`sw[3]`) | Load switch. Up: the brick is held in reset and the UART stream loads it. Down: the brick runs. |
| BTN0 (`btn[0]`) | Reset. It restarts the brick and the OLED startup, and it clears the eFPGA configurations and `out_sel`. IMEM is kept. |
| SW0 to SW2, BTN1 to BTN3 | Program inputs `pins_in[2:0]` and `pins_in[5:3]`. |

| LED | Signal | Meaning |
| --- | --- | --- |
| LD4 (`led[0]`) | heartbeat | Blinks slowly while the clock runs. |
| LD5 (`led[1]`) | OLED demo started | The SPI waveform is being drawn on the OLED. |
| LD6 (`led[2]`) | program loaded | A full IMEM image has arrived since power-up. |
| LD7 (`led[3]`) | trap | The brick met an illegal word and stopped. |

The RGB LEDs stay off.

The switches and buttons are synchronised but not debounced. A bounce on SW3 during a command aborts
it, and a bounce on BTN0 resets the brick more than once. `pins_in[6]` reads 0, and `pins_in[7]` is the
MISO of the SPI demo's internal slave.

## Board connections

The pin constraints are in `fpga/arty_a7.xdc`. They are copied from Digilent's
[Arty A7-35 master XDC](https://github.com/Digilent/digilent-xdc/blob/master/Arty-A7-35-Master.xdc).

| Top-level port | Board pins | Use |
| --- | --- | --- |
| `clk100` | E3 | 100 MHz board clock |
| `btn[3:0]` | D9, C9, B9, B8 | BTN0 reset; BTN1 to BTN3 are `pins_in[5:3]` |
| `sw[3:0]` | A8, C11, C10, A10 | SW0 to SW2 are `pins_in[2:0]`; SW3 is the load switch |
| `uart_txd_in` | A9 | USB-UART, host to FPGA: the command stream |
| `uart_rxd_out` | D10 | USB-UART, FPGA to host: held high, since the brick sends nothing back |
| `led[3:0]` | H5, J5, T9, T10 | LD4 to LD7 |
| `ja[7:0]` | G13, B11, A11, D12, D13, B18, A18, K16 | Pmod JA: `ja[5:0]` is the fetch `pc`, `ja[6]` is `trap`, `ja[7]` is 0 |
| `jb[7:0]` | E15, E16, D15, C15, J17, J18, K15, J15 | Pmod JB: the output view selected by `out_sel` (below) |
| `jc[3:0]` | U12, V12, V10, V11 | Pmod JC pins 1 to 4: CS#, MOSI, SCK and MISO of the program's SPI bus |
| `jd[7:0]` | D4, D3, F4, F3, E2, D2, H2, G2 | Pmod OLEDrgb on JD pins 1 to 4 and 7 to 10 |
| `led0` to `led3` | see the XDC | RGB LEDs, held low |

Pmod pins 1 to 4 are `[0]` to `[3]`, and pins 7 to 10 are `[4]` to `[7]`.

The JD pinout of the OLED is unchanged: `jd[0]` CS#, `jd[1]` MOSI, `jd[3]` SCK, `jd[4]` D/C#,
`jd[5]` RES#, `jd[6]` VCCEN, `jd[7]` PMODEN (held high). JD pin 3 (`jd[2]`) is unused and low.
Do not connect a PmodMIC3 to JC while the demo runs, because JC is driven as an SPI bus.

### JB views

`out_sel` picks what JB shows. The loader sets it with a `0x2s` command (`--view` in the host tool).
BTN0 sets it back to 0.

| `out_sel` | JB shows |
| --- | --- |
| 0 (after reset) | `pins_out`, the brick's output pins |
| 1 to 4 | `ext_out` of bridge 0 to 3, the eFPGA outputs |
| 5 | `{etpu_busy, etpu_done}` |
| 6 | `trap_pc`, the address of the illegal word (bits 5:0) |
| 7, 8 | `trap_word[15:8]` and `trap_word[7:0]` |
| 9 to 15 | 0 |

JA shows the fetch PC, which runs ahead of the instruction that trapped. After a trap, use view 6 for
the trapping word's address.

## Loading and running a program

1. Program the FPGA with the bitstream. This needs Vivado, which was not run here.
2. Set SW3 up. The brick is held in reset. The OLED startup runs at power-up whatever SW3 is set to.
3. Send the program from a host:

   ```sh
   python3 fpga/load_program.py --port /dev/ttyUSB1 fpga/spi_master_brick.hex
   ```

   The tool sends a 64-word IMEM image. It pads a short listing with NOPs (`0xE000`), the reference
   models' starting contents in `docs/isa.md`. Its options:
   - `--view N` sets `out_sel` (for example 6 to show `trap_pc` on JB).
   - `--efpga BRIDGE=FILE` sends a 22-byte eFPGA configuration, hex bytes in `FILE`, for bridge 0 to 3.
     The chain layout is in the header of `rtl/br_efpga.sv`. Byte 0 is shifted in first, bit 7 of each
     byte first, so byte 0 is bits 175:168 of the configuration vector.
   - `--dump FILE` writes the byte stream to `FILE` instead of sending it.

   The port is 115200 baud, 8N1, with no flow control. `/dev/ttyUSB1` is the usual name of the Arty's
   USB-UART on Linux. Check it with `ls /dev/serial/by-id` or `dmesg`.
4. LD6 lights when the last IMEM byte arrives. It stays lit until power-off.
5. Set SW3 down. The brick runs from PC 0. LD5 lights once the OLED shows the SPI stream.
6. To restart the brick, press BTN0. IMEM stays loaded, but the eFPGA configurations and `out_sel`
   are cleared. To load them again, rerun the tool with `--efpga` and `--view` and with SW3 up. It
   sends the program too.

A command is dropped if SW3 goes down before it is complete. An interrupted IMEM load leaves a mix of
old and new words, and LD6 does not show it, so load the program again before setting SW3 down.

## The demo program

`fpga/spi_master_brick.asm` is the SPI master of `examples/spi_master.asm`, ported to the 32-bit brick
with the same ISA (`docs/isa.md`). Its listing is `fpga/spi_master_brick.hex`, which is generated by
`protocol_emulator::asm::assemble`; no test re-checks it. The port changes four things,
because the datapath is 32 bits wide:

- MISO comes from `sub`, which sets C to `pins_in >= 0x80`, that is `pins_in[7]` for the 8-bit input.
  `in` zero-extends to 32 bits. The earlier 8-bit listing's `add ab, ram, r5, r5` carried out of bit 7.
- The TX byte sits in bits 31..24, so the carry out of `add` at bit 31 is its MSB. It is moved up 24
  times after each frame.
- The bit counter steps by -1, held in Q. The 8-bit listing this port was made from stepped by 255, which is not -1 at 32 bits.
- RX is copied to TX and cleared after each frame, so it holds only the current frame's byte.

Each frame sends the byte received in the previous frame, starting with 0x00. The monitor's slave
answers 0xA5 first, so frame 0 receives 0xA5 and frame 1 sends 0xA5. A bit takes 23 cycles, as in the
8-bit listing, and SCK is high for 10 of them. A frame is longer than in the 8-bit listing, because the
24-step alignment loop runs after each frame.

`fpga/oled_fill.asm` is not used by the top, so it was not ported. The Rust test
`crates/protocol_emulator/tests/oled_fill.rs` still runs it on the 8-bit core.

## OLED and SPI monitor

The OLED startup sequencer (`fpga/arty_a7_oled_init.sv`) is separate from the program. PMODEN is held
high by the top level (`fpga/arty_a7_top.sv`). The sequencer waits 20 ms. It holds RES# low for 3 µs
and waits 3 µs more. It then sends the Digilent setup and clear-window sequence in SPI Mode 3 at
6.25 MHz, waits 5 ms for the clear, enables VCCEN and waits 25 ms, sends display-on and waits 100 ms.
Last, it sets the full-screen address window.

D/C# is low for opcodes and parameters, and high for pixel data. The panel is an SSD1331 (see its
[datasheet](https://cdn-shop.adafruit.com/datasheets/SSD1331_1.2.pdf), Table 10 and §8.1). The sequence
follows Digilent's
[OLEDrgb driver](https://github.com/Digilent/vivado-library/blob/master/ip/Pmods/pmodOLEDrgb_v1_0/drivers/PmodOLEDrgb_v1_0/src/PmodOLEDrgb.c).

Once the brick runs, `arty_a7_spi_monitor.sv` takes the program's SPI pins (`pins_out[2:0]`), drives
them on JC, and records them in a rolling 232-cycle window. Its internal slave answers 0xA5 first, then
a byte from an LFSR on each frame. About ten times a second, `arty_a7_oled_spi_demo.sv` snapshots that
window and draws CS#, SCK, MOSI and MISO as waveforms.

## Clock and timing

- The design runs on the 100 MHz board clock (E3, 10.0 ns). There is no MMCM.
- The brick's Tiny Tapeout target is 96 MHz (10.4 ns, `tiny_tapeout/src/config.json`). The Arty clock is
  4 % faster than that target and leaves 10.0 ns for every path. Whether this design closes 10.0 ns on
  the XC7A35T is unknown: Vivado has not been run, and the 10.4 ns target belongs to a different
  technology.
- To run at 96 MHz, use an MMCM with CLKFBOUT_MULT_F = 6, DIVCLK_DIVIDE = 1 and CLKOUT0_DIVIDE_F = 6.25
  (VCO 600 MHz, output 96 MHz). This is not implemented, and the values have to be checked in the Vivado
  clocking wizard. The UART divider then becomes 833 (`UART_CLKS_PER_BIT`).
- `fpga/build.tcl` targets `xc7a35ticsg324-1L`, a low-voltage speed grade that may not reach 10.0 ns.
- At 100 MHz the UART divider 868 gives 115,207 baud, 0.006 % from 115,200.

## Build and test

```sh
scripts/fpga_test.sh    # host-tool unit tests, then the Icarus bench of the top; must print PASS
scripts/fpga_synth.sh   # Verilator -Wall lint, Yosys synth_xilinx, and the netlist for Vivado
```

`scripts/fpga_test.sh` runs `fpga/test_load_program.py` (10 tests), which covers the parsers, the byte
stream and a pseudo-terminal round trip. Then it runs `fpga/tb_arty_a7_top.sv` under Icarus
(run time not measured), including the OLED stream at the production SPI rate. The bench loads
an eFPGA configuration and the program through the UART, checks the brick stays in reset until the load
completes, and checks the OLED framing, the two waveform images and the SPI frames. It then loads a
program that traps, and checks the trap outputs.

`scripts/fpga_synth.sh` writes `target/fpga/arty_a7_top.v` for Vivado, and it reports the counts below
from Yosys. These counts are estimates, and Vivado's may differ.

```sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado scripts/fpga_vivado.sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado scripts/fpga_program.sh
```

Figures from `scripts/fpga_synth.sh` before the last top-level edits; re-run to refresh.

Resource use (Yosys `synth_xilinx -family xc7`, against the XC7A35T):

| Resource | Used | Available | Share |
| --- | --- | --- | --- |
| LUT1 to LUT6 | 10,030 | 20,800 | 48 % |
| Distributed RAM (64 RAM64X1S, 6 RAM32M) | 70 cells | | also use LUT sites |
| FF | 8,073 | 41,600 | 19 % |
| BRAM36 | 0 | 50 | 0 % |
| DSP48E1 | 16 | 90 | 18 % |

The `-nocarry` netlist that Vivado reads has 9,461 LUT primitives and the same FF, DSP and distributed
RAM counts. Of the FFs, 1,424 are the four eFPGA fabrics (356 each), 1,024 are the IMEM words (the IMEM
is registers, so no BRAM is used), and about 1,850 are the two 928-bit trace buffers of the SPI monitor
and the OLED demo. The rest are the CPU, the caches, the eTPUs, the bridge logic, the loader and the UART.

The bridge SRAM is `fpga/br_sram_macro.sv`, a behavioural 64 x 16 array that starts at zero. It stands in
for the IHP hard macro in `rtl/br_sram_macro.sv`, which only exists in the ASIC flow. It has the same
ports and the behaviour of `rtl/br_sram.sv`. Yosys maps it to distributed RAM.

## Not validated

- Vivado: synthesis, place and route, timing, the bitstream (`fpga/build.tcl`) and programming.
- The board: the pins, LEDs, OLED, UART and its device name, and power-up behaviour.
- Timing: no slack is known at 100 MHz, and none at 96 MHz either.
- The host loader was tested through a pseudo-terminal, not a real USB-UART.
- The bench uses shortened OLED timings. The board uses the values in `fpga/arty_a7_top.sv`.

## Changes from the earlier demo

- The top runs `br_brick` (32-bit CPU, four bridges, four eTPUs) instead of the 8-bit
  `protocol_emulator` core.
- The program is loaded over USB-UART. The earlier design had a ROM generated by `cargo xtask fpga`,
  which assembled `examples/spi_master.asm`. `scripts/fpga_test.sh` and `scripts/fpga_synth.sh` no
  longer run that task, and `crates/xtask` still has it. It is out of scope for this change.
- The program is the 32-bit port `fpga/spi_master_brick.asm`.
- The brick does not run until a full IMEM image has been loaded since power-up. `docs/isa.md`
  (section 1) says a hardware brick must load all 64 words before it runs. The RTL does not define IMEM
  at power-up, and `0x0000` would be an ADD into Q, so the top holds the brick in reset until then.
- JD pin 3 is unused. It used to show `pc[0]`, then `trap_word[0]` after a trap. JA, JB, the LEDs, the
  switches and the buttons have new roles.
- The earlier demo's board run was reported by its author, but this repository has no log of it. It
  was for the 8-bit core, so it does not validate this top.

# Arty A7-35T demo

The demo runs `examples/spi_master.asm` on the core and shows its SPI traffic on a Pmod
OLEDrgb. The core drives SPI Mode 0 frames on JC. An internal slave answers with `0xA5` first,
then a deterministic 8-bit LFSR reply on each frame. The core echoes each received byte in the
next frame, so MOSI and MISO both change over time. The internal slave keeps the demo
self-contained. JC pin 4 still shows the changing MISO, so a logic analyser can probe it.

An independent monitor samples the bus into a rolling 232-cycle window at 100 MHz. About
ten times a second the OLED renderer takes a snapshot of that window and draws CS#, SCK, MOSI
and MISO as coloured waveforms. The window spans the plot at about 3.16 samples per pixel. Edges
repeat, and they can shift sideways between refreshes, because the refresh is not locked to a
frame trigger.

## OLED startup

The OLED startup sequencer is separate from the protocol bus. It turns on PMODEN and waits
20 ms. It holds RES# low for 3 µs and waits 3 µs more. It then sends the Digilent setup and
clear-window sequence in SPI Mode 3 at 6.25 MHz, waits 5 ms for the clear, enables VCCEN and
waits 25 ms, sends display-on and waits 100 ms. Last, it sets the full-screen address window.

D/C# is low for opcodes and parameters and high for pixel data. There is no separate `0x5C`
command. The panel is an SSD1331 (see its
[datasheet](https://cdn-shop.adafruit.com/datasheets/SSD1331_1.2.pdf), Table 10 and §8.1). The
sequence follows Digilent's
[OLEDrgb driver](https://github.com/Digilent/vivado-library/blob/master/ip/Pmods/pmodOLEDrgb_v1_0/drivers/PmodOLEDrgb_v1_0/src/PmodOLEDrgb.c).

## Board connections

The Pmod OLEDrgb is on JD. The pin constraints are in `fpga/arty_a7.xdc`, copied from
Digilent's [Arty A7-35 master XDC](https://github.com/Digilent/digilent-xdc/blob/master/Arty-A7-35-Master.xdc).
`jd[0..3]` and `jd[4..7]` map to physical JD pins 1–4 and 7–10.

| JD pin | Top-level signal | OLED signal |
| --- | --- | --- |
| 1 | `jd[0]` | CS# |
| 2 | `jd[1]` | MOSI |
| 3 | `jd[2]` | `pc[0]` while running, `trap_word[0]` after an illegal instruction; logic-analyser probe |
| 4 | `jd[3]` | SCK |
| 7 | `jd[4]` | D/C# |
| 8 | `jd[5]` | RES# |
| 9 | `jd[6]` | VCCEN |
| 10 | `jd[7]` | PMODEN, held high by the top level |

JC carries the protocol bus, following the same master XDC: `jc[0..3]` are JC pins 1–4 and
`jc[4..7]` are pins 7–10. The demo drives only the first four.

| JC pin | Top-level signal | SPI signal |
| --- | --- | --- |
| 1 | `jc[0]` | CS# |
| 2 | `jc[1]` | MOSI |
| 3 | `jc[2]` | SCK |
| 4 | `jc[3]` | MISO from the internal LFSR slave |

Do not connect a PmodMIC3 to JC while the demo runs, because its pins are driven as SPI
signals. The top level does not drive or sample JA or JB; the NIC100 Pmods are not used.

The top uses the 100 MHz board clock and the low four switches as `pins_in`. BTN0 goes through
a four-stage synchroniser. The synchroniser's power-up value holds the design in reset, so a
cold start initialises without a button press. Pressing BTN0 reloads the core and restarts the
OLED initialisation.

LD4 blinks as a heartbeat. LD5 lights when the waveform stream starts going to the OLED. On a
trap, LD4 says which half of `trap_pc` LD7..LD5 show: lit means bits 2..0, dark means bits 5..3.
The RGB LEDs stay off.

## Build and test

Yosys does the FPGA synthesis, and Vivado does place, route, reports and the bitstream. Output
goes to `target/fpga/`, which `cargo clean` removes. Vivado writes the routed paths to
`critical_paths.rpt`, and it refuses to write a bitstream when constrained setup timing is
negative.

```sh
scripts/fpga_test.sh
scripts/fpga_synth.sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado scripts/fpga_vivado.sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado scripts/fpga_program.sh
```

`scripts/fpga_test.sh` runs an Icarus test of the top level. It checks the OLED command and data
framing, the reset, power, clear and display waits, and the first two Mode-0 SPI frames (`0x00`,
then `0xA5` returned on MISO). It decodes all 24,627 OLED bytes: 51 setup bytes followed by two
full 12,288-byte frames. It also checks that the rolling window has CS# edges and at least 12
SCK transitions, that both logic levels appear in the CS# and SCK rows, that the refresh
interval is respected, and that MOSI and MISO change between images.

Synthesis regenerates the ROM from `examples/spi_master.asm`, runs Verilator with `-Wall`, and
writes a hierarchical netlist for Vivado. Vivado targets `xc7a35ticsg324-1L`.

## Hardware status

The author reports that the rolling-window bitstream was programmed on the Arty A7-35T and
verified on the board. No hardware log, photo or bitstream record is in this repository, and this
result has not been re-verified here. The OLED shows `SPI DEMO` with CS#, SCK, MOSI and MISO traces that move from left to right, and the
data changes between refreshes. A logic analyser can probe JC pins 1–4 (CS#, MOSI, SCK and
MISO); connect its ground to board ground.

## Remaining work

- NIC100 loopback on JA and JB. The top level does not use those Pmods yet.

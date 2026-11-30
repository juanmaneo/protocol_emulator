# Arty A7 SPI protocol-emulator demo

The Arty A7-35T demo runs `examples/spi_master.asm` in the protocol-emulator core. The core sends
SPI Mode 0 frames on JC. Its internal slave returns `0xA5` first, then advances a deterministic
8-bit LFSR reply on each frame; the core echoes each received byte in the next frame, so both MOSI
and MISO data change over time. An independent monitor continuously samples the bus into a rolling
232-cycle window at 100 MHz. The Pmod OLEDrgb renderer snapshots that live window before drawing CS#,
SCK, MOSI and MISO as colored waveforms, refreshing about 10 times per second. The full window spans
the plot at roughly 3.16 samples per pixel, so repeated CS# and SCK edges are visible and can shift
horizontally between refreshes rather than being locked to a frame trigger. The internal MISO model
makes the demo self-contained; JC pin 4 exposes its changing response for an external logic-analyzer
probe, not an attached SPI peripheral.

The OLED is an SSD1331-based 96×64 display. Its independent startup sequencer enables PMODEN, waits
20 ms, pulses reset low for at least 3 µs, then waits another 3 µs. It sends the Digilent setup and
clear-window sequence over SPI Mode 3 at 6.25 MHz, waits 5 ms for the clear operation, enables VCC
and waits 25 ms, sends display-on, waits 100 ms, and sets the full-screen address window. The
[SSD1331 datasheet](https://cdn-shop.adafruit.com/datasheets/SSD1331_1.2.pdf) (Table 10 and §8.1)
and the [Digilent OLEDrgb driver](https://github.com/Digilent/vivado-library/blob/master/ip/Pmods/pmodOLEDrgb_v1_0/drivers/PmodOLEDrgb_v1_0/src/PmodOLEDrgb.c)
use D/C# low for opcodes and parameters. Pixel writes use D/C# high; there is no separate `0x5C`
command. The OLED and protocol SPI interfaces are separate: OLED initialization/rendering uses Mode
3 on JD, while the core's external demo bus uses Mode 0 on JC.

## Board connections

JD carries the Pmod OLEDrgb signals. The physical FPGA pins are in `fpga/arty_a7.xdc`, copied from
Digilent's [Arty A7-35 master XDC](https://github.com/Digilent/digilent-xdc/blob/master/Arty-A7-35-Master.xdc).
The `jd[0..3]` and `jd[4..7]` assignments correspond to physical JD pins 1–4 and 7–10.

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

JC exposes the protocol-emulator bus. The pin mapping follows the Arty master XDC: `jc[0..3]` are
physical JC pins 1–4, and `jc[4..7]` are pins 7–10. Only the first four are driven by this demo.

| JC pin | Top-level signal | SPI signal |
| --- | --- | --- |
| 1 | `jc[0]` | CS# |
| 2 | `jc[1]` | MOSI |
| 3 | `jc[2]` | SCK |
| 4 | `jc[3]` | MISO from the internal `0xA5`-seeded LFSR slave model |

Do not connect the PmodMIC3 to JC while running this demo: its pins are actively driven as SPI
signals. The Pmod NIC100s remain documented on JA/JB, but this top level does not drive or sample them.
The top uses the 100 MHz board clock and switches as the low four `pins_in` bits. BTN0 is passed through
a four-stage synchronizer whose FPGA power-up value holds the design in reset for cold starts even
when the button is never pressed; pressing BTN0 reloads the core and restarts OLED initialization.
LD4 blinks; LD5 turns on when the waveform frame begins streaming to the OLED. On a core trap, LD4
instead marks which half of `trap_pc` is shown: when lit, LD7..LD5 show bits 2..0; when dark, they
show bits 5..3. RGB LEDs are held off.

## Build and verify

Yosys performs FPGA synthesis; Vivado is used for placement, routing, reports and bitstream
generation. Generated artifacts stay under `target/fpga/`, so `cargo clean` removes them. Vivado
writes detailed routed paths to `critical_paths.rpt` and refuses to write a bitstream if constrained
setup timing is negative.

```sh
scripts/fpga_test.sh
scripts/fpga_synth.sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado scripts/fpga_vivado.sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado scripts/fpga_program.sh
```

The Icarus test checks OLED command/data framing, reset/power/clear/display waits, the first two
Mode-0 SPI frames (`0x00` then `0xA5`, with `0xA5` returned as MISO), and two complete 12,288-byte
OLED transfers. It verifies that the rolling window contains CS# edges and at least 12 SCK
transitions, that the rendered CS#/SCK rows contain both logic levels, that the refresh interval is
respected, and that MOSI/MISO data changes between successive images. Synthesis regenerates the ROM
from `examples/spi_master.asm`, runs Verilator lint with `-Wall`, and emits a hierarchical netlist for
Vivado. Vivado targets the `xc7a35ticsg324-1L` part and writes timing, DRC and utilization reports
alongside the bitstream.

## Hardware status

The rolling-window bitstream was programmed to the Arty A7-35T and verified on the board. The OLED
shows `SPI DEMO` with continuously refreshed CS#, SCK, MOSI and MISO traces moving from left to right;
the signal data changes between refreshes. The SPI slave is internal to the FPGA, so no SPI peripheral
is needed on JC. A logic analyzer can independently probe JC pins 1–4 (CS#, MOSI, SCK and modeled
MISO); connect its ground to board ground. JD pins 1, 2, 4 and 7–10 carry OLED control and data.
PmodMIC3 remains disconnected from JC.

## Remaining work

- Implement and test the NIC100 loopback on JA and JB; the current top level does not use those PMODs.

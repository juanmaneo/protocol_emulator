# Arty A7-35T board demo

`fpga/arty_a7_top.sv` runs the 32-bit protocol CPU with a USB-UART loader. The demo firmware's
SPI signals appear on JC, and an OLED displays the waveform. This guide describes the
checked-in board interface; qualification of the [target brick](architecture.md) on the board
is tracked separately in [status](STATUS.md).

The demo has simulation and Yosys synthesis checks. Vivado timing and hardware operation are
not verified here. See [Validation evidence](#validation-evidence) and
[Not validated](#not-validated). Changes follow the
[generic](../coding_rules/generic_rules.md) and
[SystemVerilog](../coding_rules/systemverilog_rules.md) rules.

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
| LD6 (`led[2]`) | program loaded | The current IMEM image is complete. A new IMEM header clears it until all 64 words arrive. |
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

The OLED pinout on JD is: `jd[0]` CS#, `jd[1]` MOSI, `jd[3]` SCK, `jd[4]` D/C#,
`jd[5]` RES#, `jd[6]` VCCEN, `jd[7]` PMODEN (held high). JD pin 3 (`jd[2]`) is unused and low.
Do not connect a PmodMIC3 to JC while the demo runs, because JC is driven as an SPI bus.

### JB views

`out_sel` picks what JB shows. The loader sets it with a `0x2s` command (`--view` in the host tool).
BTN0 sets it back to 0.

| `out_sel` | JB shows |
| --- | --- |
| 0 (after reset) | `pins_out`, the brick's output pins |
| 1 to 4 | `ext_out` of fabric slots 0 to 3 |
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
   cargo xtask fpga-load --port /dev/ttyUSB1 fpga/spi_master_brick.hex
   ```

   The tool sends a 64-word IMEM image. It pads a short listing with NOPs (`0xE000`), the reference
   models' starting contents in `docs/isa.md`. Its options:
   - `--view N` sets `out_sel` (for example 6 to show `trap_pc` on JB).
   - `--efpga BRIDGE=FILE` sends a 22-byte eFPGA configuration, hex bytes in `FILE`.
     Use `BRIDGE=0`: the current brick has one physical fabric. The loader retains selectors
     1 to 3 for protocol compatibility, but those lanes have no hardware and their output views are zero.
     The chain layout is in the header of `systemverilog/rtl/br_efpga.sv`. Byte 0 is shifted in first, bit 7 of each
     byte first, so byte 0 is bits 175:168 of the configuration vector.
   - `--dump FILE` writes the byte stream to `FILE` instead of sending it.

   The port is 115200 baud, 8N1, with no flow control. `/dev/ttyUSB1` is the usual name of the Arty's
   USB-UART on Linux. Check it with `ls /dev/serial/by-id` or `dmesg`.
4. LD6 lights when the last IMEM byte is accepted while SW3 is up and BTN0 is released.
   It survives BTN0, but the next IMEM header clears it immediately.
5. Set SW3 down. The brick runs from PC 0. LD5 lights once the OLED shows the SPI stream.
6. To restart the brick, press BTN0. IMEM stays loaded, but the eFPGA configurations and `out_sel`
   are cleared. To load them again, rerun the tool with `--efpga` and `--view` and with SW3 up. It
   sends the program too.

A command is dropped if SW3 goes down before it is complete. An interrupted IMEM load can leave a
mix of old and new words, but LD6 stays off and the brick stays in reset, even after BTN0. Reload a
complete image with SW3 up before running again. A final byte coinciding with SW3 going down or
BTN0 reset is not accepted as a completed image. There is no UART acknowledgement or checksum;
this interlock detects an incomplete image, not arbitrary serial corruption.

## The demo program

The demo uses `fpga/spi_master_brick.hex`, assembled from `fpga/spi_master_brick.asm` for the
32-bit CPU. It samples MISO by testing whether the zero-extended input is at least `0x80`. The
transmit byte is aligned to bits 31:24 so the carry out supplies the next transmitted bit. The
counter decrements by one, and the receive register is cleared after each frame.

Each frame sends the byte received in the previous frame, starting with `0x00`. The monitor's
internal slave returns `0xA5` in frame 0, so frame 1 transmits `0xA5`. Each bit takes 23 clocks,
with SCK high for 10, and a 24-step alignment loop runs between frames.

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
cargo test -p xtask --test fpga_load  # host-loader tests, including a pseudo-terminal
sh fpga/check_arty_a7_reload.sh       # independent loader tests + compiled full board bench
cargo xtask fpga-test                # alternative full-board Icarus route; see evidence below
cargo xtask fpga-synth               # Verilator -Wall lint, Yosys synth_xilinx, Vivado netlist
cargo xtask sv-check 200             # production RTL checks against the Rust model
```

The completed checks below used Verilator 5.054, Yosys 0.66 and Icarus Verilog 13.0.
The `protocol-emulator-dev:latest` image tested with Verilator 5.032 is not compatible: that
Verilator does not recognize the `PROCASSINIT` warning used by the narrowly scoped lint pragmas
around the intentional FPGA register initializers. Use the verified toolchain for these gates;
an older minimum version has not been established. Do not remove the initializers to work around the lint failure:
`reset_pipe` must power up asserted, and `program_loaded` must power up clear but survive BTN0.
These values describe FPGA configuration state, not a runtime reset.

`cargo xtask fpga-test` (also available as `scripts/fpga_test.sh`) first runs Rust integration tests
for the host loader. These check hex-file parsing, NOP padding, eFPGA and view command ordering, and
serial transmission through a pseudo-terminal. It then runs `fpga/tb_arty_a7_top.sv` under Icarus,
including the OLED stream at the production SPI rate. The bench loads an eFPGA configuration and
the program through the UART, checks the brick stays in reset until the load completes, and checks
the OLED framing, the two waveform images and the SPI frames. It then loads a program that traps,
and checks the trap outputs. It also checks that cold-start reset remains asserted for the
first three clocks and releases after the fourth, and that BTN0 holds the brick in reset without
clearing the loaded program. Finally, it interrupts a replacement image and checks, using LD6 and
JA only, that neither dropping SW3 nor pressing BTN0 releases the incomplete program.

`sh fpga/check_arty_a7_reload.sh` runs a separate byte-interface scoreboard against both the loader
RTL and a Yosys-synthesized loader netlist. Each runs three cases: interrupted replacement and
recovery, dropping load at the final byte, and reset at the final byte. The scoreboard observes only
public ports and checks all 64 written words, initial validity, and validity retained across BTN0.
It then runs the existing full-board/OLED bench with Verilator's compiled timing simulator, using
two build jobs. `sh fpga/check_arty_a7_reload.sh loader` runs only the six short loader checks.
Logs, generated netlists, IMEM data and simulator builds are under `target/fpga/arty_a7_reload/`.
The runner selects `VERILATOR` (default: the PATH executable) and fails descriptively before board
compilation for versions below 5.054. Loader-only mode does not require Verilator. It fails on tool
errors, warnings, or missing `PASS` markers. It does not replace the CPU,
fabric, SRAM clients or OLED RTL with test doubles.

`cargo xtask fpga-synth` (also available as `scripts/fpga_synth.sh`) writes `target/fpga/arty_a7_top.v` for Vivado and reports Yosys resource estimates.

```sh
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado cargo xtask fpga-vivado
VIVADO_ROOT=/path/to/Xilinx/2025.2/Vivado cargo xtask fpga-program
```

Use the resource counts emitted by `cargo xtask fpga-synth` for the RTL being built. Vivado
reports timing and implementation resources separately. The FPGA uses `fpga/br_sram_macro.sv`,
a behavioral 64 × 16 memory, in place of the ASIC SRAM macro.

## Validation evidence

- The independent loader cases failed against the original RTL for all three hazards, then passed
  against both the fixed RTL and the synthesized loader netlist (six Icarus runs).
- The compiled full-board bench passed: 9,621 observed SPI frames, two OLED images, trap at PC 2,
  retained program after BTN0, and the interrupted-reload interlock. It took about 6 seconds of
  simulation wall time after compilation; this is simulation evidence, not attached-board evidence.
- `cargo test -p xtask --test fpga_load`: six host tests passed, including pseudo-terminal transport.
- `cargo xtask fpga-synth`: warning-free board lint and both Xilinx synthesis passes completed.
  The plain Yosys estimate was 5,286 LUT1–6 cells, 4,459 flip-flops, 16 LUTRAM cells,
  no BRAM and four DSP48E1 cells. These are synthesis estimates, not placed resources.
- The final `cargo xtask sv-check 200` rerun matched 313 core, CPU, brick, wrapper and eTPU
  comparisons against Rust; the prerequisite-aware QDF and USB capture suites also passed.
  This checks the shared RTL without modifying it.
- `cargo xtask fpga-test`: its six host tests passed, but the Icarus board simulation did **not**
  complete within a 600-second host limit. A separate 10-second verbose run advanced 143,438
  time steps, so it was not simply stuck at time zero. Do not count this route as passed;
  the complete board result above is from Verilator. The short Icarus loader cases did finish.

## Not validated

- Vivado implementation and timing could not run: no `vivado` executable was found in `PATH`,
  `/opt`, or `/tools/Xilinx`. `/tools/Xilinx/2025.1` contains auxiliary `gnu`, `lnx64` and `tps`
  directories, not a Vivado installation. No bitstream was produced or programmed by these checks.
- No Arty/FTDI USB-JTAG device or `/dev/ttyUSB*` serial port was visible. The pins, LEDs, OLED,
  physical UART, power-up behaviour and device name remain unverified on hardware.
- The XDC supplies package pins and the 10 ns clock, not complete board-level I/O timing budgets.
  `fpga/build.tcl` currently gates bitstream creation on setup slack only; hold timing, unconstrained
  paths and CDC constraints also require review in Vivado. No setup or hold slack is known at
  100 MHz or 96 MHz. Do not infer timing closure from Yosys synthesis or these simulations.
- The host loader was tested through a pseudo-terminal, not a real USB-UART. The full-board bench
  uses 16 clocks per UART bit rather than the production 868, and shortened OLED startup waits.
  It retains the production OLED SPI rate. Board defaults are in `fpga/arty_a7_top.sv`.

## Dedicated QDF host image

`fpga/arty_a7_qdf_top.sv` is a **separate image** from the internal-Brick/OLED demo above. It controls an **external TT device** through its real synchronous loader/SRAM-host pins. It has no internal Brick and no QDF packet FIFO. The Linux host keeps the packet and all books in host RAM; the Arty holds only a 64-word IMEM staging image and bounded control frames. The TT device still has exactly one 128-byte SRAM. See [QDF service, error policy and evidence](qdf.md#external-storage-contract-and-remaining-board-requirements).

### Wiring and clocks

The assignments in `fpga/arty_a7_qdf.xdc` reuse verified Arty connector/package assignments, not guessed TT-carrier connectors. **No specific TT carrier/cable pinout has been identified.** Wire these logical signals only after verifying the carrier's voltage, mux/enable selection, pin access and level shifting. Share ground. Never assume TT I/O is 3.3 V just because Arty Pmods are.

| Arty port | Pmod pins / package | External TT signal |
| --- | --- | --- |
| `ja[7:0]` | JA 1–4, 7–10; G13/B11/A11/D12/D13/B18/A18/K16 in index order | `ui[7:0]`, loader bytes then runtime request in bit 7 |
| `jb[0]` | JB 1 / E15 | `uio[0]` load |
| `jb[2]`, `[3]`, `[4]` | JB 3, 4, 7 / D15, C15, J17 | `uio[2:4]` SELECT, STEP, MOSI; tri-stated until host enable |
| `jb[5]`, `[6]` | JB 8, 9 / J18, K15 | `uio[5:6]` DONE, MISO inputs |
| `jb[1]`, `[7]` | JB 2, 10 / E16, J15 | Tri-stated, unused TT debug outputs |
| `jc[0]`, `[1]` | JC 1, 2 / U12, V12 | common TT clock, active-low TT reset |
| A9 / D10 | on-board USB-UART | Host→FPGA / FPGA→host, **1 Mbaud 8N1**, no flow control |
| BTN0 / D9 | on-board button | Adapter reset; releases shared host drivers and resets TT |

Connect external TT `uo[0:2]` directly to the QDF receiver as DATA/SCK/CS with shared ground; this image does not route them through Arty. Assert the TT carrier's required design enable separately. Unused Pmod/OLED signals from the original demo are **not** driven by this image; disconnect peripherals which conflict with the new wiring.

The source clock remains E3 at 100 MHz. A registered divider forwards **10 MHz**, not an asynchronously generated SPI clock. Host controls change 40 ns before the forwarded rising edge; DONE/MISO are sampled 60 ns after it. The XDC declares this related generated clock, with actual divider phase. Those numbers are ideal controller timing, **not a measured off-board margin**: account for FPGA clock-to-out, cable/level-shifter propagation, ASIC setup/hold/clock-to-out, clock skew and PVT.

`QDF_TT_INPUT_MIN_NS`, `QDF_TT_INPUT_MAX_NS`, `QDF_TT_OUTPUT_MIN_NS` and `QDF_TT_OUTPUT_MAX_NS` are mandatory numeric environment variables for the XDC. Input budgets describe TT→Arty DONE/MISO; output budgets describe Arty→TT controls. There are intentionally no invented defaults. The XDC only cuts asynchronous UART/button paths to their first synchronizer stage and the asynchronous UART TX output; it does not false-path the synchronous TT interface. Placement/timing reports must confirm that the synchronizer names matched and all meaningful paths were constrained.

### Local control protocol

This is an adapter control protocol, **not a QDF acknowledgement/retransmission extension**. Both directions use ten-byte frames:

| Bytes | Request | Response |
| --- | --- | --- |
| 0 | `A5` | `5A` |
| 1 | opcode | echoed opcode |
| 2–3 | little-endian wrapping command ID | echoed ID |
| 4–7 | little-endian data | result in bits 15:0, zero in 23:16, status in 31:24 |
| 8–9 | little-endian CCITT-FALSE CRC over bytes 0–7 | same CRC rule |

One request may be outstanding. No command is executed before its complete frame passes CRC. An incomplete request is discarded after a 100 ms inter-byte gap. Status 0 means completion, 1 means bad request CRC, 2 means unsupported opcode/argument/state, and 3 means the physical DONE timeout stopped the CPU and deselected the transaction. No duplicate suppression is provided: the echoed ID detects stale responses at the driver, not replayed requests. Never retry an ambiguous request.

| Opcode | Data and action |
| --- | --- |
| `01` | Stage IMEM word: index in bits 21:16, word in 15:0, other bits zero. Accepted only before boot. |
| `02` | Data zero. Require all 64 staged words; reset, load all 128 bytes synchronously, select output view 0, enable SRAM host with `30`, wait for safe pin turnaround. CPU remains held by load. |
| `03` | A 23-bit existing TT SRAM command `{write, addr[5:0], data[15:0]}`; remaining bits zero. Reply contains the complete 16-bit response. |
| `04` | Data zero. Start CPU with request low. Rust sends this only after initializing physical status cells 8 and 9 to zero. |
| `05` | Data 0 or 1. Set runtime request low/high. Available only while CPU is running. |

`TtHost` pads/loads the serializer, performs status polling and checks every write echo. Complete packet bytes stay in `HostPublisher` until the last ACCEPTED/request-low/READY sequence. A transport or deadline error retains bytes as evidence, stops sequence consumption and requires explicit operator recovery; restarting the process without resetting the adapter is not supported.

### Running and validation

After acquiring a real board and validating its electrical/timing budgets:

1. Build the dedicated image with `fpga/build_qdf.tcl` in Vivado from the repository root. Set the four qualified timing-budget variables first. Keep journal/log/temp files under `target/fpga/`. The script uses one Vivado thread, emits routed timing/CDC/DRC/I/O/utilization reports under `target/fpga/qdf-vivado/`, and checks both setup and hold. It requires explicit `QDF_REVIEWED_REPORTS=yes` **after** reviewing unconstrained paths, CDC and DRC before bitstream generation. No old bitstream is deleted or silently reused.
2. Program only the explicitly selected target/device with `fpga/program_qdf.tcl -tclargs EXACT_TARGET EXACT_DEVICE`. It does not choose the first attached device. These scripts have not run under Vivado here; they are not signoff evidence.
3. Reset the adapter with BTN0. Take an exclusive lock on the chosen stable serial-device path and run the Linux example (replace `DEVICE` with the discovered path):

   ```sh
   CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$PWD/target/qdf-board-rust" cargo build -p protocol_emulator --example qdf_board
   CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$PWD/target/qdf-board-rust" flock -n /dev/serial/by-id/DEVICE cargo run -p protocol_emulator --example qdf_board -- /dev/serial/by-id/DEVICE 10
   ```

   The existing project target/toolchain settings still apply. Configure `CARGO_TARGET_DIR` for both commands if overriding the build destination. The example uses `stty`, a real read/write serial `File`, a monotonic event loop and two full-depth host books. On uncertainty it saves the retained packet under `target/qdf-board/` and exits without replay. The 500 ms OS read timeout and two-second transfer budget are explicit error policy, not hard real-time guarantees.

Reproduce the pin proof independently of physical hardware:

```sh
shellcheck fpga/check_qdf_host.sh
bash -n fpga/check_qdf_host.sh
bash fpga/check_qdf_host.sh
```

The runner requires Bash for its address-space/core-dump limits; do not invoke it with `sh`. It uses one build job and a 1 GiB per-process address-space ceiling. All generated netlists, models, source hashes, logs and simulator artifacts are under `target/fpga/qdf-host/`. It lints the production image, performs mapped Xilinx synthesis, then drives the production TT manifest sources and real IHP SRAM through UART and external pins. The only vendor-model lint exceptions concern unused IOBUF electrical parameters and unsupported specify blocks; none relax production RTL checks. The synthesis flow uses combinational ABC mapping between existing registers rather than asking sequential `scorr` to optimize a combinational partition.

The final simulation uses the **production 100 clocks/bit UART and registered 10 MHz TT clock**, not the accelerated 16-clocks/bit configuration. It passed a 512-byte, 57-refill packet: 176.1748 ms total (including checks and injected pause), 173.2033 ms CS-low, minimum observed 5.2 µs phase, exact data/CRC bytes, unchanged distant SRAM sentinel, and bounded timeout stop. The source-hash check includes the latest cascade-aware TT sources with cascade disabled. These are digital functional/cycle results only; no Arty/TT serial or JTAG interface was visible for testing.

No `vivado`, `hw_server` or `xsdb` executable was found in PATH or the accessible parts of `/opt`, `/usr/local` and `/tools/Xilinx` (`/opt/containerd` denied access); the visible Xilinx directory contains auxiliary files, not a working Vivado installation. No Arty/FTDI USB device or `/dev/ttyUSB*`, `/dev/ttyACM*`, `/dev/serial/by-id` port was present. **No bitstream, physical timing closure or board result is claimed.**

### Optional ULPI remains unbound to a board

The inspected `usb_ulpi_fs_cdc_link` exposes separate `sys_clk`/`phy_clk`, sys TX valid/ready/data/last, completion status, sys RX valid/ready/data/last/error/overflow, and PHY data/DIR/NXT/STP plus allow/abort controls. No actual ULPI PHY part, pin map, VBUS/power/reset plan or clock specification was available. This dedicated QDF image does not instantiate ULPI or invent wire semantics, PHY frequency, I/O delays, or CDC false paths. Parent coordination with the ULPI controller owner (`86375c70`) remains required before physical integration.

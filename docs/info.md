# How it works

One Tiny Tapeout ASIC is one Matriochki brick: a 32-bit protocol CPU, one eFPGA, one shared
64 × 16 data SRAM and one eTPU. The CPU has eight 32-bit registers, a 32-bit Q register and a
64-word instruction memory. CPU, eFPGA, eTPU and an optional serial host access the same data
SRAM through a four-client round-robin arbiter; the CPU maps addresses 0–31 to pairs of 16-bit
SRAM words, while addresses 32–127 read as zero and ignore writes. See `docs/architecture.md` for the target and `docs/isa.md` for the instruction
set.

Firmware drives and reads the logical pin bus under cycle-exact control, so protocols such as
UART, SPI and I2C can run in software. The eTPU starts on a rising edge of eFPGA `ext_out[0]`.
The clock target is 10.4 ns (about 96 MHz); final timing depends on physical implementation.
See `docs/STATUS.md` for implementation and validation status.

The pin and loader details below describe the checked-in Tiny Tapeout RTL wrapper, not a
physically signed-off device. It has **one real eFPGA and one eTPU**, with four-lane loader and
status interfaces retained for compatibility. Lanes 1–3 are not extra fabrics. The optional SRAM
host uses otherwise-unused internal lanes and the fourth arbiter slot, without changing the
CPU, ISA, or nested topology. See "Build and verification limits" under How to test before using
the shuttle manifest.

The 24 wrapper pins are shared by a run mode and a load mode, chosen by `uio[0]` (load).

**Run mode** (`uio[0]` low):

- `ui[7:0]` is `pins_in` of the CPU, and also, through one register, `ext_in` of the single
  eFPGA. The eFPGA therefore sees each input one clock after the CPU.
- `uo[7:0]` shows the view chosen by `out_sel` (table below); after reset it is `pins_out`.
- By default, `uio[7:2]` is `pc`, `uio[1]` is `trap`, `uio[0]` is an input.
- With the optional host enabled, `uio[6:2]` becomes the SRAM host port (see "Serial SRAM host port");
  `uio[7]` still shows `pc[5]`. Neither `ui` nor `uo` is borrowed by host transfers.

**Load mode** (`uio[0]` high): the CPU, eFPGA and eTPU are held in reset, and `ui[7:0]` carries a
command stream, sampled on each rising clock edge. The SRAM host and arbiter remain available
for preload. Each command starts with a header byte:

| Header | Command | Data that follows |
| --- | --- | --- |
| `00` | Instruction memory | 128 bytes, one per clock: high byte then low byte of word 0, then word 1, ... word 63. |
| `10`–`13` | eFPGA chain lane b = header[1:0]; only lane 0 is physical | 22 bytes, each held for 8 clocks (only the first is sampled). |
| `20`–`2F` | `out_sel` = header[3:0] | none |
| `30` | Enable serial SRAM host; releases `uio[4:2]` to inputs | none |
| `31` | Disable serial SRAM host; restores legacy PC outputs | none |
| any other | no operation | none |

The byte after the last data byte is the next header, so several commands can follow one another
in one load. Dropping `uio[0]` aborts a **loader** command in progress, but not an SRAM host
transaction. Header values inside an IMEM/configuration payload are data, not commands. Host
mode and `out_sel` survive load transitions; global `rst_n` clears both.

eFPGA chain bit order: the 176-bit configuration vector of `systemverilog/rtl/br_efpga.sv` is sent most
significant bit first. Byte 0 bit 7 is vector bit 175, byte 0 bit 0 is bit 168, and byte 21 bit 0
is bit 0. A chain is marked valid only when all 22 bytes are in; a new `1b` header clears it.

eFPGA update: the fabric is in reset during load, so a valid lane-0 chain is copied into the active
configuration on the first clock after `uio[0]` falls, the same clock on which the CPU starts.
The chains keep their contents, so every later load re-applies them. Reset (`rst_n`) or a new
header for that lane forgets a configuration. Lanes 1–3 still accept their full payloads for loader
compatibility but have no fabric effect.

Output select (`out_sel`, cleared by reset, not by load):

| `out_sel` | `uo[7:0]` |
| --- | --- |
| 0 | `pins_out` |
| 1 | `ext_out` of the physical eFPGA (lane 0) |
| 2–4 | `00`, including while the internal SRAM host is active |
| 5 | `{000, etpu_busy, 000, etpu_done}` |
| 6 | `{00, trap_pc[5:0]}` |
| 7 | `trap_word[15:8]` |
| 8 | `trap_word[7:0]` |
| 9–15 | `00` |

Changing `out_sel` needs a load, which resets the CPU. To read the trap views, select them, then
run the program again: the instruction memory keeps its contents.

## Serial SRAM host port

Enable with header `30` while load is high and the loader is between commands. This port works
both during load (preload) and during run (live reads/refills). The default pin map is unchanged
until enabled:

| Pin | Host disabled (`uio_oe = FE`) | Host enabled (`uio_oe = E2`) |
| --- | --- | --- |
| `uio[0]` | Load input | Load input |
| `uio[1]` | Trap output | Trap output |
| `uio[2]` | `pc[0]` output | SELECT input, active high |
| `uio[3]` | `pc[1]` output | STEP input, active high clock enable |
| `uio[4]` | `pc[2]` output | MOSI input |
| `uio[5]` | `pc[3]` output | DONE output, high when response is ready |
| `uio[6]` | `pc[4]` output | MISO output |
| `uio[7]` | `pc[5]` output | `pc[5]` output |

This is a synchronous shift port, **not an independently clocked SPI interface**. All inputs,
including load, reset, SELECT, STEP and MOSI, must meet setup/hold at the common `clk` rising
edge. There are no asynchronous-input synchronizers. STEP held high advances one bit on **every**
rising `clk`; a slow host should hold STEP low between individual enabled edges. Sample outputs
after they settle. Do not drive `uio[4:2]` until header `30` has released their output enables.
Release them **before** header `31` or global reset restores PC outputs. Pull-downs on SELECT/STEP
are recommended so they remain defined while the external driver is high-impedance. Do not drive
DONE, MISO, trap or `pc[5]`.

One transaction accesses one physical 16-bit cell:

1. Hold SELECT low for at least one rising edge to reset framing. Keep STEP low.
2. Raise SELECT. Send **23 bits MSB first** on MOSI, each sampled with STEP high:
   `{write, address[5:0], data[15:0]}`. `write=1` writes; `write=0` reads (send zero data).
   SELECT may be raised together with the first command bit after the sampled deselect.
3. After command bit 23, hold STEP low and SELECT high until DONE is high. Without contention,
   DONE rises four clocks after bit 23; with the other three clients requesting, the bound is seven.
   Use DONE, not a hardcoded delay. A write response echoes the written halfword; a read response
   contains the SRAM value. This includes the real SRAM/arbiter's registered response latency.
4. Read 16 MISO bits MSB first. **Sample the current bit before each STEP-enabled edge**; the edge
   shifts the next bit into place. DONE remains high throughout. MOSI is ignored for the response.
5. Lower SELECT for at least one rising edge before the next command. Extra response STEP edges
   shift zeros and do not repeat the access. Keeping SELECT high never starts another command.

SELECT low aborts partial commands and cancels complete requests not yet granted. An already
**granted write is committed and cannot be rolled back**, even if the response is abandoned.
Here grant/commit means the rising edge that performs the SRAM access, not just a combinational
selection before that edge. SELECT low or global reset suppresses an ungranted access on the
next edge; `31` instead updates host mode after its command edge and can coincide with a write
grant on that edge. Disable is not a rollback operation.
Global reset cancels host/arbiter state, but **does not erase committed SRAM or IMEM contents**.
Reset on an IMEM low-byte edge cancels that pending word write, including at words 0 and 63;
previously committed instructions remain intact. Load resets the original clients, not this host/arbiter path; host command and response framing
survive either load transition. Reset/load can abandon a CPU word access between its halfwords.

CPU word `a` maps to physical cell `2*a` (bits 15:0) and `2*a+1` (bits 31:16). Both serial address
and halfword fields are MSB first; this is independent of the CPU's low-half-first mapping. For
example, CPU word 0 = `014000F4` is two writes: cell 0 = `00F4`, then cell 1 = `0140`. Cell addresses
are 0–63; CPU word addresses are 0–31. There is no bank selection or additional storage.

For direct `br_brick` integration, `SRAM_HOST=1` requires **`N_EXT >= 4` and `N_OUT >= 2`**:
the sideband needs four input bits (SELECT/GO/SHIFT/MOSI) and two output bits (MISO/BUSY).
Invalid enabled widths fail with an explicit parameter diagnostic. With the default
`SRAM_HOST=0`, narrow configurations including `N_EXT=1, N_OUT=1` remain supported and lane 1
stays zero; host-only bit selections are elaborated only for valid enabled configurations.

**Atomicity and ownership:** arbitration serializes individual halfwords, not entire 32-bit CPU
words, mailbox batches or packets. Do not overwrite data while the CPU/eTPU/eFPGA consumes it.
Use firmware's ownership handshake for live access. The QDF producer sequence is below.

## QDF preload and live refill

The firmware, byte transformation and wire format are described in [QDF](qdf.md). QDF uses
`out_sel=0`, DATA=`uo[0]`, SCK=`uo[1]`, CS=`uo[2]`, outputs 3–7 low. Streaming request is `ui[7]`.
These pins do **not** overlap the SRAM host pins. Keep eFPGA/eTPU SRAM writers inactive (the
post-global-reset configuration); a previously loaded lane-0 chain is re-applied on later loads.

For a one-shot preload:

1. With the host's `uio[4:2]` drivers released, assert global reset and load, then release reset while
   keeping load high. Global reset clears old eFPGA configuration and selects CPU outputs.
2. Load all 64 IMEM words with header `00`, padding the desired `qdf_1001/1002/1003.hex` with
   `E000` NOPs. IMEM and SRAM power up unknown; neither is implicitly zero-filled by reset.
3. Send header `30`; after the direction change, drive SELECT/STEP low for a sampled edge. While
   doing serial transfers with load high, leave `ui=FF` (a harmless loader NOP).
4. Preload the transformed CPU words from the assembly header or
   `cargo run --quiet -p protocol_emulator --example qdf_preloaded -- --preload qdf_1001`, using two
   halfword transactions per word. Initialize all required padding/unused slots of the image to
   zero. Raw packet `.mem` files are **not** serializer SRAM images.
5. Finish/deselect the host transaction. Set runtime `ui` inputs (normally zero, especially `ui[7]`
   low) **before dropping load**; do not leave the loader's `FF` on the running CPU inputs. Keep
   `out_sel=0`. The CPU starts at PC 0 and sends one packet; the host may remain enabled.

For live refill, load `qdf_stream.hex` instead and explicitly write **CPU word 4 = 0** (physical
cells 8 and 9) before starting. Begin with `ui[7]=0`. Thereafter keep load low throughout:

1. Poll CPU word 4 via the serial host until READY (`1`).
2. Write the three transformed data words 0–2 (up to nine wire bytes total), zeroing unused slots;
   write word 3 = `1` for the final chunk, otherwise `0`.
3. Only after all writes complete, raise `ui[7]`. Keep words 0–3 unchanged until CPU status reads
   ACCEPTED (`2`). The CPU sets BUSY (`0`) while transmitting/consuming the chunk.
4. Lower `ui[7]`, wait for READY again, and submit the next chunk or packet. Never refill while
   BUSY. Only the final chunk releases CS; delays between chunks merely stretch SCK low.

This is **live refill without CPU reset**, not a repeated load operation. To abandon an incomplete
packet, raise load (or reset), which resets the CPU and truncates the QDF frame. Ignore that partial
frame at the receiver, deselect/finish any host transaction, explicitly reinitialize status word 4,
restore `ui[7]=0`, and restart at PC 0. SRAM is retained, including stale status/data unless rewritten.
Reset drives the QDF output bus to zero, not CS-high; arm capture after firmware establishes idle.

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

Example eFPGA configuration, lane 0 with `ext_out[j] = ext_in[j]`: vector bits `132 + 4j` to
`135 + 4j` hold `j + 1`, all other bits are 0. Send `10`, then the 22 bytes
`00 08 76 54 32 10` followed by 16 bytes `00`, then `21` to show it on `uo`; after the load, `uo`
follows `ui` one clock later. Legacy lanes 1–3 and output views 2–4 do not mirror inputs.

The bench `tiny_tapeout/test/tb_tt_um_protocol_emulator.sv` runs a program and prints
`<cycle> <pc> <pins_out>` (`+HEX=`, `+CYCLES=`, `+PINS=`), or checks the eFPGA, output-select and
trap views with `+SELFTEST`.

The new pin-only test runner also executes that legacy self-test:

```sh
# Requires Icarus (iverilog/vvp), Verilator, Yosys, timeout and the installed IHP PDK models.
# cargo xtask tt-precheck pdk installs the pinned PDK if needed.
sh tiny_tapeout/test/run_qdf.sh
cargo xtask sv-check
```

Physical builds read the soft `project.source_files` list from `tiny_tapeout/info.yaml` and take
each hardened block from its `MACROS.vh` view. RTL runners instead read
`tiny_tapeout/behavioral_sources.f`, which adds the behavioral macro implementations to those same
soft sources. The QDF runner first elaborates, lints and synthesizes the production TT top without
a bench, then compiles the pin benches with the behavioral list. It also lints, synthesizes and simulates six legal Brick width configurations
(host off: `1/1`, `3/1`, `4/1`; host on: `4/2`, `4/3`, `8/2`, written as `N_EXT/N_OUT`).
`tb_br_sram_host_params.sv` loads IMEM through public Brick ports, checks CPU store/load through
the real SRAM, and checks host preload/readback at minimum and wider widths. Enabled `3/2`,
`4/1` and `1/1` cases must fail with the explicit width-contract diagnostic, not a range error.
The list includes the current Brick, all four clients and unmodified arbiter; the runner adds the
real synchronous IHP SRAM model. `tb_tt_qdf.sv` uses only top-level pins: no hierarchy access, memory injection,
force, substitute SRAM or production test hooks. It checks exact QDF vectors, a 512-byte live
packet, pauses, timing minima, byte order, first/last cells, every incomplete command length,
pre-/post-grant aborts, reset/retention (including reset on the first/last IMEM low-byte edges,
observed through CPU trap-word pins), load transitions, legacy-view isolation and four-client
contention. The abort-edge sweep covers SELECT/reset/disable from before grant through response
ready. Combined loader/host checks retain lane-0 configuration and output selection across host
mode changes and ignored lane 1–3 payloads, including traffic during a host command/response;
only global reset forgets that retained configuration. Tool warnings and missing standalone
`PASS` lines on successful simulations fail the runner. Lint/synthesis use the project's SRAM
interface stub; production-top elaboration and all simulations use the actual PDK SRAM models.
Logs and simulator executables are retained in `target/tt-qdf/`. The existing generic gate covers
lint, synthesis and broader regression tests; its older QDF harness alone is not evidence of host
pin access.

## Build and verification limits

- Root `info.yaml` is a symlink to the canonical `tiny_tapeout/info.yaml`. Its nine physical
  sources exclude the four hardened behavioral modules and their private dependencies;
  `src/config.json` supplies their `MACROS.vh` views instead, preventing duplicate module
  declarations. `tiny_tapeout/behavioral_sources.f` lists all 17 RTL simulation sources in compile
  order, and the runners derive their compiler inputs from that file. Both manifests reject
  unsupported entries or an empty list; the physical reader accepts the current double-quoted,
  one-filename-per-line YAML layout and is not a general YAML parser.
- Physical follow-up has aligned `tiny_tapeout/src/config.json` to the single
  `brick/data_sram/u_macro`; its static configuration-contract tests pass. This is **not physical
  signoff**: static contracts
  and manifest-driven RTL elaboration do not establish implemented floorplan/power connectivity,
  placement, DRC/LVS, area or 96 MHz timing closure. The host-enabled RTL is a new revision and
  is not physically qualified by earlier accepted-stage results or diagnostic runs.
- Storage remains **128 bytes total**, not a 512-byte packet buffer. Live QDF uses a 20-byte mailbox
  and leaves packet construction, CRC, chunk ownership and scheduling to the external host.
- Host mode costs `pc[4:0]` debug visibility. There is no independent host clock, CDC bridge,
  autonomous feeder, rate guarantee, or additional QDF wire. Electrical timing and host pin
  tri-stating must be implemented by the board-side driver.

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

# Status

This file lists what is built, what is verified, what is open and what is deferred. Each item is
stated here once; the owner doc gives the detail.

Labels used below:

- **measured**: from a flow run whose record is in the repository.
- **reported by the author**: stated by the author. Not re-verified in this checkout.
- **historical**: run on an older tool or PDK pin. Not rerun on the current pins.

## Summary

- Built and simulated: the SystemVerilog core and wrapper, the Rust, OCaml, Hardcaml and SystemC
  models, the bridge with its SRAM arbiter and client-0 cache, the eFPGA client, `etpu_dual`, the
  four-bridge/four-eTPU grid (`br_etpu_grid`), and the L1/L2/L3 cache hierarchy (`pe_cache_hier`).
- Not connected: the caches are not connected to the CPU core, and the ISA has no load or store.
- Not in the submitted Tiny Tapeout design: the full brick's bridges, eTPUs, caches and 32-bit
  CPU grid. `tiny_tapeout/src/` contains one core and its wrapper; area estimates show that the full
  brick exceeds the available 8 × 4 tile budget. See [architecture.md](architecture.md#area).
- Only the bridge (`br_bridge_A7`) and the CPU and eTPU runs have place-and-route figures; see
  [architecture.md](architecture.md#area).

### Hardware not built

- **Cache-to-CPU wiring.** The caches are not connected to the CPU core. The ISA has no load or
  store, so no program can read a bridge SRAM. See [architecture.md](architecture.md#cache-hierarchy).
- **32-bit CPU grid.** Not in RTL; its timing has not been measured. The 50 MHz figure is a
  working target, not a verified grid frequency.
- **Bridge/eTPU grid.** `etpu_dual` and `br_etpu_grid` are simulation-only: not hardened and not in
  the Tiny Tapeout design, whose `src/` contains only the core and wrapper. The grid wires four
  bridges and four eTPUs, but not the 32-bit CPU or the L1/L2/L3 caches. `pe_cache_hier` is
  simulation-only and checked against four real bridges. See
  [architecture.md](architecture.md#etpu).
- **Hardened eTPU.** A standalone `etpu` was hardened only in a historical run (LibreLane 3.1.0.dev4,
  PDK `89d42ee6`). See [verification.md](verification.md#etpu-hardening).
- **Separate 4-bit CPU module.** There is none in RTL. The split exists only in the datapath of
  `rtl/protocol_emulator.sv`. See [architecture.md](architecture.md#tiny-cpu-as-two-4-bit-cpus).
- **Carry, zero and flag path.** Its timing in the combined EX cycle is not measured.
- **Hit rates.** Not measured, because no program reads a bridge SRAM yet.
- **eFPGA use at brick level.** Each `br_bridge` includes an eFPGA and serial SRAM client, and
  `br_etpu_grid` exposes per-bridge fabric I/O and configuration signals. No real fabric program has
  run through that client, and the brick-level pin/bus mapping is not defined.
- **Partitioner.** It places programs and buffers, but it is not tied to the RTL. Its cost figures are estimates.
- **Clock.** The working target is 50 MHz (`config.json` sets a 20 ns period). The final value
  comes from the worst path after place and route.
- **USB.** Stops at the USB 1.1 low-speed ACK waveform, with logic levels only. See [protocols.md](protocols.md#usb-11-low-speed-ack).
- **Alternate RTL.** The Veryl and Spade translations cover only the ALU slice. The OCaml transpiler
  lowers a small subset; see [verification.md](verification.md#ocaml-systemverilog-transpiler).
- **Open design work.** The Matriochki join between bricks is not designed. Remaining integration
  work includes the brick-level eFPGA pin/bus mapping, cache-to-CPU access (blocked on an ISA
  load/store decision), and centring the design so related macros cluster in place and route.

### Claims not re-verified here

- **Precheck on GitHub Actions.** The latest run reportedly passed the full test suite, including
  the CMOS5L precheck. Reported by the author.
- **Local CMOS5L build and precheck.** Reported by the author for the 8 x 4 IHP target. No log is in
  this checkout. See [verification.md](verification.md#tiny-tapeout).
- **Local `pdn_regions.tcl` hardening.** Reported zero DRC, LVS, antenna, slew, fanout and cap
  violations, and a passing local precheck. It has not run on CI.
- **Bridge `br_bridge_A7`.** Reported as clean on DRC, LVS, antenna, slew, fanout and cap, with
  setup +5.93 ns and hold +0.116 ns, and one `RSZ-0065` advisory. The run record is not in this
  checkout. See [verification.md](verification.md#fabric-with-the-sram-macro).
- **Historical CPU and eTPU runs.** The CPU and eTPU area figures come from runs on PDK `89d42ee6`.
  They have not been rerun on the current pin. See [architecture.md](architecture.md#area).
- **SRAM timing.** The clock-to-data figure of 4.9 to 5.1 ns comes from the PDK datasheet and liberty
  and was not rechecked here. See [verification.md](verification.md#sram).
- **Arty A7-35T OLED demo.** Reported as programmed and running `SPI DEMO` with moving SPI traces.
  No hardware log, photo or bitstream record is in the repository. See [arty_a7.md](arty_a7.md).
- **Docker image.** `librelane --version` and `librelane --smoke-test` were reported to pass in the
  image. The image was not rebuilt in this pass. See [development.md](development.md).
- **Yosys area figures.** The bridge figures from Yosys are pre-placement estimates, not comparable
  to the measured 120,649 µm². See [architecture.md](architecture.md#area).
- **Protocol specs.** I3C header and bit-order points and the Camera Link bit order and clock pattern
  are not verified against the MIPI and Camera Link specifications. See [protocols.md](protocols.md).

### Decisions to be made

The items below are open choices; fixed constraints are noted where relevant. The design in the owner doc is the one currently defined.

- **Cache-to-CPU wiring.** Approve an ISA change that adds load and store. Without it, the cache
  hit rates cannot be measured.
- **Per-nibble control.** Eight program memories instead of four, about 200,704 µm² of extra flops
  (derived as 4 × 50,176). See [architecture.md](architecture.md#tiny-cpu-as-two-4-bit-cpus).
- **Instruction fetch implementation.** The four tiny CPUs use the same program counter (decided).
  Whether they keep replicated instruction memories and decoders or share one fetch block remains open.
- **`pins_out[7:4]`.** Whether the high nibble's pins take four more wires from the link or are
  driven directly.
- **Bus for `ext_in` and `ext_out`.** The bus each bridge uses.
- **Instruction memory.** Flops or SRAM. A registered SRAM read adds one cycle to the fetch path.
- **IMEM size.** Fixed at 64 words; a larger program counter changes the JMP layout (see [isa.md](isa.md#8-not-modelled)).
- **Pin-driving programs.** A pin bus for every CPU, or keep the limit of one pin-driving program at a time.
- **eFPGA command path.** The serial 23-bit command path, or a wider parallel port with its routing
  and configuration cost.
- **Cache sizes.** `CPU_CACHE_LINES` (default 2) and the L1/L2/L3 line counts (default 1/2/4).
- **Grid cache hierarchy.** Whether it is worth its area once real load traffic exists.
- **Cache response gating.** Gate only on a hit signal from `br_cache`, or keep gating clients 1 to 3 on every client-0 read.
- **Snoop wires.** How they are routed from the bridges to the CPUs.
- **eTPU throughput.** Whether one STREAM every three cycles is enough, or the port needs pipelining.
- **eTPU input register.** Whether to add one to split the worst path, at one cycle of latency in
  both the RTL and the Rust model.
- **Bridge count and density.** The `N_LUT` lever, fewer bridges, and the 60% and 80% density targets.
- **Tile budget.** How much of the competition's 8 x 4 tile the grid uses.
- **Area question.** Whether the area trade-off in [architecture.md](architecture.md#area) is acceptable.
- **I3C.** Whether SDR traffic uses push-pull drive after the header; the example keeps open-drain.

### Docs and process

- **Linter warnings.** An earlier Wokwi lint log reported 106 `TIMESCALEMOD` warnings from stale
  generated blackbox files mixed with RTL copied from an older build. A newer local lint log is clean;
  `scripts/sv_check.sh` also passes with warnings treated as errors. The Wokwi flow was not rerun in
  this pass, and no PDK model or warning suppression was changed.
- **Area reports.** The raw reports are in untracked `target/tmp/` scratch directories, so the
  repository does not hold them. Commit them, or drop the pointer in [architecture.md](architecture.md#area).
- **Doc structure.** Current pins are listed only in [development.md](development.md#current-pins).
  Per-run provenance pins stay with their run's data, which is historical for the CPU and eTPU.
- **Symlink.** `docs/info.md` is a symlink to `tiny_tapeout/docs/info.md`, on purpose.
- **Untracked file.** `uv.lock` is untracked and not part of the repository.

### Deferred

- **NIC100 Ethernet demo.** Not implemented. The Arty top leaves JA and JB unused.
- **Docker Hub push.** Not done.
- **USB full-speed example.** Not feasible at the current 50 MHz timing resolution. High-speed,
  SuperSpeed and USB4 need PHY/SerDes hardware. Deferred until the design is finished.


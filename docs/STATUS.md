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
  four-bridge/four-eTPU grid (`br_etpu_grid`), the L1/L2/L3 cache hierarchy (`pe_cache_hier`), and
  the Matriochki brick (`br_brick`: 32-bit CPU, caches, four bridges and four eTPUs). The Rust brick
  model (`crates/protocol_emulator/src/brick.rs`) has no cache model.
- Wired: in the brick, the caches sit between the CPU and the bridge SRAMs (`rtl/br_brick.sv`), and
  the ISA has load and store ([isa.md](isa.md#33-memory-words-sub-opcode-7)). No hit rate has been
  measured from a real program. See [architecture.md](architecture.md#cache-hierarchy).
- The submitted Tiny Tapeout design wraps the full brick (`br_brick`, in
  `tiny_tapeout/src/tt_um_protocol_emulator.sv`). A mixed-method, pre-placement estimate for the brick
  is below the 85%-density budget, but fit is not established until an integrated place-and-route
  run. Six full-brick runs at 10.4 ns (`TT_FLAT_5` to `TT_FLAT_9` and `TT_FLAT_AREA1`; 85% density,
  except 78% in `TT_FLAT_9`) did not pass: each fails the detailed-placement check DPL-0033. In
  `TT_FLAT_5` the post-CTS repair logs RSZ-0062 (setup violations it could not repair) before
  DPL-0033. No run reached DRC or LVS. The runs are in `target/librelane/runs/`, which
  `scripts/librelane/runs` links to, and are gitignored. See [architecture.md](architecture.md#area).
- **CPU-first placement diagnostics (2026-12-10):** the separate `br_stage` builds pass strict
  detailed placement in sequence: centred 32-bit CPU/cache; plus West bridge; plus NW eTPU;
  then all four bridges and four eTPUs. The all-block diagnostic reports 769,612 µm² instance
  area and zero placement/power-grid violations, with unchanged 64×16 SRAMs. It uses provisional
  non-compass standard-cell fences, not rotated reusable macros, and has not run CTS/routing or
  signoff. It does not replace the submission or prove the required U-shaped/rotated floorplan.
  See [staged results](../scripts/librelane/staged/RESULTS.md).
- **Production-top integration (2026-12-11):** fresh Tiny Tapeout builds exposed a missing SRAM
  macro declaration, then four unplaced SRAMs. The config now supplies the macro views, four
  placements and multilayer PDN. Saved-state replays on the unchanged production RTL pass
  power-grid checks (both supplies zero) and detailed placement (zero violations). Stock CTS
  still fails DPL-0033; diamond CTS passes placement but post-CTS repair inserts 7,472 hold buffers
  and fails DPL-0036. A changed-pin standalone bridge also fails post-CTS legalization. Neither
  new path reaches routing, DRC, LVS or precheck. See [physical progress](physical_progress.md)
  for run paths, hashes, timing qualifications and limits.
- Only the bridge (`br_bridge_A7`) and the CPU and eTPU runs have place-and-route figures; see
  [architecture.md](architecture.md#area).

### Hardware not built

- **32-bit CPU.** `rtl/pe_cpu32.sv` implements and simulates the eight-slice functional CPU with
  one shared PC, decoder and instruction memory. The U-shaped physical layout required in
  [Physical floorplan requirement](architecture.md#physical-floorplan-requirement) has not been built
  or measured. The 96 MHz figure is a working target, not a verified
  operating frequency.
- **Bridge/eTPU grid.** `etpu_dual` has no committed hardening record; a local run (S_etpu_dual_1,
  gitignored) reports 90,756 µm² stdcell and -1.01 ns slow-corner setup WNS. `br_etpu_grid` has none.
  Both are in the Tiny Tapeout design through `br_brick`. The grid wires four bridges and
  four eTPUs; the brick adds the 32-bit CPU and the L1/L2/L3 caches. `pe_cache_hier` is checked in
  simulation against four real bridges. See [architecture.md](architecture.md#etpu).
- **Physical floorplan requirement.** Not implemented. The requirement is one reusable bridge macro
  placed four times by rotation (W, N, E, S), one reusable `etpu_dual` corner macro with rotations, a
  centred U-shaped CPU built from nibbles and tiny CPUs, and flat top-level routing. `br_etpu_grid`
  uses plain instances, and the flow defines one centred CPU rectangle only. The old bridge outline
  (290 × 401.4 µm, run `br_bridge_B7`) makes landscape corner slots incompatible with an eTPU rotated
  90 or 270 degrees, per the physical check. It does not rule out all layouts. See
  [architecture.md](architecture.md#physical-floorplan-requirement).
- **Hardened eTPU.** The standalone `etpu` hardening result predates the current input-register and
  configurable-accumulator RTL. Five `etpu_dual` hardening runs at 10.4 ns passed DRC/LVS/antenna
  but still miss slow-corner setup by about 0.99 ns with the best MAC (see
  [physical progress](physical_progress.md)); a two-stage MAC RTL that splits the multiplier from
  the accumulator adder is implemented in `rtl/etpu.sv` and all four models, but has no hardening
  run yet. See [verification.md](verification.md#etpu-hardening).
- **Separate 4-bit CPU module.** There is none in RTL. The split exists only in the datapath of
  `rtl/protocol_emulator.sv`. See [architecture.md](architecture.md#tiny-cpu-as-two-4-bit-cpus).
- **Carry, zero and flag path.** Its timing in the combined EX cycle is not measured.
- **Hit rates.** Not measured from real programs. The brick bench runs one LD/ST program and checks
  one L3 read hit, which is a functional check, not a rate.
- **eFPGA use at brick level.** Each `br_bridge` includes an eFPGA and serial SRAM client, and
  `br_etpu_grid` exposes per-bridge fabric I/O and configuration signals. No real fabric program has
  run through that client. The bus each bridge uses is not decided. The Tiny Tapeout wrapper feeds
  all four bridges' `ext_in` from the same input pins.
- **Partitioner.** It places programs and buffers, but it is not tied to the RTL. Its cost figures are estimates.
- **Clock and density.** The configured target is 96 MHz (10.4 ns) at 85% density; neither has
  been validated by a fresh hardening run. Existing reports use a 20 ns period. The CPU's reported
  +9.304 ns setup slack has no recorded path type; if register-to-register, the implied path budget
  is about 10.7 ns, near the target period. The eight-nibble carry path is unmeasured. The reported
  bridge input-to-output slack derives to about +0.17 ns at 10.4 ns if unchanged. These old-run
  calculations are not predictions; details are in [architecture.md](architecture.md#area) and
  [verification.md](verification.md#fabric-with-the-sram-macro).
- **USB.** Stops at the USB 1.1 low-speed ACK waveform, with logic levels only. See [protocols.md](protocols.md#usb-11-low-speed-ack).
- **Alternate RTL.** Generated Veryl covers the full brick. Compile/lint and parameter checks
  passed on 2026-12-11. The new `scripts/test_veryl_brick.sh` also passes eight directed full-brick
  cases (11,712 paired cycles), exact four-state traces and independent expected-result checks;
  three injected CPU/eFPGA/eTPU mutations are detected. This is simulation regression, not formal
  equivalence or physical signoff; see [its limits](../veryl/test/README.md#limits). Veryl formatter
  drift remains. Spade is still not a full core or brick: it covers the ALU and two leaf memories.
  The 4,096-input ALU comparison and 21 seeded memory runs were rerun successfully. The OCaml
  transpiler lowers a bounded subset; see [verification.md](verification.md#ocaml-systemverilog-transpiler).
- **Open design work.** The Matriochki join between bricks is not designed. Remaining integration
  work includes the brick-level eFPGA pin/bus mapping, closing place and route of the full brick (see
  Summary), and the physical floorplan requirement above.

### Claims not re-verified here

- **Precheck on GitHub Actions.** The latest run reportedly passed the full test suite, including
  the CMOS5L precheck. Reported by the author.
- **Local CMOS5L build and precheck.** Reported by the author for the 8 x 4 IHP target. No log is in
  this checkout. See [verification.md](verification.md#tiny-tapeout).
- **Local `pdn_regions.tcl` hardening.** Reported zero DRC, LVS, antenna, slew, fanout and cap
  violations, and a passing local precheck. It has not run on CI. No full-brick run in
  `target/librelane/runs/` reached DRC or LVS, so this claim cannot be checked against this checkout.
- **Bridge `br_bridge_A7`.** Reported as clean on DRC, LVS, antenna, slew, fanout and cap, with
  setup +5.93 ns and hold +0.116 ns, and one `RSZ-0065` advisory. The run record is not in this
  checkout. See [verification.md](verification.md#fabric-with-the-sram-macro).
- **Historical CPU and eTPU runs.** The CPU and eTPU area figures come from older runs and do not
  represent the current eight-slice CPU or input-registered, parameterized eTPU RTL. See
  [architecture.md](architecture.md#area).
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

The items below are open choices; fixed constraints are noted where relevant. The design in [architecture.md](architecture.md) is the currently defined proposal.

- **Cache-to-CPU wiring.** The ISA change and the wiring are in place: load and store are in
  [isa.md](isa.md#33-memory-words-sub-opcode-7), and the cache is wired in `rtl/br_brick.sv`. Still
  open: no hit rate has been measured from a program with load and store.

- **Instruction fetch.** One PC, decoder and instruction memory shared across the eight slices is
  implemented in `pe_cpu32`. Physical placement of the shared fetch logic is not yet defined.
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
- **eTPU throughput.** The unpipelined port sustains at most one STREAM every four cycles without
  contention. Whether that is enough or the port needs further pipelining remains open.
- **Bridge count and density.** Four bridges, four eTPUs and 256 SRAM words are fixed requirements.
  The current placement-density target is 85%; improve block shape, clocking, placement and routing
  rather than silently reducing those resources.
- **Bridge and corner shape.** The bridge outline and rotations that let an eTPU fit each corner. The
  old 290 × 401.4 µm outline makes landscape corners incompatible with an eTPU rotated 90 or 270
  degrees. An alternative shape is under investigation.
- **Tile budget.** How much of the competition's 8 x 4 tile the grid uses.
- **Area question.** Whether the area trade-off in [architecture.md](architecture.md#area) is acceptable.
- **I3C.** Whether SDR traffic uses push-pull drive after the header; the example keeps open-drain.

### Docs and process

- **Linter warnings.** An earlier Wokwi lint log reported 106 `TIMESCALEMOD` warnings from stale
  generated blackbox files mixed with RTL copied from an older build. A newer local lint log is clean;
  `scripts/sv_check.sh` also passes with warnings treated as errors. The Wokwi flow was not rerun in
  this pass, and no PDK model or warning suppression was changed.
- **Area reports.** The raw Yosys reports named in [architecture.md](architecture.md#area) were written
  to untracked `target/tmp/` scratch directories. Both are empty in this checkout. Restore them, or
  drop the pointer.
- **Doc structure.** Current pins are listed only in [development.md](development.md#current-pins).
  Per-run provenance pins stay with their run's data, which is historical for the CPU and eTPU.
- **Symlink.** `docs/info.md` is a symlink to `tiny_tapeout/docs/info.md`, on purpose.
- **Untracked file.** `uv.lock` is untracked and not part of the repository.

### Deferred

- **NIC100 Ethernet demo.** Not implemented. The Arty top leaves JA and JB unused.
- **Docker Hub push.** Not done.
- **USB full-speed example.** Not implemented. At 96 MHz a full-speed bit is 8 cycles, so it is
  feasible in principle on timing resolution ([protocols.md](protocols.md#usb-11-low-speed-ack)).
  High-speed, SuperSpeed and USB4 need PHY/SerDes hardware. Deferred until the design is finished.


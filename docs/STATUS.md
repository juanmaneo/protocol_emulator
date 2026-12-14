# Status: what is not done

Only open work is listed here. The [architecture](architecture.md) is the target; a software model,
component result or legal placement is not full-chip validation.

## Models and HDL

- Spade still lacks full CPU and brick lowering; only the ALU and two memory leaves are supported.
  See the [transpiler limits](../ocaml/transpiler/VALIDATION.md#spade-completed-leaf-support-not-full-cpu-support).
- Arty A7 still needs Vivado implementation, 100 MHz timing closure, a bitstream and validation
  on an attached board. Simulation and Yosys synthesis are not hardware validation.

## Protocols

- USB CPU transmission beyond the bounded five-word Full-Speed staging buffer and general reception
  remain open. The legacy handshake capture requires single-cycle stores, incompatible with the
  stalling shared SRAM. Clock recovery, SOF/microframe cadence, reset/chirp timing and electrical
  compliance remain unverified.
- USB 3.x still needs a complete LTSSM, timers, packet processing, credit/sequence accounting,
  port-role policy and physical link. Gen 2/USB4 need complete link operation, USB4 router/path
  management and USB3/PCIe/DisplayPort tunneling. See [implemented behavior](protocols.md).
- The [standalone FS/LS ULPI frontend](usb_ulpi.md) still needs PHY configuration, buffering,
  CDC, controller and board integration. The four-LUT fabric and serial SRAM path cannot sustain
  480 Mbit/s; ULPI plus the parallel cascade exceeds the harness budget. A faster CPU alone is
  insufficient; see the [capacity analysis](../scripts/librelane/staged/AREA.md).
- [QDF examples](qdf.md) need a hardware SRAM preload/refill path; the current loader only loads
  instructions/configuration. Autonomous publishing/receiving also needs scheduling and enough
  storage for transactional packets/books; the 128-byte SRAM cannot hold a 512-byte packet.

## Physical

- Resolve post-CTS repair legalization without weakening displacement, timing or area guards.
  Capacity now passes at 68.96% shared occupancy against an 85% limit. A diagnostic legalizer
  correction achieves geometric placement, but four helpers violate the original-input displacement
  guard; three cannot reach their owner fences within 500 µm. Repair insertion/ownership needs
  investigation before freezing a new input. The die remains 1724.16 × 710.64 µm at 10.4 ns.
- Qualify the standalone CPU, SRAM wrapper, eFPGA and single-client eTPU on current constraints.
  The older CPU run missed slow-corner setup by 2.012 ns; it does not qualify the current RTL.
- Finish the harness pin/multiplexing audit and independent perimeter corridor/access validation.
  Resolve remaining PDN warnings and `DRT-0349`; stop on power-grid violations.
- Complete repaired legalization, flat routing, setup/hold closure, antenna, signoff DRC and LVS,
  then Tiny Tapeout precheck on the final streamout. No integrated routed signoff or precheck pass
  exists. Keep source/tool/PDK pins, resolved configuration and reports with every result.
  [Physical evidence](../scripts/librelane/staged/RESULTS.md) distinguishes accepted stages from
  rejected repair attempts; [development](development.md#tiny-tapeout-flow) describes the tooling.

## Multi-brick

- Define the electrical edge interface and harness pin allocation for the existing functional
  CPU cascade. The software partitioner is not an implemented physical interconnect.

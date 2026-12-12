# Brick physical validation

The [target floorplan](architecture.md#physical-floorplan-requirement) is not yet signed off. The fixed die is 1724.16 × 710.64 µm and the clock target is 10.4 ns. Qualify the components first, then verify the flat composition and the final Tiny Tapeout streamout.

## Standalone qualification

| Part | Evidence | Open gate |
| --- | --- | --- |
| 32-bit CPU | `CPU32_PREFIX_1` completed routing and passed Magic/KLayout DRC and LVS. Slow-corner setup WNS was −2.012 ns, TNS −17.939 ns, with 36 setup violations. The worst path went from registered `fn[2]` through the ALU zero-detect logic to `zero_hi_out`. The run also had a max-fanout violation and flow warnings. | Close timing and resolve warnings at 10.4 ns; measure the routed footprint and post-CTS growth. |
| Data SRAM | The pinned SRAM LEF defines a 236.8 × 64.36 µm hard macro. The [SRAM verification](verification.md#sram) describes the wrapper test and model. | Qualify the one-macro wrapper with power hookups, GDS/LEF/timing views, halo and signal access. |
| eFPGA | Standalone fabric work exists; no fresh result is claimed on the target constraints. | Qualify `br_efpga` independently and record its outline. |
| eTPU | No standalone physical result is recorded for the single-client target. | Route the single-client block and check timing, power, antenna, DRC and LVS. |
| I/O corridor | No standalone corridor validation is recorded. | Audit the Tiny Tapeout pin map and verify access, routing and PDN clearances along the perimeter. |

`DRT-0349` remains unresolved. It is temporarily accepted for investigation; suppressing the message is not a fix for the enclosure rule. Stop on power-grid violations.

## Full-chip qualification

1. Integrate the component interfaces and audit the pin multiplexing. Check the single SRAM macro declaration, placement, views and supply pin connections in the resolved configuration.
2. Verify actual footprints, halos, pin access and the perimeter corridor. Check PDN connectivity before going beyond placement. Record utilization before and after CTS and legalize the result.
3. Route the complete chip flat, retaining the SRAM macro. Require clean setup/hold, antenna, routing and signoff DRC, and LVS reports.
4. Run Tiny Tapeout precheck on the resulting streamout. Record the source revision, tool and PDK pins, resolved config, run directory and reports alongside any pass claim.

No routed full-chip result or precheck pass is recorded for this target. See [development](development.md#tiny-tapeout-flow) for how to run the flow.

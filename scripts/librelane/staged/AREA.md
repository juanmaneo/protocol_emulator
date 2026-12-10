# Area and SRAM findings

Measured locally on 2026-12-10; these are component/diagnostic measurements, not signoff for the
production brick. The fixed die remains 1724.16 × 710.64 µm. No production RTL, SRAM size,
cache capacity, accumulator width or eFPGA LUT count was reduced for these experiments.

## Bridge: distinguish cells from the outline

`target/librelane/runs/br_bridge_B7/final/metrics.json` and its final DEF/LEF record:

| Quantity | Measured area (µm²) |
| --- | ---: |
| Die: 290 × 401.4 | 116,406 |
| Standard cells after routing | 78,192 |
| SRAM macro | 15,240.4 |
| Combined standard cells and SRAM | 93,432 |

Die area minus cell/macro area is not a separate routing-area requirement: metal can run above
cells. Margins, filler/decap and whitespace also occupy the outline. The current outline is a
starting point for aspect-ratio, SRAM-location, pin-access and PDN experiments, not a proven minimum.

## eTPU: improve sizing before removing functionality

`target/librelane/runs/S_etpu_dual_1/final/metrics.json` and LEF report an outline of
448.01 × 466.73 µm (about 209,100 µm²), with 90,756 µm² non-fill standard cells and
47.85% core utilization. That run uses `FP_CORE_UTIL=40`; setting
`PL_TARGET_DENSITY_PCT=85` does not shrink its outline. Its slow setup WNS is −1.005 ns,
so it is not timing-clean despite reported zero DRC/LVS counts.

A next standalone experiment can increase `FP_CORE_UTIL` gradually, or choose absolute
rectangles, without changing the RTL. Such candidates require fresh placement, routing,
timing and signoff; neither the old nor staged area establishes their minimum footprint.
Two `etpu_port` engines are a significant part of the logic and cannot simply be omitted.

## Smaller SRAM: not available as a drop-in in this PDK

The installed `ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram` contains 30 macro LEFs.
`RM_IHPSG13_1P_64x16_c2` is the smallest shipped footprint: **236.8 × 64.36 µm**.
There is no shipped 32×16 view. The narrower 256×8 macro is physically larger
(236.8 × 74.10 µm). This describes the installed library, not every possible SRAM compiler.

Using only 32 addresses of the existing 64×16 macro saves **zero hard-macro area**.
A different compiled macro or a standard-cell memory would need separate measurement,
functional verification and timing analysis. Neither is an automatic area win.

Reducing capacity would also change the architecture's four × 64 = 256 SRAM words,
six-bit bridge/eTPU addressing, cache/snoop mapping, and upper-address/wraparound tests.
That is a separate architectural decision, not a floorplan-only fix.

## Current priority

[All four staged builds pass detailed placement](RESULTS.md) with SRAM unchanged.
Next, turn the useful measured outlines into reusable macros with deliberate pin access,
implement the centred U/compass arrangement, then close top-level routing and timing.
Keep region legalization and helper-cell membership correct while doing so; the diagnostic
flow found actual legalizer/grouping and SRAM power-coverage issues, not proof of insufficient area.

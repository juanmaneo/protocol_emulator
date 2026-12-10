# Staged brick results — 2026-12-10, final runs through 21:30 UTC

**All four stages, including full, passed strict detailed placement and the
reported PDN checks.** This establishes legal placement for the provisional
capacity-only plan, **not routed success, timing closure, DRC/LVS, or signoff**.
This report verifies the final runs under the current strict runner and expanded
input manifests; no new flows, code edits, or receipt rewrites were performed.

## Latest completed runs

Roots: `target/tmp/staged-run/runs/<stage>/<run-id>/`. Every linked receipt has
`status=succeeded`, `rc=docker_rc=0`, `placement_successful=true`, no timeout,
and endpoint `34 OpenROAD.DetailedPlacement` (1200 s limit).

| Stage | Fixed run ID / receipt | Bridge/eTPU masks | Elapsed (s) |
| --- | --- | --- | ---: |
| CPU | [20261210T212314.832981Z-2d829fe51f](../../../target/tmp/staged-run/runs/cpu/20261210T212314.832981Z-2d829fe51f/receipt.json) | 0/0 | 72.695 |
| Bridge | [20261210T212428.140611Z-a99cdf2cb5](../../../target/tmp/staged-run/runs/bridge/20261210T212428.140611Z-a99cdf2cb5/receipt.json) | 4/0 | 98.421 |
| eTPU | [20261210T212607.308098Z-78d0febea1](../../../target/tmp/staged-run/runs/etpu/20261210T212607.308098Z-78d0febea1/receipt.json) | 4/2 | 115.338 |
| Full | [20261210T212803.549368Z-8dd8611953](../../../target/tmp/staged-run/runs/full/20261210T212803.549368Z-8dd8611953/receipt.json) | 15/15 | 162.783 |

### Measured final placement

All values below come from each run's
`flow/34-openroad-detailedplacement/state_out.json`, **including full**.
Areas are µm², rounded as emitted; component sums can differ by rounding.

| Stage | Instance area | Standard-cell area | SRAM macro area | Instances / SRAMs |
| --- | ---: | ---: | ---: | ---: |
| CPU | 248876 | 248876 | 0 | 15712 / 0 |
| Bridge | 321275 | 306035 | 15240.4 | 19450 / 1 |
| eTPU | 373840 | 358600 | 15240.4 | 23561 / 1 |
| Full | **769612** | **708650** | **60961.8** | **48431 / 4** |

Every final state reports `design__violations=0` after the built-in placement
check, and `design__power_grid_violation__count=0`, including both
`__net:VPWR=0` and `__net:VGND=0`. Separate overlap/padding counts were not emitted.
The runner requires both aggregate counters as finite numeric zeros in the
completed detailed-placement state, plus rc=0; additional reported violations
also reject success. Global placement alone cannot unlock a stage.
PDN warnings still occur, including `PDN-0195`/`PDN-0110` in full: **zero reported
violations does not mean warning-free PDN or IR-drop/connectivity signoff**.

## Fixes and region evidence

- **Legalization:** resizer tie clones and inserted buffers lacked physical group
  membership inside exclusive fences. `floorplan.tcl::staged::repair_membership`
  now assigns only ungrouped PDK tie/buffer helpers by hierarchy, or their existing
  physical region, before diamond detailed placement. It does not discard logic,
  relax the placement checker, or absorb arbitrary standard cells. The full repair
  log records helper reassignment to all nine groups; final detailed placement
  needs no further assignments (`STAGED_FENCE_REPAIR assigned=`).
- **PDN:** full-stage `PDN_HPITCH=20` µm replaces the failing 50 µm setting,
  providing VPWR landings for upper-row SRAM `VDDARRAY!` bands. Incremental-stage
  PDN settings are unchanged. Full now completes with zero reported grid violations.

Full's `flow/34-openroad-detailedplacement/openroad-detailedplacement.log` emits
these `STAGED_REPAIRED_REGION` measurements immediately before legalization.
Ranges cover individual regions, not combined areas; utilization limit is 0.85.

| Full regions | Cell area (µm²) | Actual cut-row area (µm²) | Utilization |
| --- | ---: | ---: | ---: |
| cpu | 247288.205 | 356689.267 | 0.6933 |
| bridge_w/n/e/s | 55293.840–55511.568 | 67967.424–68939.942 | 0.8021–0.8167 |
| etpu_nw/ne/se/sw | 59456.074–59630.256 | 95201.568–95256.000 | 0.6245–0.6264 |

### What this does not prove

- These are logical standard-cell FENCE/EXCLUSIVE regions, **not reusable hardened
  CPU/bridge/eTPU macros or a faithful “add one rotated macro” demonstration**.
  Stages are fresh synthesis/placement runs, not preservation of a previous CPU
  placement. Area differences are not isolated component-area measurements.
- Full is **capacity-only, non-compass packing**: West moves from
  `(50,154)–(340,555.4)` to `(8.64,144)–(451.2,351.54)` µm; North is above it on
  the left, with East/South on the right. It is not faithful incremental geometry.
- CPU/cache remains the rectangle `(462.08,130.32)–(1262.08,580.32)` µm, not a
  U-shaped CPU proof. Only real SRAM macros are fixed `R0`; no macro rotation is
  demonstrated. `RM_IHPSG13_1P_64x16_c2` stays **64×16 unchanged**, four in full.
- No CTS, routing, extracted timing, DRC, LVS, or XOR completion is established.
  Diagnostic control/equivalence qualifications remain in [README.md](README.md).

Setup timing remains failing. These are **step-31 pre-repair/pre-CTS nominal**
`timing__setup__ws` / `timing__setup__tns`, not post-route or worst-corner claims:

| Stage | Setup WS / TNS (ns) | Nominal `max.rpt` endpoint |
| --- | ---: | --- |
| CPU | -12.2686 / -222.229 | `pc[0]` |
| Bridge | -14.1123 / -1024.91 | `pc[0]` |
| eTPU | -14.4703 / -1687.1 | `pc[0]` |
| Full | -26.4132 / -7678.16 | `pc[0]` |

Evidence: `flow/31-openroad-stamidpnr/{state_out.json,max.rpt}`; clock period 10.4 ns.

## Reproduction and provenance

From the repository root, with the pinned image and PDK already installed:

```sh
python3 -B scripts/librelane/staged/configure.py all --pdk-root target/pdk
python3 -B scripts/librelane/staged/run.py --stage cpu --to OpenROAD.DetailedPlacement --timeout 1200 --dry-run
# Run separately, only with coordinator readiness confirmation; inspect each receipt.
python3 -B scripts/librelane/staged/run.py --stage cpu --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage bridge --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage etpu --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage full --to OpenROAD.DetailedPlacement --timeout 1200 --confirm-ready
python3 -B scripts/librelane/staged/run.py --stage full --status
```

Generation refuses differing overwrites; runs receive unique preserved IDs.
`StagedClassic` must be used through the wrapper, not plain `librelane` without
its custom hooks. Receipts preserve exact Docker argv, resource limits, input
hashes and prior-stage links. Caps remain four cores/threads, 4 GiB disk minimum,
4 GiB memory headroom and ≤1200 s flow timeout plus bounded cleanup.

- Image: `ghcr.io/librelane/librelane@sha256:84a34324e875d3ded7d0009a0e60b81fc50cf1bfa471b37aee256f47fac530aa` (`3.1.0.dev8`).
- PDK: `ihp-sg13cmos5l`, `sg13cmos5l_stdcell`, resolved version `e73adb4045731ddec21634146d536380057f6a26`.
- **All recorded input hashes match current files**, including the strict runner
  and expanded manifests: CPU 710 inputs; bridge/eTPU/full 717 each. These cover
  configured RTL/SDC/macro inputs and installed PDK library/technology trees.
  The final rerun chain is complete; this documentation edit invalidates no inputs.

Current script/source SHA-256, matching the final runs (test hash also verified):

```text
63139961219601d9e1291cdf30c41b721cafc109bc7acb0e071fec3acf173235  run.py
57cf6d090a70fcb13dbb2138eb0169e19f4624de61250e31b40ee5a3248d7288  run_test.py
c689ca7d1942db9a11571caa671b9a5b70147d1bda3728093fc8a9f12fb452d3  configure.py
5a2b8482981711d1d064e8f915032708b305c2f604668aa08380c29ab3c26663  floorplan.tcl
```

Frozen receipt SHA-256; config SHA-256 is recorded inside each receipt:

```text
cpu     8a9e68d76be15d75e86af4014961b5e1e4b1ff5374fb1ebb8de67e868d170803
bridge  1f5921377249578c1a92a7994eacd8d450d33ad5e400a745d9f56bb8a2b97f81
etpu    45b1a0bab6060cecde2e55ef45bd935321cc998e54e06f82d507eafaa6c9fbdb
full    1e660cfab658fb5bf90e69e292087a890c557e8654d2be4c0361d1263c3f5ddf
```

Historical contrast only: full `20261210T204440.274197Z-d13a9870dc` failed step 32
with `DPL-0036` and 34 VPWR violations (receipt SHA-256
`c0c270521e9422513e9a59f69a9bf587138851b148d531837bce41b68595af8e`).
The complete successful full run above supersedes that failure and `plan.json`'s
older “targeted fixes only / complete flow unvalidated” narrative; the plan file
was intentionally left untouched.

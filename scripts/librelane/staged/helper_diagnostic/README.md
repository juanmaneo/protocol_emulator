# Timing-helper origin / ownership diagnostic

**Not a production OpenROAD patch or accepted physical stage.** Nothing in this
directory changes `physical_config.py`, the production tool pin, RTL, SDC, die,
capacity, displacement or power guards. See [../RESULTS.md](../RESULTS.md) for
measured outcomes and unresolved blockers. The retained generalized replay
passes geometric/raw-origin displacement and fresh power checks, but is
**rejected** by setup timing and three SRAM slew violations. Accepted CTS
remains the latest accepted stage.

`hold-fence-origin.patch` applies to retained OpenROAD commit
`c4d317e4fa2398b9880920a1411c20258a2175a9`. It changes the proposed **creation
location** inside hold repair, before the existing journaled insertion. It never
moves a pre-existing cell. It handles only direct placed non-buffer functional
loads (including functional inverters) in one exclusive rectangular group, on a
signal net with one unambiguous driver and no top-level terminal. The entire load
bounding box must be inside the fence. The chosen origin is clamped to the
fence/core intersection with room for the new master. Unsupported topology,
transparent chains, absent/soft/multiple rectangles, missing placement, invalid
net direction and infeasible geometry retain the original midpoint. Existing
slew/setup rollback, parasitic updates and resizing remain intact. This is a
conservative partial correction, not an arbitrary-topology region solver.

`helper-policy.tcl` is an explicit diagnostic opt-in after setup repair. It
classifies only hierarchy-unowned ordinary buffers **new since accepted CTS**.
The complete upstream/downstream transparent graph and three Liberty views must
prove one identical non-shared source/destination owner. Frozen ordinary buffers
and hierarchy-owned cells are not reassigned; ambiguity fails before group
changes. Connectivity traversal does not grant permission to move old helpers.

`replay.tcl` runs the retained production post-CTS repair calls from accepted CTS,
with observers. No named-receiver insertion or cell relocation is performed.
After setup it installs the new-only policy and records origins and proofs. At
the production pre-DPL boundary it checks pre-existing locations, freezes the
raw origins, and substitutes **diagnostic default negotiation** for production
**diamond**. The additional negotiation initialization patch remains necessary
for this experiment. It compares every resulting cell against that same raw
input with **500 µm x / 100 µm y**, then runs placement, ownership, outline,
**85% capacity**, supply/PSM and fresh all-scene setup/hold/electrical checks.
A legal placement alone cannot pass the diagnostic's timing gates or qualify
production routing/signoff.

## Tests and reproduction

All outputs belong below repository `target/`. The retained evidence root is
`target/physical-audit/helper-rootcause-m-s/`; build recipes, dependency comparison,
patch/source hashes, exact launch arguments and container state belong there.
No temporary data should be written beside these scripts.

Static ownership test (real assignment/repair API, fake OpenDB/Liberty boundary):

```sh
tclsh scripts/librelane/staged/helper_diagnostic/check-policy.tcl \
  target/physical-audit/legalize-m-n/step24/plan.tcl
```

`check-hold-origin.tcl` exercises the public `repair_timing -hold` command using
the pinned upstream `repair_hold1.def` and Nangate45 views. Each of `exclusive`,
`absent`, `inclusive`, `multibox`, and `outside` runs in a fresh OpenROAD process;
set Tcl `argv` to that one case and `RSZ_TEST_ROOT` to the retained `rsz/test`
directory. DBU conversion is explicit: the fixture DEF and LEF use different
unit scales. These synthetic tests are **not IHP placement/timing evidence**.
`launch-fixture.tcl <store-path> <case> <unique-result-name>` launches one case
against either the retained q4 baseline or this patched diagnostic binary.
Create the result directory below the evidence root first. Each job is detached,
offline, limited to 2 CPUs / 4 GiB, and has no container timeout; its exact argv
and container ID are retained beside the log. Poll container state separately.

Launch a physical replay only after a successful build and tests, with the
actual resulting store path, a frozen copy of this directory at the evidence
root's `owned-v4/`, and a new existing result directory. `launch-replay.tcl` refuses
an absent binary or reused launch file. It launches Docker detached, offline,
with 4 CPUs / 8 GiB and no timeout inside the container; poll separately. The
retained `build-launch.json` uses 4 CPUs / 12 GiB and likewise has no container
timeout. Keep failed launches and rejected candidates separate; do not relabel
the binary's reported upstream version as an unmodified production build.

## Patch representation only

The repository patch's second C++ hunk omits three leading context lines,
including a single-space blank-context marker, and uses
`@@ -694,3 +696,109 @@`. No applied source line or behavior changes. Against
pinned source `c4d317e4fa2398b9880920a1411c20258a2175a9`, both original and
re-expressed patches pass `git apply --check`; applying them separately produces
byte-identical `RepairHold.cc` and `RepairHold.hh`.

The frozen `owned-v4/hold-fence-origin.patch` remains unchanged at SHA-256
`1d4c60ed83ab7def3f4d27808a77fa3e474965e8d9eb691acedf486b4ac49a04`.
The re-expressed repository patch has SHA-256
`94001bae0a1d5a235823fad22d06fe23cd85df0c33d23385e0d3294238e6ebea`.
Original patch copies, pinned inputs, both applied outputs and exact command/
hash evidence are retained under
`target/physical-audit/helper-patch-representation-20261215/`, principally
`equivalence.json`. Historical build/replay receipts continue to identify the
original frozen patch; this representation change is not a new tool build or
physical acceptance.

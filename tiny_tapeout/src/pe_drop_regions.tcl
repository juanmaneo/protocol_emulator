# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# PAD_CFG of the OpenROAD.PadRing step that config.json inserts after global
# placement. The wrapper has no pads; this step only drops the eFPGA and eTPU
# fences once global placement has put each block on its side of the die.
# CTS, hold and resizer buffers are not group members, so fences kept through
# legalization pushed them outside the eTPU edge, where eTPU-internal nets
# crossed the edge twice and overflowed Metal3 during global routing.
# Detailed placement only moves cells within the displacement limits, so the
# blocks stay where the fences put them.
set block [ord::get_db_block]
set dropped 0
foreach region [$block getRegions] {
    set name [$region getName]
    if {$name ni {efpga etpu}} { error "pe_drop_regions: unexpected region $name" }
    foreach group [$region getGroups] { odb::dbGroup_destroy $group }
    odb::dbRegion_destroy $region
    incr dropped
    puts "\[INFO\] Dropped placement region $name after global placement"
}
if {$dropped != 2} { error "pe_drop_regions: expected the efpga and etpu regions, found $dropped" }

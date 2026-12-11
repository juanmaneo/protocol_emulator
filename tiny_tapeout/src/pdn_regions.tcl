# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# PDN configuration with block placement regions. LibreLane sources PDN_CFG only in
# GeneratePDN, which writes the database that global placement reads. This file builds the
# default grid, then gives the 32-bit CPU of the brick a region centred on the core. Global and
# detailed placement keep the members of a region inside it, so the CPU is placed as one
# rectangle. Cells that the resizer and CTS add later are not members and go wherever timing
# needs them. The instance names come from SYNTH_HIERARCHY_MODE keep.
source $::env(SCRIPTS_DIR)/openroad/common/pdn_cfg.tcl

namespace eval pe_regions {
    # Member cell area over region area. Low enough to leave room for the buffers that come later.
    variable utilization 0.6
    # Width over height of the CPU region.
    variable aspect 2.0

    # Instances and cell area (um^2) of each block, keyed by region name.
    proc members {} {
        set block [ord::get_db_block]
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set insts [dict create]
        set area [dict create]
        foreach inst [$block getInsts] {
            set name [$inst getName]
            if {![regexp {^brick/cpu/} $name]} {
                continue
            }
            set group cpu
            set master [$inst getMaster]
            dict lappend insts $group $inst
            set a [expr {double([$master getWidth]) * [$master getHeight] / $dbu / $dbu}]
            if {[dict exists $area $group]} {
                set a [expr {$a + [dict get $area $group]}]
            }
            dict set area $group $a
        }
        return [list $insts $area]
    }

    # Creates a region snapped to the site grid and a group holding its instances.
    proc fence {insts name x0 y0 x1 y1} {
        set block [ord::get_db_block]
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set site [[lindex [$block getRows] 0] getSite]
        set sw [$site getWidth]
        set sh [$site getHeight]
        set box [list]
        foreach v [list $x0 $y0 $x1 $y1] pitch [list $sw $sh $sw $sh] {
            lappend box [expr {round($v * $dbu / $pitch) * $pitch}]
        }
        set region [odb::dbRegion_create $block $name]
        odb::dbBox_create $region {*}$box
        set group [odb::dbGroup_create $region $name]
        foreach inst [dict get $insts $name] {
            $group addInst $inst
        }
        puts [format {[INFO] Region %s (%.2f %.2f %.2f %.2f) um: %d instances} $name \
            {*}[lmap v $box {expr {double($v) / $dbu}}] [llength [dict get $insts $name]]]
    }

    proc create {} {
        variable utilization; variable aspect
        lassign [members] insts area
        if {![dict exists $insts cpu]} {
            puts "\[WARNING\] Brick CPU instances not found, no placement region created."
            return
        }
        set block [ord::get_db_block]
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set core [$block getCoreArea]
        set cx [expr {([$core xMin] + [$core xMax]) / 2.0 / $dbu}]
        set cy [expr {([$core yMin] + [$core yMax]) / 2.0 / $dbu}]
        set core_w [expr {double([$core dx]) / $dbu}]
        set core_h [expr {double([$core dy]) / $dbu}]
        set a [expr {[dict get $area cpu] / $utilization}]
        set w [expr {sqrt($a * $aspect)}]
        set h [expr {$a / $w}]
        if {$w > $core_w * 0.95 || $h > $core_h * 0.95} {
            puts "\[WARNING\] CPU region of $w x $h um does not fit the core, no region created."
            return
        }
        fence $insts cpu [expr {$cx - $w / 2.0}] [expr {$cy - $h / 2.0}] \
            [expr {$cx + $w / 2.0}] [expr {$cy + $h / 2.0}]
    }
}

pe_regions::create

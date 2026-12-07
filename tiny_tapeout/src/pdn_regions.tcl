# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# PDN configuration with block placement regions. LibreLane sources PDN_CFG only in
# GeneratePDN, which writes the database that global placement reads. This file builds the
# default grid, then gives each logical block a region, side by side and centred on the core:
# the ALU slices, the register file with control, and the instruction memory banks. Global and
# detailed placement keep the members of a region inside it, so each block is placed as one
# recognisable rectangle. Cells that the resizer and CTS add later are not members and go
# wherever timing needs them. The instance names come from SYNTH_HIERARCHY_MODE keep.
source $::env(SCRIPTS_DIR)/openroad/common/pdn_cfg.tcl

namespace eval pe_regions {
    # Cell area over region area. Low enough to leave room for the buffers that come later.
    variable utilization 0.33
    # Space between the memory banks, and between blocks, in um.
    variable gap 20.0
    variable block_gap 40.0

    # Instances and cell area (um^2) of each block, keyed by region name.
    proc members {} {
        set block [ord::get_db_block]
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set insts [dict create]
        set area [dict create]
        foreach inst [$block getInsts] {
            set name [$inst getName]
            if {[regexp {^core/u_imem/g_bank\\?\[(\d+)\\?\]\.storage/} $name -> b]} {
                set group imem_bank$b
            } elseif {[regexp {^core/g_slice\\?\[(\d+)\\?\]\.u_alu/} $name -> k]} {
                set group alu_slice$k
            } elseif {[regexp {^core/[^/]+$} $name]} {
                set group rf_ctrl
            } else {
                continue
            }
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

    proc count {insts prefix} {
        set n 0
        while {[dict exists $insts $prefix$n]} { incr n }
        return $n
    }

    proc largest {area prefix n} {
        set a 0.0
        for {set i 0} {$i < $n} {incr i} {
            set a [expr {max($a, [dict get $area $prefix$i])}]
        }
        return $a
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
        variable utilization; variable gap; variable block_gap
        lassign [members] insts area
        set block [ord::get_db_block]
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set core [$block getCoreArea]
        set cx [expr {([$core xMin] + [$core xMax]) / 2.0 / $dbu}]
        set cy [expr {([$core yMin] + [$core yMax]) / 2.0 / $dbu}]
        set core_w [expr {double([$core dx]) / $dbu}]
        set core_h [expr {double([$core dy]) / $dbu}]
        set slices [count $insts alu_slice]
        set banks [count $insts imem_bank]
        if {$slices == 0 || $banks == 0 || ![dict exists $insts rf_ctrl]} {
            puts "\[WARNING\] Block instances not found, no placement regions created."
            return
        }

        # Banks are near-square tiles in two rows. The register file region is as tall as the
        # banks, and the ALU slices are square tiles stacked beside it.
        set rows [expr {$banks > 1 ? 2 : 1}]
        set cols [expr {($banks + $rows - 1) / $rows}]
        set bank_a [expr {[largest $area imem_bank $banks] / $utilization}]
        set bank_w [expr {sqrt($bank_a * 1.1)}]
        set bank_h [expr {$bank_a / $bank_w}]
        set alu_w [expr {sqrt([largest $area alu_slice $slices] / $utilization)}]
        set alu_h $alu_w
        set height [expr {max($rows * $bank_h + ($rows - 1) * $gap, \
            $slices * $alu_h + ($slices - 1) * $gap)}]
        set rf_w [expr {[dict get $area rf_ctrl] / $utilization / $height}]
        set imem_w [expr {$cols * $bank_w + ($cols - 1) * $gap}]
        set width [expr {$alu_w + $block_gap + $rf_w + $block_gap + $imem_w}]
        if {$width > $core_w * 0.95 || $height > $core_h * 0.95} {
            puts "\[WARNING\] Blocks of $width x $height um do not fit the core, no placement regions created."
            return
        }
        set x [expr {$cx - $width / 2.0}]
        set y0 [expr {$cy - $height / 2.0}]

        # Left to right, nearest the pins first: ALU slices, register file with control, banks.
        set stack [expr {$slices * $alu_h + ($slices - 1) * $gap}]
        for {set k 0} {$k < $slices} {incr k} {
            set y [expr {$cy + $stack / 2.0 - ($k + 1) * $alu_h - $k * $gap}]
            fence $insts alu_slice$k $x $y [expr {$x + $alu_w}] [expr {$y + $alu_h}]
        }
        set x [expr {$x + $alu_w + $block_gap}]
        fence $insts rf_ctrl $x $y0 [expr {$x + $rf_w}] [expr {$y0 + $height}]
        set x [expr {$x + $rf_w + $block_gap}]
        for {set b 0} {$b < $banks} {incr b} {
            set bx [expr {$x + ($b % $cols) * ($bank_w + $gap)}]
            set by [expr {$y0 + ($rows - 1 - $b / $cols) * ($bank_h + $gap)}]
            fence $insts imem_bank$b $bx $by [expr {$bx + $bank_w}] [expr {$by + $bank_h}]
        }
    }
}

pe_regions::create

# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Public inventory/region procedures shared by PDN_CFG and pre-floorplan audit.
# This is only the legacy CPU fence, not the staged U/repair/capacity flow.
namespace eval pe_regions {
    variable utilization 0.6
    variable aspect 2.0

    # Deferred flatten retains literal dotted hierarchy, including brick.
    # Fail closed if the macro or CPU selector stops matching the real netlist.
    proc members {} {
        set block [ord::get_db_block]
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set insts [dict create]
        set area [dict create]
        set macros 0
        foreach inst [$block getInsts] {
            set name [$inst getName]
            set master [$inst getMaster]
            if {[$master isBlock] || $name eq "brick.data_sram.u_macro"} {
                if {$name ne "brick.data_sram.u_macro" ||
                    [$master getName] ne "RM_IHPSG13_1P_64x16_c2" || ![$master isBlock]} {
                    error "pe_regions: unexpected macro $name ([$master getName])"
                }
                incr macros
                continue
            }
            if {![regexp {^brick[.]cpu[.]} $name]} { continue }
            set group cpu
            dict lappend insts $group $inst
            set a [expr {double([$master getWidth]) * [$master getHeight] / $dbu / $dbu}]
            if {[dict exists $area $group]} { set a [expr {$a + [dict get $area $group]}] }
            dict set area $group $a
        }
        if {$macros != 1} { error "pe_regions: expected exactly one brick.data_sram.u_macro, found $macros" }
        if {![dict exists $insts cpu]} { error "pe_regions: no dotted brick.cpu. instances" }
        return [list $insts $area]
    }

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
        foreach inst [dict get $insts $name] { $group addInst $inst }
        puts [format {[INFO] Region %s (%.2f %.2f %.2f %.2f) um: %d instances} $name \
            {*}[lmap v $box {expr {double($v) / $dbu}}] [llength [dict get $insts $name]]]
    }

    proc create {} {
        variable utilization; variable aspect
        lassign [members] insts area
        set block [ord::get_db_block]
        if {[llength [$block getRows]] == 0} { error "pe_regions: no placement rows" }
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
            error "pe_regions: CPU region of $w x $h um does not fit the core"
        }
        fence $insts cpu [expr {$cx - $w / 2.0}] [expr {$cy - $h / 2.0}] \
            [expr {$cx + $w / 2.0}] [expr {$cy + $h / 2.0}]
    }
}

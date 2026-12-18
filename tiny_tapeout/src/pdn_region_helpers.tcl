# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Public inventory/region procedures shared by PDN_CFG and pre-floorplan audit.
# The eFPGA is fenced to the west and the eTPU to the east, at the staged plan's
# rectangles. The CPU is not fenced: CTS and resizer helpers lose group
# membership and cannot enter a fence, so a CPU fence packed them in a
# congested ring at its edge, which detailed routing could not clear.
# For the same reason pe_drop_regions.tcl removes both fences after global
# placement, so the fences only steer global placement.
namespace eval pe_regions {
    variable limit 0.85
    variable rects [dict create efpga {30 390 400 670} etpu {1310 40 1694 670}]
    variable patterns [dict create \
        efpga {^brick[.](fabric|efpga_memory)[.]} \
        etpu {^brick[.]accelerator[.]}]

    # Deferred flatten retains literal dotted hierarchy, including brick.
    # Fail closed if the macro or a block selector stops matching the real netlist.
    proc members {} {
        variable patterns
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
            set group ""
            dict for {key pattern} $patterns {
                if {[regexp $pattern $name]} { set group $key }
            }
            if {$group eq ""} { continue }
            dict lappend insts $group $inst
            set a [expr {double([$master getWidth]) * [$master getHeight] / $dbu / $dbu}]
            if {[dict exists $area $group]} { set a [expr {$a + [dict get $area $group]}] }
            dict set area $group $a
        }
        if {$macros != 1} { error "pe_regions: expected exactly one brick.data_sram.u_macro, found $macros" }
        dict for {key pattern} $patterns {
            if {![dict exists $insts $key]} { error "pe_regions: no $key instances match $pattern" }
        }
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
        variable limit; variable rects
        lassign [members] insts area
        set block [ord::get_db_block]
        if {[llength [$block getRows]] == 0} { error "pe_regions: no placement rows" }
        set dbu [[$block getTech] getDbUnitsPerMicron]
        set core [$block getCoreArea]
        set core_box [lmap v [list [$core xMin] [$core yMin] [$core xMax] [$core yMax]] {
            expr {double($v) / $dbu}
        }]
        lassign $core_box cx0 cy0 cx1 cy1
        # Check every region before creating any, so a failure leaves no partial fence.
        dict for {name rect} $rects {
            lassign $rect x0 y0 x1 y1
            if {$x0 < $cx0 || $y0 < $cy0 || $x1 > $cx1 || $y1 > $cy1} {
                error "pe_regions: $name region $rect is outside the core $core_box"
            }
            set used [expr {[dict get $area $name] / (($x1 - $x0) * ($y1 - $y0))}]
            if {$used > $limit} {
                error [format "pe_regions: %s region is %.1f%% full, above %.0f%%" \
                    $name [expr {$used * 100}] [expr {$limit * 100}]]
            }
        }
        dict for {name rect} $rects { fence $insts $name {*}$rect }
    }
}

# SPDX-License-Identifier: Apache-2.0
# Sourced AFTER LibreLane's built-in OpenROAD floorplan, before final write_views.
# regions.tcl supplies stage-specific masks/boxes. These are standard-cell FENCE
# regions for the LEGACY four-bridge capacity experiment, not macro outlines.
# Current one-SRAM/U constraints live in physical.tcl; never qualify the current
# architecture from a successful call to staged::apply.
namespace eval staged {
    proc normalized {name} {
        return [string map [list \\ "" . /] $name]
    }

    proc belongs {name prefixes} {
        set name [normalized $name]
        foreach prefix $prefixes {
            set prefix [normalized $prefix]
            if {[string first "${prefix}/" $name] == 0} { return 1 }
        }
        return 0
    }

    proc contained {outer inner} {
        lassign $outer ax ay bx by
        lassign $inner cx cy dx dy
        return [expr {$ax <= $cx && $ay <= $cy && $dx <= $bx && $dy <= $by}]
    }

    proc intersects {a b} {
        lassign $a ax ay bx by
        lassign $b cx cy dx dy
        return [expr {$ax < $dx && $cx < $bx && $ay < $dy && $cy < $by}]
    }

    proc rect_list {rect} {
        return [list [$rect xMin] [$rect yMin] [$rect xMax] [$rect yMax]]
    }

    # Count complete row sites only, and conservatively remove SRAM-overlapped
    # sites. The same calculation applies to loaded real DBs and tiny test DBs.
    proc row_area {block box obstacles} {
        lassign $box x0 y0 x1 y1
        set area 0.0
        foreach row [$block getRows] {
            set rb [rect_list [$row getBBox]]
            lassign $rb rx0 ry0 rx1 ry1
            if {$ry0 < $y0 || $ry1 > $y1} { continue }
            set sw [[$row getSite] getWidth]
            set sh [[$row getSite] getHeight]
            set lo [expr {max(0, int(ceil(double($x0-$rx0)/$sw)))}]
            set hi [expr {min([$row getSiteCount], int(floor(double($x1-$rx0)/$sw)))}]
            set sites [expr {max(0, $hi-$lo)}]
            foreach obstacle $obstacles {
                if {![intersects $rb $obstacle]} { continue }
                lassign $obstacle ox0 oy0 ox1 oy1
                set ol [expr {max($lo, int(floor(double($ox0-$rx0)/$sw)))}]
                set oh [expr {min($hi, int(ceil(double($ox1-$rx0)/$sw)))}]
                incr sites [expr {-max(0, $oh-$ol)}]
            }
            set area [expr {$area + max(0,$sites)*double($sw)*$sh}]
        }
        return $area
    }

    proc repair_membership {} {
        set block [ord::get_db_block]
        set dbu [$block getDbUnitsPerMicron]
        set groups {}
        foreach spec $::staged_regions {
            lassign $spec name rect prefixes
            set group [$block findGroup staged_$name]
            if {$group eq "NULL"} { error "staged: missing repair fence $name" }
            dict set groups $name $group
        }
        set added {}
        foreach inst [$block getInsts] {
            if {[$inst getGroup] ne "NULL"} { continue }
            set master [$inst getMaster]
            # Resizer clones ties and inserts top-level buffers without copying
            # physical groups. Never use this rule to absorb arbitrary logic.
            if {[$master isBlock] || ![regexp {^sg13cmos5l_(tiehi|tielo|buf_[0-9]+)$} [$master getName]]} {
                continue
            }
            set owner ""
            foreach spec $::staged_regions {
                lassign $spec name rect prefixes
                if {[belongs [$inst getName] $prefixes]} { set owner $name; break }
            }
            if {$owner eq ""} {
                # Generated fanout/input/output buffers have no RTL prefix;
                # retain their existing physical region instead of exiling
                # them to narrow space outside every exclusive fence.
                set box [$inst getBBox]
                set x [expr {([$box xMin]+[$box xMax])/2.0}]
                set y [expr {([$box yMin]+[$box yMax])/2.0}]
                dict for {name group} $groups {
                    foreach boundary [[$group getRegion] getBoundaries] {
                        if {[$boundary xMin] <= $x && $x < [$boundary xMax] && [$boundary yMin] <= $y && $y < [$boundary yMax]} {
                            set owner $name
                            break
                        }
                    }
                    if {$owner ne ""} { break }
                }
            }
            if {$owner ne ""} {
                [dict get $groups $owner] addInst $inst
                dict incr added $owner
            }
        }
        puts "STAGED_FENCE_REPAIR assigned=$added"
        foreach spec $::staged_regions {
            lassign $spec name rect prefixes
            set box {}
            foreach coordinate $rect { lappend box [expr {int(round($coordinate*$dbu))}] }
            set available [row_area $block $box {}]
            set area 0.0
            foreach inst [[dict get $groups $name] getInsts] {
                set master [$inst getMaster]
                set area [expr {$area + double([$master getWidth])*[$master getHeight]}]
            }
            if {$available <= 0} { error "staged: no cut-row capacity for $name" }
            set utilization [expr {$area/$available}]
            puts [format "STAGED_REPAIRED_REGION %s area_um2=%.3f cut_row_um2=%.3f utilization=%.4f" \
                $name [expr {$area/$dbu/$dbu}] [expr {$available/$dbu/$dbu}] $utilization]
            if {$utilization > $::staged_max_util} {
                error "staged: repaired $name row utilization $utilization exceeds $::staged_max_util"
            }
        }
    }

    proc apply {} {
        puts "STAGED_LEGACY_LAYOUT_ONLY: rectangular CPU, four-bridge diagnostic; not architecture qualification"
        set block [ord::get_db_block]
        set dbu [$block getDbUnitsPerMicron]
        set core [rect_list [$block getCoreArea]]
        if {[llength [$block getRows]] == 0} { error "staged: floorplan has no rows" }
        set boxes {}
        foreach spec $::staged_regions {
            lassign $spec name rect prefixes
            set box {}
            foreach coordinate $rect { lappend box [expr {int(round($coordinate*$dbu))}] }
            if {![contained $core $box]} { error "staged: $name outside actual row core" }
            dict for {other other_box} $boxes {
                if {[intersects $box $other_box]} { error "staged: $name overlaps $other" }
            }
            dict set boxes $name $box
        }
        # Fail closed on missing/renamed hierarchy, duplicate ownership, unknown
        # real macros, or accidentally retained masked-out blocks.
        set members {}
        set macros {}
        set total_srams 0
        foreach inst [$block getInsts] {
            set owner ""
            foreach spec $::staged_regions {
                lassign $spec name rect prefixes
                if {[belongs [$inst getName] $prefixes]} {
                    if {$owner ne ""} { error "staged: multiply-owned [$inst getName]" }
                    set owner $name
                }
            }
            if {$owner eq ""} {
                # Yosys also leaves constant drivers inside masked-out fabric
                # scopes. Exempt only the actual PDK tie masters, not names.
                set master [$inst getMaster]
                if {[$master isBlock]} {
                    error "staged: unowned hard macro [$inst getName] ([$master getName])"
                }
                if {[$master getName] in {sg13cmos5l_tielo sg13cmos5l_tiehi}} {
                    continue
                }
                set n [normalized [$inst getName]]
                if {[regexp {^(cpu|cache|fabric)/} $n]} {
                    error "staged: unmatched/disabled hierarchy [$inst getName]"
                }
                continue
            }
            set master [$inst getMaster]
            if {[$master isBlock]} {
                if {[$master getName] ne "RM_IHPSG13_1P_64x16_c2"} {
                    error "staged: unexpected hard macro [$master getName]; no CPU/eTPU macro assumptions allowed"
                }
                dict lappend macros $owner $inst
                incr total_srams
            } else {
                dict lappend members $owner $inst
            }
        }
        if {$total_srams != $::staged_expected_srams} {
            error "staged: expected $::staged_expected_srams real SRAM macros, found $total_srams"
        }
        set report {}
        foreach spec $::staged_regions {
            lassign $spec name rect prefixes
            set box [dict get $boxes $name]
            if {![dict exists $members $name]} { error "staged: no standard cells matched $name ($prefixes)" }
            set obstacles {}
            if {[dict exists $macros $name]} {
                if {[llength [dict get $macros $name]] != 1} { error "staged: expected one SRAM in $name" }
                foreach inst [dict get $macros $name] {
                    # Only a real SRAM receives a physical orientation and fixed
                    # status. Placement tracks are 3.36 um in the measured PDK.
                    lassign $box x0 y0 x1 y1
                    set pitch [expr {3.36*$dbu}]
                    set x [expr {int(ceil(($x0+10*$dbu)/$pitch)*$pitch)}]
                    set y [expr {int(ceil(($y0+10*$dbu)/$pitch)*$pitch)}]
                    $inst setOrient R0
                    $inst setLocation $x $y
                    $inst setPlacementStatus FIRM
                    set obstacle [rect_list [$inst getBBox]]
                    if {![contained $box $obstacle]} { error "staged: real SRAM does not fit $name" }
                    lappend obstacles $obstacle
                }
            }
            set cell_area 0.0
            foreach inst [dict get $members $name] {
                set master [$inst getMaster]
                set cell_area [expr {$cell_area + double([$master getWidth])*[$master getHeight]}]
            }
            set available [row_area $block $box $obstacles]
            if {$available <= 0} { error "staged: no usable row sites in $name" }
            set utilization [expr {$cell_area/$available}]
            puts [format "STAGED_REGION %s cells=%d area_um2=%.3f row_um2=%.3f utilization=%.4f" \
                $name [llength [dict get $members $name]] [expr {$cell_area/$dbu/$dbu}] \
                [expr {$available/$dbu/$dbu}] $utilization]
            if {$utilization > $::staged_max_util} {
                error "staged: $name measured row utilization $utilization exceeds $::staged_max_util; revise the provisional plan, do not discard logic"
            }
            if {[$block findRegion staged_$name] ne "NULL"} { error "staged: region already exists: $name" }
            set region [odb::dbRegion_create $block staged_$name]
            # OpenDB calls a DEF FENCE an EXCLUSIVE region in this version.
                        $region setRegionType EXCLUSIVE
            odb::dbBox_create $region {*}$box
            set group [odb::dbGroup_create $block staged_$name]
            $region addGroup $group
            foreach inst [dict get $members $name] { $group addInst $inst }
            lappend report [list $name [llength [dict get $members $name]] $utilization]
        }
        puts "STAGED_FLOORPLAN_OK stage=$::staged_stage regions=[llength $report] srams=$total_srams"
    }
}
if {![info exists ::staged_helpers_only] || !$::staged_helpers_only} {
    staged::apply
}

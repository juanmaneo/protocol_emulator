# SPDX-License-Identifier: Apache-2.0
# Opt-in real-site vacancies for CTS/hold ECOs. GPL needs matching shadow
# blockages; DPL inside fences needs actual missing sites. Release both before
# CTS insertion, without moving cells or changing any displacement reference.
namespace eval physical_eco {
    # Preserve the persisted prototype tag so accepted saved states are audited,
    # not silently reinitialized. The tag contains rows/obstacles, never origins.
    variable property eco_row_sites_bh
    proc rows {block} {
        set result {}
        foreach row [$block getRows] {
            dict set result [$row getName] [list [[$row getSite] getName] {*}[$row getOrigin] [$row getOrient] [$row getDirection] [$row getSiteCount] [$row getSpacing]]
        }
        return $result
    }
    proc same_rows {actual expected} {
        if {[dict size $actual] != [dict size $expected]} {error "reservation: row inventory changed"}
        dict for {name spec} $expected {
            if {![dict exists $actual $name] || [dict get $actual $name] ne $spec} {
                error "reservation: changed actual row $name"
            }
        }
    }
    proc make_row {block sites name spec} {
        lassign $spec site x y orient direction count spacing
        if {![dict exists $sites $site] || $count <= 0} {error "reservation: invalid saved real row"}
        odb::dbRow_create $block $name [dict get $sites $site] $x $y $orient $direction $count $spacing
    }
    # The only qualified policy withholds every fourth complete row (phase 1)
    # in shared/eFPGA. Other densities/regions require their own native evidence.
    # Missing/altered persistence, occupied vacancies and capacity overflow fail.
    proc sync {plan stage history} {
        variable property
        set block [ord::get_db_block]
        set tag [odb::dbStringProperty_find $block $property]
        set enabled [expr {[dict exists $plan eco_row_reservation] &&
            [dict get $plan eco_row_reservation] eq "1"}]
        if {[dict exists $plan eco_row_reservation] &&
            [dict get $plan eco_row_reservation] ni {0 1}} {
            error "reservation: eco_row_reservation must be 0 or 1"
        }
        if {!$enabled} {
            if {$tag ne "NULL"} {error "reservation: persisted vacancies require explicit opt-in"}
            return
        }
        if {[dict get $plan top] ne "tt_um_protocol_emulator"} {
            error "reservation: only the current TT wrapper is qualified"
        }
        set period 4
        set phase 1
        set before [physical::locations]
        set dbu [$block getDbUnitsPerMicron]
        set active [expr {$stage in {OpenROAD.GlobalPlacement OpenROAD.RepairDesignPostGPL OpenROAD.DetailedPlacement}}]
        set sites {}
        foreach row [$block getRows] {dict set sites [[$row getSite] getName] [$row getSite]}
        if {$tag eq "NULL"} {
            if {$stage eq "OpenROAD.GlobalPlacementSkipIO"} {return}
            if {$stage ne "OpenROAD.GlobalPlacement"} {error "reservation: missing persisted site vacancies"}
            set original [rows $block]
            set affected {}
            set pieces {}
            set vacancies {}
            foreach row [$block getRows] {
                lassign [$row getOrigin] rx ry
                set site [$row getSite]
                set sw [$site getWidth]
                set sh [$site getHeight]
                if {[$row getDirection] ne "HORIZONTAL" || [$row getSpacing] != $sw || $sw <= 0 || $sh <= 0} {
                    error "reservation: unsupported actual row lattice"
                }
                if {($ry/$sh)%$period != $phase} {continue}
                set intervals {}
                foreach region {efpga shared} {
                    lassign [physical::db_box [dict get $plan regions $region rect] $dbu] x0 y0 x1 y1
                    if {$ry < $y0 || $ry+$sh > $y1} {continue}
                    set lo [expr {max(0,int(ceil(double($x0-$rx)/$sw)))}]
                    set hi [expr {min([$row getSiteCount],int(floor(double($x1-$rx)/$sw)))}]
                    if {$hi > $lo} {lappend intervals [list $lo $hi]}
                }
                if {![llength $intervals]} {continue}
                set name [$row getName]
                dict set affected $name [dict get $original $name]
                set cursor 0
                set index 0
                foreach interval [lsort -integer -index 0 $intervals] {
                    lassign $interval lo hi
                    if {$lo < $cursor} {error "reservation: overlapping withheld row sites"}
                    if {$lo > $cursor} {
                        set piece ${name}_ECO_KEEP_$index
                        if {[dict exists $original $piece]} {error "reservation: existing row name collision"}
                        dict set pieces $piece [list [$site getName] [expr {$rx+$cursor*$sw}] $ry [$row getOrient] HORIZONTAL [expr {$lo-$cursor}] $sw]
                        incr index
                    }
                    set box [list [expr {$rx+$lo*$sw}] $ry [expr {$rx+$hi*$sw}] [expr {$ry+$sh}]]
                    if {[staged::intersects $box [physical::db_box [physical::halo $plan] $dbu]]} {
                        error "reservation: withholding SRAM pin-access sites"
                    }
                    foreach blockage [$block getBlockages] {
                        if {[staged::intersects $box [staged::rect_list [$blockage getBBox]]]} {
                            error "reservation: withheld sites overlap original physical blockage"
                        }
                    }
                    lappend vacancies $box
                    set cursor $hi
                }
                if {$cursor < [$row getSiteCount]} {
                    set piece ${name}_ECO_KEEP_$index
                    if {[dict exists $original $piece]} {error "reservation: existing row name collision"}
                    dict set pieces $piece [list [$site getName] [expr {$rx+$cursor*$sw}] $ry [$row getOrient] HORIZONTAL [expr {[$row getSiteCount]-$cursor}] $sw]
                }
            }
            if {![dict size $affected]} {error "reservation: no actual sites withheld"}
            foreach row [$block getRows] {
                if {[dict exists $affected [$row getName]]} {odb::dbRow_destroy $row}
            }
            dict for {name spec} $pieces {make_row $block $sites $name $spec}
            set static {}
            foreach b [$block getBlockages] {lappend static [staged::rect_list [$b getBBox]]}
            foreach box $vacancies {
                set b [odb::dbBlockage_create $block {*}$box]
                odb::dbStringProperty_create $b $property row_site_shadow
            }
            set data [dict create original $original affected $affected pieces $pieces vacancies $vacancies static_blockages $static active_rows [rows $block] released 0]
            set tag [odb::dbStringProperty_create $block $property $data]
        } else {
            set data [$tag getValue]
        }
        set shadows {}
        set shadow_boxes {}
        set observed_static {}
        foreach b [$block getBlockages] {
            set p [odb::dbStringProperty_find $b $property]
            if {$p eq "NULL"} {
                lappend observed_static [staged::rect_list [$b getBBox]]
            } else {
                if {[$p getValue] ne "row_site_shadow" || [$b isSoft] || [$b getMaxDensity] != 0} {
                    error "reservation: corrupted GPL shadow blockage"
                }
                lappend shadows $b
                lappend shadow_boxes [staged::rect_list [$b getBBox]]
            }
        }
        if {[lsort $observed_static] ne [lsort [dict get $data static_blockages]]} {
            error "reservation: changed original static blockages"
        }
        if {[dict get $data released]} {
            if {[llength $shadows]} {error "reservation: shadows remain after release"}
            if {$active} {error "reservation: cannot recreate released reservation after capture"}
            same_rows [rows $block] [dict get $data original]
            return
        }
        same_rows [rows $block] [dict get $data active_rows]
        if {[lsort $shadow_boxes] ne [lsort [dict get $data vacancies]]} {
            error "reservation: GPL shadows differ from real withheld sites"
        }
        if {!$active} {
            foreach box [dict get $data vacancies] {
                foreach inst [$block getInsts] {
                    if {[staged::intersects $box [staged::rect_list [$inst getBBox]]]} {
                        error "reservation: pre-release cell in withheld sites [$inst getName]"
                    }
                }
            }
            foreach row [$block getRows] {
                if {[dict exists $data pieces [$row getName]]} {odb::dbRow_destroy $row}
            }
            dict for {name spec} [dict get $data affected] {make_row $block $sites $name $spec}
            same_rows [rows $block] [dict get $data original]
            foreach b $shadows {odb::dbBlockage_destroy $b}
            dict set data released 1
            $tag setValue $data
            puts "ROW_SITES_RELEASED stage=$stage segments=[llength [dict get $data vacancies]] (exact original rows restored; no cell movement)"
        }
        foreach region {shared efpga} {
            set box [physical::db_box [dict get $plan regions $region rect] $dbu]
            set available [staged::row_area $block $box {}]
            set area 0
            foreach inst [[$block findGroup physical_$region] getInsts] {
                set master [$inst getMaster]
                incr area [expr {[$master getWidth]*[$master getHeight]}]
            }
            if {$available <= 0 || double($area)/$available > [dict get $plan max_region_utilization]} {error "reservation: overfull actual remaining row sites $region"}
            puts "ROW_SITES_BUDGET stage=$stage region=$region available_um2=[expr {$available/double($dbu)/$dbu}] actual_util=[expr {double($area)/$available}]"
        }
        physical::audit_unchanged $before
        set stream [open $history a]
        puts $stream [dict create stage $stage active $active data $data]
        close $stream
        puts "ROW_SITES_SYNC stage=$stage active=$active vacancies=[llength [dict get $data vacancies]] actual_rows=[llength [$block getRows]]"
    }
}

# SPDX-License-Identifier: Apache-2.0
# Native OpenDB geometry/lifecycle test. Supply real frozen inputs explicitly:
# plan.tcl physical.tcl input.odb history mode original-rows.tcl
# Creation mode is a geometry/negative test, not accepted placement evidence.
if {[llength $argv] != 6} {error "expected plan hook odb history mode original-rows"}
lassign $argv plan_file hook database history mode original_rows
source $plan_file
source $hook
source [file join [file dirname [info script]] eco_reservation.tcl]
read_db $database
set block [ord::get_db_block]
set before [physical::locations]
proc check {condition label} {
    if {![uplevel 1 [list expr $condition]]} {error "FAIL: $label"}
}
proc rejects {command pattern} {
    set code [catch {uplevel 1 $command} message]
    check {$code == 1 && [string match *$pattern* $message]} "expected $pattern, got $message"
}
set disabled $::physical_plan
dict unset disabled eco_row_reservation
dict set ::physical_plan eco_row_reservation 1
if {$mode eq "create"} {
    physical_eco::sync $disabled OpenROAD.GlobalPlacement $history
    rejects {physical_eco::sync $::physical_plan OpenROAD.CTS $history} {missing persisted}
    set original [physical_eco::rows $block]
    physical_eco::sync $::physical_plan OpenROAD.GlobalPlacement $history
    set active [physical_eco::rows $block]
    check {$active ne $original} {actual row sites must be withheld}
    physical::audit_unchanged $before
    physical_eco::sync $::physical_plan OpenROAD.RepairDesignPostGPL $history
    physical_eco::same_rows [physical_eco::rows $block] $active
    rejects {physical_eco::sync $disabled OpenROAD.DetailedPlacement $history} {explicit opt-in}
    set tag [odb::dbStringProperty_find $block $::physical_eco::property]
    set valid [$tag getValue]
    check {[llength [dict get $valid vacancies]] == 61} {fixture must reserve 61 real segments}
    set bad $valid
    dict set bad active_rows MISSING_ROW {CoreSite 0 0 R0 HORIZONTAL 1 480}
    $tag setValue $bad
    rejects {physical_eco::sync $::physical_plan OpenROAD.DetailedPlacement $history} {row inventory changed}
    $tag setValue $valid
    set shadow "NULL"
    foreach b [$block getBlockages] {
        set p [odb::dbStringProperty_find $b $::physical_eco::property]
        if {$p ne "NULL"} {set shadow $p; break}
    }
    check {$shadow ne "NULL"} {GPL shadows must exist alongside row cuts}
    $shadow setValue corrupt
    rejects {physical_eco::sync $::physical_plan OpenROAD.DetailedPlacement $history} {corrupted GPL shadow}
    $shadow setValue row_site_shadow
    rejects {physical_eco::sync $::physical_plan OpenROAD.CTS $history} {pre-release cell in withheld sites}
    physical_eco::same_rows [physical_eco::rows $block] $active
    physical::audit_unchanged $before
    puts "NATIVE_ECO_CREATE_PASS cells=[dict size $before] vacancies=61 (geometry/negative test only)"
} elseif {$mode eq "release"} {
    source $original_rows
    rejects {physical_eco::sync $disabled OpenROAD.CTS $history} {explicit opt-in}
    physical_eco::sync $::physical_plan OpenROAD.CTS $history
    physical_eco::same_rows [physical_eco::rows $block] $::original_native_rows
    set boxes {}
    foreach b [$block getBlockages] {lappend boxes [staged::rect_list [$b getBBox]]}
    check {[lsort $boxes] eq [lsort $::original_native_blockages]} {exact original blockages must survive release}
    physical::audit_unchanged $before
    check_placement -verbose
    check_power_grid -net VPWR
    check_power_grid -net VGND
    physical_eco::sync $::physical_plan OpenROAD.ResizerTimingPostCTS $history
    physical::audit_unchanged $before
    rejects {physical_eco::sync $::physical_plan OpenROAD.DetailedPlacement $history} {cannot recreate released}
    puts "NATIVE_ECO_RELEASE_PASS cells=[dict size $before] original_rows=[dict size $::original_native_rows] (placement/PG integration, not timing/signoff)"
} else {
    error "unknown native reservation test mode: $mode"
}

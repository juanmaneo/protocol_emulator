# Exercise the public repair_timing command on the pinned upstream regression
# fixture. Synthetic Nangate placement is not evidence for the IHP brick.
if {[llength $argv] != 1 || ![info exists ::env(RSZ_TEST_ROOT)]} {
    error "usage: RSZ_TEST_ROOT=<pinned rsz/test> openroad check-hold-origin.tcl <case>"
}
set mode [lindex $argv 0]
if {$mode ni {exclusive absent inclusive multibox outside}} {error "unknown fixture case: $mode"}
set fixture $::env(RSZ_TEST_ROOT)
read_liberty $fixture/Nangate45/Nangate45_typ.lib
read_lef $fixture/Nangate45/Nangate45.lef
read_def $fixture/repair_hold1.def
create_clock -period 2 clk
set_input_delay -clock clk 0.0 {in1 in2}
set_output_delay -clock clk -0.3 out
set_propagated_clock clk
source $fixture/Nangate45/Nangate45.rc
set_wire_rc -layer metal1
set block [ord::get_db_block]
set receiver [$block findInst r3]
set dbu [$block getDbUnitsPerMicron]
proc fixture_box {region coordinates} {
    set scaled [lmap coordinate $coordinates {expr {int(round($coordinate*$::dbu))}}]
    odb::dbBox_create $region {*}$scaled
}
set original {}
foreach inst [$block getInsts] {dict set original [$inst getName] [$inst getLocation]}
if {$mode ne "absent"} {
    set region [odb::dbRegion_create $block fixture_receiver]
    $region setRegionType [expr {$mode eq "inclusive" ? "INCLUSIVE" : "EXCLUSIVE"}]
    if {$mode eq "outside"} {
        fixture_box $region {43.3 42.0 47.0 45.0}
    } else {
        fixture_box $region {43.3 40.0 47.0 43.0}
    }
    if {$mode eq "multibox"} {fixture_box $region {50.0 40.0 55.0 43.0}}
    set group [odb::dbGroup_create $block fixture_receiver]
    $region addGroup $group
    $group addInst $receiver
}
estimate_parasitics -placement
set_debug_level RSZ repair_hold 3
report_checks -path_delay min -to r3/D -digits 6
repair_timing -hold -max_buffer_percent 100
set load [$receiver findITerm D]
set driver NULL
foreach pin [[$load getNet] getITerms] {
    if {[$pin getIoType] eq "OUTPUT"} {
        if {$driver ne "NULL"} {error "fixture acquired multiple drivers"}
        set driver [$pin getInst]
    }
}
if {$driver eq "NULL" || [dict exists $original [$driver getName]]} {
    error "fixture did not insert a direct receiver helper: $mode"
}
set location [$driver getLocation]
if {$mode eq "exclusive"} {
    set box [$driver getBBox]
    if {[$box xMin] < 43.3*$dbu || [$box xMax] > 47.0*$dbu || [$box yMin] < 40.0*$dbu || [$box yMax] > 43.0*$dbu} {
        error "exclusive receiver fence did not constrain the new helper: $location"
    }
} elseif {[lindex $location 0] >= 43.3*$dbu} {
    error "unsupported receiver fence changed the midpoint behavior: $mode $location"
}
foreach inst [$block getInsts] {
    set name [$inst getName]
    if {[dict exists $original $name] && [dict get $original $name] ne [$inst getLocation]} {
        error "hold repair moved a pre-existing fixture cell: $name"
    }
}
puts "HOLD_ORIGIN_FIXTURE_PASS case=$mode helper=[$driver getName] location=$location synthetic_not_physical_acceptance=1"

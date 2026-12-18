# SPDX-License-Identifier: Apache-2.0
# Public wrapper hook tests with fake OpenDB beneath it, not placement evidence.
if {[llength $argv] != 2} { error "expected helper path and case" }
lassign $argv helper case
source $helper
set entries [dict create \
    brick.data_sram.u_macro {RM_IHPSG13_1P_64x16_c2 1 236800 64360} \
    {brick.fabric.g_lut[0]._1_} {sg13cmos5l_buf_1 0 1920 3780} \
    brick.efpga_memory._2_ {sg13cmos5l_buf_1 0 1920 3780} \
    brick.accelerator.matrix._3_ {sg13cmos5l_buf_1 0 1920 3780} \
    {brick.cpu.u_core.g_nib[0].u_nib._4_} {sg13cmos5l_buf_1 0 1920 3780} \
    brick.fabric_extra._5_ {sg13cmos5l_buf_1 0 1920 3780} \
    other.brick.accelerator._6_ {sg13cmos5l_buf_1 0 1920 3780} \
    accelerator._7_ {sg13cmos5l_buf_1 0 1920 3780} \
    brick/fabric/_8_ {sg13cmos5l_buf_1 0 1920 3780}]
set rows {row}
set core_x1 1721280
set made_regions {}
set made_members {}
set made_boxes {}
set grid_seen 0
set expected_error ""
switch -- $case {
    members - create - entrypoint {}
    missing-macro {
        dict unset entries brick.data_sram.u_macro
        set expected_error {expected exactly one}
    }
    extra-macro {
        dict set entries brick.extra.u_macro {RM_IHPSG13_1P_64x16_c2 1 236800 64360}
        set expected_error {unexpected macro}
    }
    wrong-macro-path {
        dict set entries data_sram.u_macro [dict get $entries brick.data_sram.u_macro]
        dict unset entries brick.data_sram.u_macro
        set expected_error {unexpected macro}
    }
    slash-macro-path {
        dict set entries brick/data_sram/u_macro [dict get $entries brick.data_sram.u_macro]
        dict unset entries brick.data_sram.u_macro
        set expected_error {unexpected macro}
    }
    wrong-master {
        dict set entries brick.data_sram.u_macro {other_sram 1 236800 64360}
        set expected_error {unexpected macro}
    }
    soft-macro {
        dict set entries brick.data_sram.u_macro {RM_IHPSG13_1P_64x16_c2 0 236800 64360}
        set expected_error {unexpected macro}
    }
    missing-efpga {
        dict unset entries {brick.fabric.g_lut[0]._1_}
        dict unset entries brick.efpga_memory._2_
        set expected_error {no efpga instances}
    }
    missing-etpu - entrypoint-missing-etpu {
        dict unset entries brick.accelerator.matrix._3_
        set expected_error {no etpu instances}
    }
    no-rows {
        set rows {}
        set expected_error {no placement rows}
    }
    too-full {
        dict set entries brick.accelerator.matrix._3_ {sg13cmos5l_buf_1 0 2000000 1000000}
        set expected_error {etpu region is}
    }
    outside-core {
        set core_x1 1600000
        set expected_error {etpu region 1310 40 1694 670 is outside the core}
    }
    default { error "unknown test case $case" }
}
namespace eval ord { proc get_db_block {} { return block } }
proc tech {method} {
    if {$method eq "getDbUnitsPerMicron"} { return 1000 }
    error "unexpected technology method $method"
}
proc block {method} {
    switch -- $method {
        getTech { return tech }
        getInsts { return $::instances }
        getRows { return $::rows }
        getCoreArea { return core }
        default { error "unexpected block method $method" }
    }
}
proc core {method} {
    switch -- $method {
        xMin { return 2880 }
        yMin { return 3780 }
        xMax { return $::core_x1 }
        yMax { return 706860 }
        default { error "unexpected core method $method" }
    }
}
proc row {method} {
    if {$method eq "getSite"} { return site }
    error "unexpected row method $method"
}
proc site {method} {
    switch -- $method {
        getWidth { return 480 }
        getHeight { return 3780 }
        default { error "unexpected site method $method" }
    }
}
proc instance {name master method} {
    switch -- $method {
        getName { return $name }
        getMaster { return $master }
        default { error "unexpected instance method $method" }
    }
}
proc master {fields method} {
    switch -- $method {
        getName { return [lindex $fields 0] }
        isBlock { return [lindex $fields 1] }
        getWidth { return [lindex $fields 2] }
        getHeight { return [lindex $fields 3] }
        default { error "unexpected master method $method" }
    }
}
set instances {}
set index 0
dict for {name fields} $entries {
    interp alias {} i$index {} instance $name m$index
    interp alias {} m$index {} master $fields
    lappend instances i$index
    incr index
}
namespace eval odb {
    proc dbRegion_create {block name} { lappend ::made_regions $name; return region }
    proc dbBox_create {region args} { lappend ::made_boxes $args }
    proc dbGroup_create {region name} { return group }
}
proc group {method inst} {
    if {$method ne "addInst"} { error "unexpected group method $method" }
    lappend ::made_members [$inst getName]
}
if {$case in {entrypoint entrypoint-missing-etpu}} {
    # Intercept only the OpenROAD grid script, not the region procedures.
    rename source source_real
    proc source {path} {
        if {$path eq [file join [file dirname $::helper] pdn_sram.tcl]} {
            set ::grid_seen 1
            return
        }
        if {[string match /fixture/* $path]} { error "stock grid script sourced: $path" }
        uplevel 1 [list source_real $path]
    }
    set ::env(SCRIPTS_DIR) /fixture
    set code [catch {source [file join [file dirname $helper] pdn_regions.tcl]} message]
} elseif {$case in {create no-rows too-full outside-core}} {
    set code [catch {pe_regions::create} message]
} else {
    set code [catch {pe_regions::members} message]
}
if {$expected_error ne ""} {
    if {!$code || ![string match "*${expected_error}*" $message]} {
        error "expected '$expected_error', got code=$code: $message"
    }
    if {$made_regions ne {} || $made_members ne {} || $grid_seen != 0} {
        error "failed guard changed grid/group"
    }
} else {
    if {$code} { error $message }
    lassign [pe_regions::members] insts area
    set efpga [list {brick.fabric.g_lut[0]._1_} brick.efpga_memory._2_]
    set etpu [list brick.accelerator.matrix._3_]
    foreach {key expected} [list efpga $efpga etpu $etpu] {
        set actual [lmap inst [dict get $insts $key] { $inst getName }]
        if {$actual ne $expected} { error "incorrect literal wrapper $key selection: $actual" }
    }
    if {[dict exists $insts cpu]} { error "the CPU must stay unfenced" }
    if {abs([dict get $area efpga] - 14.5152) > 0.00001} { error "lost eFPGA area" }
    if {abs([dict get $area etpu] - 7.2576) > 0.00001} { error "lost eTPU area" }
    if {$case in {create entrypoint}} {
        if {$made_regions ne {efpga etpu} || $made_members ne [concat $efpga $etpu]} {
            error "missing block fence: $made_regions / $made_members"
        }
        set boxes {{29760 389340 399840 669060} {1309920 37800 1693920 669060}}
        if {$made_boxes ne $boxes} { error "fence boxes are not site-snapped plan rectangles: $made_boxes" }
    }
    if {$case eq "entrypoint" && !$grid_seen} { error "pdn_sram.tcl grid was not sourced" }
    if {$pe_regions::limit != 0.85 ||
        $pe_regions::rects ne {efpga {30 390 400 670} etpu {1310 40 1694 670}}} {
        error "changed region geometry policy"
    }
}
puts "PASS $case"

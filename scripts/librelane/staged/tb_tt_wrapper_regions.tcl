# SPDX-License-Identifier: Apache-2.0
# Public wrapper hook tests with fake OpenDB beneath it, not placement evidence.
if {[llength $argv] != 2} { error "expected helper path and case" }
lassign $argv helper case
source $helper
set entries [dict create \
    brick.data_sram.u_macro {RM_IHPSG13_1P_64x16_c2 1 236800 64360} \
    {brick.cpu.u_core.g_nib[0].u_nib._1_} {sg13cmos5l_buf_1 0 1920 3780} \
    brick.cpu._2_ {sg13cmos5l_buf_1 0 1920 3780} \
    brick.cpu_extra._3_ {sg13cmos5l_buf_1 0 1920 3780} \
    other.brick.cpu._4_ {sg13cmos5l_buf_1 0 1920 3780} \
    cpu._5_ {sg13cmos5l_buf_1 0 1920 3780} \
    brick/cpu/_6_ {sg13cmos5l_buf_1 0 1920 3780}]
set rows {row}
set made_members {}
set made_box {}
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
    missing-cpu - entrypoint-missing-cpu {
        dict unset entries {brick.cpu.u_core.g_nib[0].u_nib._1_}
        dict unset entries brick.cpu._2_
        set expected_error {no dotted brick.cpu. instances}
    }
    no-rows {
        set rows {}
        set expected_error {no placement rows}
    }
    too-large {
        dict set entries brick.cpu._2_ {sg13cmos5l_buf_1 0 2000000 1000000}
        set expected_error {does not fit the core}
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
        xMin - yMin { return 0 }
        xMax - dx { return 1724160 }
        yMax - dy { return 710640 }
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
    proc dbRegion_create {block name} { return region }
    proc dbBox_create {region args} { set ::made_box $args }
    proc dbGroup_create {region name} { return group }
}
proc group {method inst} {
    if {$method ne "addInst"} { error "unexpected group method $method" }
    lappend ::made_members [$inst getName]
}
if {$case in {entrypoint entrypoint-missing-cpu}} {
    # Intercept only the external grid dependency, not wrapper procedures.
    rename source source_real
    proc source {path} {
        if {$path eq "/fixture/openroad/common/pdn_cfg.tcl"} {
            set ::grid_seen 1
            return
        }
        uplevel 1 [list source_real $path]
    }
    set ::env(SCRIPTS_DIR) /fixture
    set code [catch {source [file join [file dirname $helper] pdn_regions.tcl]} message]
} elseif {$case in {create no-rows too-large}} {
    set code [catch {pe_regions::create} message]
} else {
    set code [catch {pe_regions::members} message]
}
if {$expected_error ne ""} {
    if {!$code || ![string match "*${expected_error}*" $message]} {
        error "expected '$expected_error', got code=$code: $message"
    }
    if {$made_members ne {} || $grid_seen != 0} { error "failed guard changed grid/group" }
} else {
    if {$code} { error $message }
    lassign [pe_regions::members] insts area
    set actual [lmap inst [dict get $insts cpu] { $inst getName }]
    set expected [list {brick.cpu.u_core.g_nib[0].u_nib._1_} brick.cpu._2_]
    if {$actual ne $expected} { error "incorrect literal wrapper CPU selection: $actual" }
    if {abs([dict get $area cpu] - 14.5152) > 0.00001} { error "lost CPU area" }
    if {$case in {create entrypoint}} {
        if {$made_members ne $expected || [llength $made_box] != 4} { error "missing CPU fence" }
    }
    if {$case eq "entrypoint" && !$grid_seen} { error "default grid was not sourced" }
    if {$pe_regions::utilization != 0.6 || $pe_regions::aspect != 2.0} { error "changed region geometry policy" }
}
puts "PASS $case"

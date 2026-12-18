# SPDX-License-Identifier: Apache-2.0
# Public wrapper hook tests with fake OpenDB beneath it, not placement evidence.
if {[llength $argv] != 2} { error "expected helper path and case" }
lassign $argv helper case
source $helper
# The twelve hard blocks under their exact OpenDB names: deferred flatten keeps
# the dotted hierarchy and OpenDB escapes the generate-loop brackets.
set entries [dict create \
    brick.data_sram.u_macro {RM_IHPSG13_1P_64x16_c2 1} \
    brick.cpu.u_core.u_imem {pe_instruction_memory 1} \
    brick.fabric {br_efpga 1} \
    brick.accelerator {etpu_single 1}]
for {set k 0} {$k < 8} {incr k} {
    dict set entries "brick.cpu.u_core.g_nib\\\[$k\\\].u_nib" {pe_nibble 1}
}
set blocks [dict keys $entries]
set nib0 {brick.cpu.u_core.g_nib\[0\].u_nib}
set nib3 {brick.cpu.u_core.g_nib\[3\].u_nib}
# Glue standard cells, some named like a block prefix, are not blocks.
foreach glue [list brick.fabric._1_ brick.accelerator.matrix._2_ brick.cpu.u_core._3_ \
        "${nib0}_buf" brick.data_sram.u_macro_hold] {
    dict set entries $glue {sg13cmos5l_buf_1 0}
}
set duplicate ""
set made {}
set grid_seen 0
set inventory_seen 0
set grid_after_inventory 0
set expected_error ""
switch -- $case {
    inventory - members - entrypoint {}
    missing-sram {
        dict unset entries brick.data_sram.u_macro
        set expected_error {missing macro brick.data_sram.u_macro (RM_IHPSG13_1P_64x16_c2)}
    }
    missing-nibble {
        dict unset entries $nib3
        set expected_error "missing macro $nib3 (pe_nibble)"
    }
    missing-imem - entrypoint-missing-block {
        dict unset entries brick.cpu.u_core.u_imem
        set expected_error {missing macro brick.cpu.u_core.u_imem (pe_instruction_memory)}
    }
    missing-efpga {
        dict unset entries brick.fabric
        set expected_error {missing macro brick.fabric (br_efpga)}
    }
    missing-etpu {
        dict unset entries brick.accelerator
        set expected_error {missing macro brick.accelerator (etpu_single)}
    }
    extra-macro {
        dict set entries brick.extra.u_nib {pe_nibble 1}
        set expected_error {unexpected macro brick.extra.u_nib (pe_nibble)}
    }
    unescaped-nibble {
        dict set entries {brick.cpu.u_core.g_nib[0].u_nib} [dict get $entries $nib0]
        dict unset entries $nib0
        set expected_error {unexpected macro brick.cpu.u_core.g_nib[0].u_nib (pe_nibble)}
    }
    slash-macro-path {
        dict set entries brick/data_sram/u_macro [dict get $entries brick.data_sram.u_macro]
        dict unset entries brick.data_sram.u_macro
        set expected_error {unexpected macro brick/data_sram/u_macro (RM_IHPSG13_1P_64x16_c2)}
    }
    wrong-master {
        dict set entries $nib3 {pe_instruction_memory 1}
        set expected_error "unexpected macro $nib3 (pe_instruction_memory)"
    }
    soft-macro {
        dict set entries brick.fabric {br_efpga 0}
        set expected_error {unexpected macro brick.fabric (br_efpga)}
    }
    duplicate {
        set duplicate brick.accelerator
        set expected_error {duplicate macro brick.accelerator}
    }
    default { error "unknown test case $case" }
}
namespace eval ord { proc get_db_block {} { return block } }
# Only the instance list may be read: no rows, core area or regions.
proc block {method} {
    if {$method ne "getInsts"} { error "unexpected block method $method" }
    set ::inventory_seen 1
    return $::instances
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
if {$duplicate ne ""} {
    interp alias {} i$index {} instance $duplicate m$index
    interp alias {} m$index {} master [dict get $entries $duplicate]
    lappend instances i$index
}
namespace eval odb {
    foreach command {dbRegion_create dbGroup_create dbBox_create} {
        proc $command {args} "lappend ::made $command"
    }
}
if {$case eq "inventory"} {
    # Printed for the static config.json cross-check, then checked as members.
    dict for {name master} $pe_regions::blocks { puts "BLOCK $name $master" }
}
if {$case in {entrypoint entrypoint-missing-block}} {
    # Intercept only the OpenROAD grid script, not the inventory procedures.
    rename source source_real
    proc source {path} {
        if {$path eq [file join [file dirname $::helper] pdn_sram.tcl]} {
            set ::grid_seen 1
            set ::grid_after_inventory $::inventory_seen
            return
        }
        if {[string match /fixture/* $path]} { error "stock grid script sourced: $path" }
        uplevel 1 [list source_real $path]
    }
    set ::env(SCRIPTS_DIR) /fixture
    set code [catch {source [file join [file dirname $helper] pdn_regions.tcl]} message]
} else {
    set code [catch {pe_regions::members} message]
}
if {$made ne {}} { error "the inventory created a region, group or box: $made" }
if {$expected_error ne ""} {
    if {!$code || [string first $expected_error $message] < 0} {
        error "expected '$expected_error', got code=$code: $message"
    }
    if {$grid_seen} { error "a failed inventory still built the grid" }
} else {
    if {$code} { error $message }
    if {$case eq "entrypoint"} {
        if {!$grid_seen || !$grid_after_inventory} {
            error "pdn_sram.tcl was not sourced after the inventory check"
        }
        set message [pe_regions::members]
    }
    if {[lsort [dict keys $message]] ne [lsort $blocks]} {
        error "inventory found [dict keys $message], expected $blocks"
    }
    dict for {name inst} $message {
        if {[$inst getName] ne $name ||
            [[$inst getMaster] getName] ne [lindex [dict get $entries $name] 0]} {
            error "inventory maps $name to the wrong instance $inst"
        }
    }
}
puts "PASS $case"

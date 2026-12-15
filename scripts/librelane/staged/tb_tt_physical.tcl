# SPDX-License-Identifier: Apache-2.0
# Static API tests, not placement or electrical-power evidence.
source [file join [file dirname [info script]] physical.tcl]
proc check {condition message} {
    if {![uplevel 1 [list expr $condition]]} { error "FAIL: $message" }
}
proc rejects {script pattern} {
    set code [catch {uplevel 1 $script} message]
    check {$code == 1 && [string match "*$pattern*" $message]} "expected $pattern, got $message"
}
set plan [physical::validate $::physical_plan]
check {[dict get $plan top] eq "tt_um_protocol_emulator"} "requires TT plan"
for {set i 0} {$i < 8} {incr i} {
    set name [format {brick.cpu.u_core.g_nib\[%d\].u_nib._10_} $i]
    check {[physical::owner $plan $name] eq "tiny[expr {$i/2}]"} "wrapper nibble ownership"
}
foreach {name region} {
    brick.cpu.u_core.u_imem.g_bank\[0\].storage._10_ shared
    brick.g_sram_host.host_memory._10_ sram
    brick._10_ sram
    _10_ shared
    brick.fabric._10_ efpga
    brick.accelerator.matrix._10_ etpu
    brick.data_sram.u_macro sram
    brickX.cpu._10_ {}
    brick.unknown._10_ {}
    unknown._10_ {}
} {
    check {[physical::owner $plan $name] eq $region} "literal wrapper owner: $name"
}
set entries {}
foreach prefix [physical::required_prefixes $plan] {
    lappend entries [list $prefix/_10_ sg13cmos5l_dfrbp_1 0 4.8 3.78]
}
lappend entries {brick.data_sram.u_macro RM_IHPSG13_1P_64x16_c2 1 236.8 64.36}
lappend entries {_10_ sg13cmos5l_dfrbp_1 0 4.8 3.78}
set owners [physical::inventory $plan $entries]
check {[dict get $owners _10_] eq "shared"} "loader consumes shared capacity"
set missing {}
foreach entry $entries {
    if {![staged::belongs [lindex $entry 0] {brick/g_sram_host/host_memory}]} {
        lappend missing $entry
    }
}
rejects {physical::inventory $plan $missing} "missing live hierarchy"
foreach name {brick.unknown._10_ unknown._10_ brickX.cpu._10_} {
    rejects {physical::inventory $plan [concat $entries [list [list $name sg13cmos5l_dfrbp_1 0 4.8 3.78]]]} "unowned logic"
}
foreach name {brick.cpu.u_core.g_nib\[8\].u_nib._10_ brick.fabric.g_lut\[4\]._10_ brick.fabric.g_bridge\[0\]._10_} {
    rejects {physical::inventory $plan [concat $entries [list [list $name sg13cmos5l_dfrbp_1 0 4.8 3.78]]]} "legacy or excess hardware"
}
set bad $plan
dict set bad sram_instance data_sram/u_macro
rejects {physical::validate $bad} "wrong SRAM contract"
puts PASS

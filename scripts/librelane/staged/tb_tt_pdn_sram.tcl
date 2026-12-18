# SPDX-License-Identifier: Apache-2.0
# Public grid-script tests with fake OpenROAD beneath it, not power evidence.
# The post-pdngen extensions need a real database; the flow's PSM, DRC and LVS
# cover them.
if {[llength $argv] != 2} { error "expected pdn_sram.tcl path and case" }
lassign $argv script case
array set ::env {
    SCRIPTS_DIR /fixture VDD_NET VPWR GND_NET VGND
    PDN_MULTILAYER 0 PDN_VERTICAL_LAYER Metal4 PDN_RAIL_LAYER Metal1
    PDN_ENABLE_PINS 1 PDN_EXTEND_TO core_ring
    PDN_VWIDTH 2.1 PDN_VPITCH 50.0 PDN_VOFFSET 5 PDN_VSPACING 1.7 PDN_RAIL_WIDTH 0.44
}
set sram_box {60480 80640 297280 145000}
set obstructions {}
set expected_error ""
switch -- $case {
    grid {}
    multilayer {
        set ::env(PDN_MULTILAYER) 1
        set expected_error {replaces the single-layer template grid}
    }
    layers {
        set ::env(PDN_VERTICAL_LAYER) Metal5
        set expected_error {expects Metal4 straps and Metal1 rails}
    }
    moved-sram {
        set sram_box {60000 80640 296800 145000}
        set expected_error {SRAM box is 60000 80640 296800 145000}
    }
    obstructed {
        set obstructions {old}
        set expected_error {block already has 1 obstructions}
    }
    default { error "unknown test case $case" }
}
set calls {}
proc record {args} { lappend ::calls $args }
rename source source_real
proc source {path} {
    if {![string match /fixture/* $path]} { error "unexpected source $path" }
}
foreach command {set_global_connections set_voltage_domain define_pdn_grid add_pdn_stripe add_pdn_connect} {
    proc $command {args} "record $command {*}\$args"
}
proc pdngen {args} { record native-pdngen {*}$args }
namespace eval ord {
    proc get_db_block {} { return block }
    proc get_db_tech {} { return tech }
}
proc block {method args} {
    switch -- $method {
        findInst { return [expr {$args eq "brick.data_sram.u_macro" ? "sram_inst" : "NULL"}] }
        getObstructions { return $::obstructions }
        default { error "unexpected block method $method" }
    }
}
proc tech {method name} {
    if {$method ne "findLayer"} { error "unexpected tech method $method" }
    return layer-$name
}
proc sram_inst {method} {
    switch -- $method {
        getMaster { return master }
        getOrient { return R0 }
        getBBox { return box }
        default { error "unexpected SRAM method $method" }
    }
}
proc master {method} {
    if {$method ne "getName"} { error "unexpected master method $method" }
    return RM_IHPSG13_1P_64x16_c2
}
proc box {method} {
    set index [lsearch -exact {xMin yMin xMax yMax} $method]
    if {$index < 0} { error "unexpected box method $method" }
    return [lindex $::sram_box $index]
}
namespace eval odb {
    proc dbObstruction_create {block layer args} {
        lappend ::reserved [list [string range $layer 6 end] $args]
        return obs[llength $::reserved]
    }
}
set reserved {}
set code [catch {source_real $script} message]
if {$expected_error ne ""} {
    if {!$code || ![string match "*${expected_error}*" $message]} {
        error "expected '$expected_error', got code=$code: $message"
    }
    if {[lsearch -index 0 $calls define_pdn_grid] >= 0 && $case in {multilayer layers}} {
        error "a rejected configuration still defined a grid"
    }
    if {$reserved ne {}} { error "a rejected configuration reserved obstructions" }
} else {
    if {$code} { error $message }
    set grid [list \
        {set_global_connections} \
        {set_voltage_domain -name CORE -power VPWR -ground VGND} \
        {define_pdn_grid -name stdcell_grid -starts_with POWER -voltage_domain CORE -pins Metal4} \
        {add_pdn_stripe -grid stdcell_grid -layer Metal4 -width 2.1 -pitch 50.0 -offset 5 -spacing 1.7 -starts_with POWER -extend_to_core_ring} \
        {add_pdn_stripe -grid stdcell_grid -layer Metal1 -width 0.44 -followpins} \
        {add_pdn_connect -grid stdcell_grid -layers {Metal1 Metal4}}]
    if {$calls ne $grid} { error "grid commands differ:\n[join $calls \n]" }
    set halo {50480 70640 307280 155000}
    set expected [lmap layer {Metal1 Metal2 Metal3 Via1 Via2 Via3} { list $layer $halo }]
    lappend expected {Metal4 {50480 62500 307280 166000}}
    if {$reserved ne $expected} { error "construction obstructions differ: $reserved" }
    if {[llength [info procs pe_pdn_sram_native_pdngen]] != 1} { error "native pdngen was not kept" }
    if {[string first pe_pdn_sram::post [info body pdngen]] < 0} { error "pdngen does not tie the SRAM" }
}
puts "PASS $case"

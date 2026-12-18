# SPDX-License-Identifier: Apache-2.0
# Public grid-script tests with fake OpenROAD beneath it, not power evidence.
# The post-pdngen SRAM and block extensions need a real database, so the export
# cases stub them and run only the exported-pin audit; the flow's PSM, DRC and
# LVS cover the extensions.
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
# Hard blocks in DBU as config.json places them: master, orientation, box.
set nibble_x {729120 830880 936480 1038240}
set blocks [dict create]
for {set k 0} {$k < 4} {incr k} {
    set x [lindex $nibble_x $k]
    dict set blocks "brick.cpu.u_core.g_nib\\\[$k\\\].u_nib" \
        [list pe_nibble R0 [list $x 427140 [expr {$x + 100800}] 657720]]
    set x [lindex $nibble_x [expr {3 - $k}]]
    dict set blocks "brick.cpu.u_core.g_nib\\\[[expr {$k + 4}]\\\].u_nib" \
        [list pe_nibble MX [list $x 52920 [expr {$x + 100800}] 283500]]
}
dict set blocks brick.cpu.u_core.u_imem {pe_instruction_memory R0 {379680 75600 650400 635040}}
dict set blocks brick.fabric {br_efpga R0 {60480 389340 360000 650160}}
dict set blocks brick.accelerator {etpu_single R0 {1370400 83160 1680480 623700}}
# Metal4 power pins as pdngen exports them: full-height straps clear of every
# block, and fragments that stop within 1 um of a cut.  VPWR at x 112.88 is cut
# by the SRAM band (south, middle) and the eFPGA (north); VGND at x 766.68 is
# cut only by the two nibbles of the first column.
set full_height {
    VPWR {{12880 3780 14980 706860} {662880 3780 664980 706860}
          {1162880 3780 1164980 706860} {1712880 3780 1714980 706860}}
    VGND {{16680 3780 18780 706860} {666680 3780 668780 706860}
          {1166680 3780 1168780 706860} {1716680 3780 1718780 706860}}
}
set fragments {
    VPWR {{112880 3780 114980 61500} {112880 167000 114980 378340}
          {112880 661160 114980 706860}}
    VGND {{766680 3780 768780 41920} {766680 294500 768780 416140}
          {766680 668720 768780 706860}}
}
set export 0
set expected_error ""
# The pins already replaced when a case fails.
set expected_destroyed {}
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
    export { set export 1 }
    uncut-pin {
        set export 1
        dict lappend fragments VPWR {1212880 3780 1214980 300000}
        set expected_error {VPWR partial pin 1212880 3780 1214980 300000 is not cut by the SRAM band or a block}
    }
    short-of-halo {
        # 10 nm beyond the 1 um margin around the nibble halo.
        set export 1
        dict set fragments VGND [lreplace [dict get $fragments VGND] 0 0 {766680 3780 768780 41910}]
        set expected_error {VGND partial pin 766680 3780 768780 41910 is not cut}
        set expected_destroyed {oldpin-VPWR}
    }
    uncut-grid {
        set export 1
        dict set fragments VGND {}
        set expected_error {VGND has no cut pin fragments}
        set expected_destroyed {oldpin-VPWR}
    }
    few-pins {
        set export 1
        dict set full_height VPWR [lrange [dict get $full_height VPWR] 0 2]
        set expected_error {VPWR keeps only 3 full-height pins}
    }
    block-orientation {
        set export 1
        dict set blocks {brick.cpu.u_core.g_nib\[2\].u_nib} \
            [lreplace [dict get $blocks {brick.cpu.u_core.g_nib\[2\].u_nib}] 1 1 R180]
        set expected_error {orientation R180, expected R0 or MX}
    }
    missing-block {
        set export 1
        dict unset blocks brick.accelerator
        set expected_error {expected 1 etpu_single, found 0}
    }
    default { error "unknown test case $case" }
}
set calls {}
proc record {args} { lappend ::calls $args }
rename source source_real
proc source {path} {
    if {$path eq [file join [file dirname $::script] pdn_macros.tcl]} {
        return [uplevel 1 [list source_real $path]]
    }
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
        getDieArea { return $::die }
        findBTerm { return [expr {$args in {VPWR VGND} ? "bterm-$args" : "NULL"}] }
        getInsts { return $::instances }
        default { error "unexpected block method $method" }
    }
}
proc tech {method name} {
    if {$method ne "findLayer"} { error "unexpected tech method $method" }
    return layer-$name
}
proc layer {name method} {
    if {$method ne "getName"} { error "unexpected layer method $method" }
    return $name
}
interp alias {} layer-Metal4 {} layer Metal4
proc sram_inst {method} {
    switch -- $method {
        getMaster { return master }
        getOrient { return R0 }
        getBBox { return box }
        default { error "unexpected SRAM method $method" }
    }
}
proc master {method} {
    switch -- $method {
        getName { return RM_IHPSG13_1P_64x16_c2 }
        isBlock { return 1 }
        default { error "unexpected master method $method" }
    }
}
proc box {method} {
    set index [lsearch -exact {xMin yMin xMax yMax} $method]
    if {$index < 0} { error "unexpected box method $method" }
    return [lindex $::sram_box $index]
}
proc rect {layer coords method} {
    if {$method eq "getTechLayer"} { return $layer }
    set index [lsearch -exact {xMin yMin xMax yMax} $method]
    if {$index < 0} { error "unexpected rect method $method" }
    return [lindex $coords $index]
}
set objects 0
proc make_rect {layer coords} {
    set name rect[incr ::objects]
    interp alias {} $name {} rect $layer $coords
    return $name
}
set die [make_rect NULL {0 0 1724160 710640}]
proc hard_master {name method} {
    switch -- $method {
        getName { return $name }
        isBlock { return 1 }
        default { error "unexpected block master method $method" }
    }
}
proc hard_inst {name master orient bbox method} {
    switch -- $method {
        getName { return $name }
        getMaster { return $master }
        getOrient { return $orient }
        getBBox { return $bbox }
        default { error "unexpected block method $method" }
    }
}
proc glue_master {method} {
    if {$method ne "isBlock"} { error "unexpected cell master method $method" }
    return 0
}
proc glue_inst {method} {
    if {$method ne "getMaster"} { error "unexpected cell method $method" }
    return glue_master
}
set instances {sram_inst glue_inst}
dict for {name fields} $blocks {
    lassign $fields master_name orient coords
    set inst inst[llength $instances]
    interp alias {} $inst {} hard_inst $name hard_master-$master_name $orient [make_rect NULL $coords]
    interp alias {} hard_master-$master_name {} hard_master $master_name
    lappend instances $inst
}
proc bterm {net method} {
    if {$method ne "getBPins"} { error "unexpected BTerm method $method" }
    return [list oldpin-$net]
}
proc oldpin {net method} {
    switch -- $method {
        getBoxes {
            return [lmap coords [concat [dict get $::full_height $net] [dict get $::fragments $net]] {
                make_rect layer-Metal4 $coords
            }]
        }
        getPlacementStatus { return FIRM }
        default { error "unexpected BPin method $method" }
    }
}
proc newpin {net method args} {
    if {$method ne "setPlacementStatus"} { error "unexpected new BPin method $method" }
    lappend ::status $net {*}$args
}
foreach net {VPWR VGND} {
    interp alias {} bterm-$net {} bterm $net
    interp alias {} oldpin-$net {} oldpin $net
    interp alias {} newpin-$net {} newpin $net
}
set reserved {}
set exported [dict create]
set destroyed {}
set status {}
namespace eval odb {
    proc dbObstruction_create {block layer args} {
        lappend ::reserved [list [string range $layer 6 end] $args]
        return obs[llength $::reserved]
    }
    proc dbBPin_create {bterm} {
        set net [string range $bterm 6 end]
        record dbBPin_create $net
        return newpin-$net
    }
    proc dbBox_create {pin layer args} {
        dict lappend ::exported [string range $pin 7 end] [list [$layer getName] {*}$args]
    }
    proc dbBPin_destroy {pin} { lappend ::destroyed $pin }
}
set code [catch {source_real $script} message]
set grid [list \
    {set_global_connections} \
    {set_voltage_domain -name CORE -power VPWR -ground VGND} \
    {define_pdn_grid -name stdcell_grid -starts_with POWER -voltage_domain CORE -pins Metal4} \
    {add_pdn_stripe -grid stdcell_grid -layer Metal4 -width 2.1 -pitch 50.0 -offset 5 -spacing 1.7 -starts_with POWER -extend_to_core_ring} \
    {add_pdn_stripe -grid stdcell_grid -layer Metal1 -width 0.44 -followpins} \
    {add_pdn_connect -grid stdcell_grid -layers {Metal1 Metal4}}]
if {$export} {
    if {$code} { error $message }
    # Stub the steps that need a real database; the exported-pin audit runs.
    foreach step {pe_pdn_sram::release pe_pdn_sram::collect_fingers pe_pdn_sram::add_extensions
            pe_pdn_macros::post pe_pdn_sram::audit_layers} {
        proc $step {} [list record $step]
    }
    set calls {}
    set code [catch {pdngen -fixture} message]
}
if {$expected_error ne ""} {
    if {!$code || [string first $expected_error $message] < 0} {
        error "expected '$expected_error', got code=$code: $message"
    }
    if {[lsearch -index 0 $calls define_pdn_grid] >= 0 && $case in {multilayer layers}} {
        error "a rejected configuration still defined a grid"
    }
    if {!$export && $reserved ne {}} { error "a rejected configuration reserved obstructions" }
    if {$destroyed ne $expected_destroyed} { error "a rejected pin set was replaced: $destroyed" }
    if {[lsearch -index 0 $calls pe_pdn_sram::audit_layers] >= 0} { error "audit ran after a failed export" }
} elseif {$export} {
    if {$code} { error $message }
    set steps [list {native-pdngen -fixture} pe_pdn_sram::release pe_pdn_sram::collect_fingers \
        pe_pdn_sram::add_extensions pe_pdn_macros::post {dbBPin_create VPWR} {dbBPin_create VGND} \
        pe_pdn_sram::audit_layers]
    if {$calls ne $steps} { error "post-pdngen steps differ:\n[join $calls \n]" }
    foreach net {VPWR VGND} {
        set expected [lmap coords [dict get $full_height $net] { list Metal4 {*}$coords }]
        if {[dict get $exported $net] ne $expected} {
            error "$net exports [dict get $exported $net], expected the full-height pins $expected"
        }
    }
    if {$destroyed ne {oldpin-VPWR oldpin-VGND}} { error "old pins not replaced: $destroyed" }
    if {$status ne {VPWR FIRM VGND FIRM}} { error "placement status not kept: $status" }
} else {
    if {$code} { error $message }
    if {$calls ne $grid} { error "grid commands differ:\n[join $calls \n]" }
    set halo {50480 70640 307280 155000}
    set expected [lmap layer {Metal1 Metal2 Metal3 Via1 Via2 Via3} { list $layer $halo }]
    lappend expected {Metal4 {50480 62500 307280 166000}}
    if {$reserved ne $expected} { error "construction obstructions differ: $reserved" }
    if {[llength [info procs pe_pdn_sram_native_pdngen]] != 1} { error "native pdngen was not kept" }
    if {[string first pe_pdn_sram::post [info body pdngen]] < 0} { error "pdngen does not tie the SRAM" }
    if {[llength [info procs pe_pdn_macros::post]] != 1} { error "pdn_macros.tcl was not sourced" }
}
puts "PASS $case"

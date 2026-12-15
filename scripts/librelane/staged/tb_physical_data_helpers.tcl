# SPDX-License-Identifier: Apache-2.0
# Public ownership API over fake OpenDB/Liberty, not a placement claim.
source [file join [file dirname [info script]] tb_physical.tcl]
set wrapper_plan $plan
dict set wrapper_plan top tt_um_protocol_emulator
dict set wrapper_plan sram_instance brick/data_sram/u_macro
set ::env(PL_MAX_DISPLACEMENT_X) 500
set ::env(PL_MAX_DISPLACEMENT_Y) 100
set a_port [ownership_fixture::object {name A direction input function {} tristate_enable {}}]
set x_port [ownership_fixture::object {name X direction output function A tristate_enable {}}]
set lib_cell [ownership_fixture::object [dict create is_buffer 1 is_inverter 0 \
    full_name fixture/buf filename fixture.lib ports [list $a_port $x_port]]]
set ::data_lib_cells [list $lib_cell]
proc get_lib_cells {args} {
    if {[string match */sg13cmos5l_antennanp [lindex $args end]]} { return $::diode_lib_cells }
    if {[string match */sg13cmos5l_inv_* [lindex $args end]]} { return $::load_inv_cells }
    return $::data_lib_cells
}
proc get_property {object property} { return [$object $property] }

namespace eval data_fixture {
    proc make {plan source destinations x y} {
        set block [ownership_fixture::base $plan]
        set rows {}
        for {set yrow 0} {$yrow+3780 <= 710640} {incr yrow 3780} {
            set box [ownership_fixture::object [dict create xMin 30240 yMin $yrow \
                xMax 1693920 yMax [expr {$yrow+3780}]]]
            set site [ownership_fixture::object {getWidth 480 getHeight 3780}]
            lappend rows [ownership_fixture::object [dict create getBBox $box getSite $site \
                getSiteCount 3466]]
        }
        ownership_fixture::set_property $block getRows $rows
        set input [ownership_fixture::net data_input SIGNAL]
        ownership_fixture::sink $block $input $source OUTPUT
        set output [ownership_fixture::net data_output SIGNAL]
        set inst [ownership_fixture::helper $block wire0 $input $output]
        foreach destination $destinations {
            ownership_fixture::sink $block $output $destination
        }
        set bbox [ownership_fixture::object [dict create xMin $x yMin $y \
            xMax [expr {$x+1920}] yMax [expr {$y+3780}]]]
        ownership_fixture::set_property $inst getBBox $bbox
        ownership_fixture::set_property $inst getLocation [list $x $y]
        return [dict create block $block inst $inst input $input output $output]
    }
}

set fixture [data_fixture::make $wrapper_plan etpu {etpu sram} 1313244 228588]
set block [dict get $fixture block]
set assignment [physical::db_assignment $wrapper_plan $block]
set proof [dict get $assignment data_proofs wire0]
check {[dict get $proof sources] eq "etpu" && [dict get $proof sinks] eq "etpu sram"} "real endpoint provenance retained"
check {[dict get $proof candidates] eq "etpu shared sram"} "only endpoints and common link infrastructure are eligible"
check {[dict get $proof selected] eq "etpu"} "eTPU-side cross-region helper stays near its electrical branch"
check {[dict get $proof origin] eq {1313244 228588}} "assignment records original insertion coordinates"

set local [data_fixture::make $wrapper_plan etpu etpu 1469039 291663]
set local_assignment [physical::db_assignment $wrapper_plan [dict get $local block]]
check {[dict get $local_assignment owners wire0] eq "etpu"} "local eTPU buffer is not forced into shared fetch"
check {[dict get $local_assignment data_proofs wire0 candidates] eq "etpu"} "local data helper cannot borrow unrelated regional slack"
set impossible [data_fixture::make $wrapper_plan etpu etpu 100000 500000]
rejects {physical::db_assignment $wrapper_plan [dict get $impossible block]} "no reachable electrical owner"

set link [data_fixture::make $wrapper_plan sram etpu 606912 440911]
set link_assignment [physical::db_assignment $wrapper_plan [dict get $link block]]
check {[dict get $link_assignment owners wire0] eq "shared"} "cross-region interconnect can use common infrastructure"
set vertical [data_fixture::make $wrapper_plan shared tiny3 878937 435443]
set vertical_assignment [physical::db_assignment $wrapper_plan [dict get $vertical block]]
check {[dict get $vertical_assignment owners wire0] eq "shared"} "nearer Euclidean owner cannot exceed the unchanged vertical budget"
set site_edge [data_fixture::make $wrapper_plan etpu etpu 810000 100000]
rejects {physical::db_assignment $wrapper_plan [dict get $site_edge block]} "no reachable electrical owner"
set row_edge [data_fixture::make $wrapper_plan shared {etpu tiny2} 1091040 415800]
set row_assignment [physical::db_assignment $wrapper_plan [dict get $row_edge block]]
check {[dict get $row_assignment owners wire0] eq "etpu"} "continuous tiny2 fence is reachable but its last complete row exceeds 100 um"
set saved_rows [[dict get $row_edge block] getRows]
ownership_fixture::set_property [dict get $row_edge block] getRows {}
rejects {physical::db_assignment $wrapper_plan [dict get $row_edge block]} "no reachable electrical owner"
ownership_fixture::set_property [dict get $row_edge block] getRows $saved_rows
set bad_site [[lindex $saved_rows 0] getSite]
ownership_fixture::set_property $bad_site getWidth 0
rejects {physical::db_assignment $wrapper_plan [dict get $row_edge block]} "invalid helper row site"
ownership_fixture::set_property $bad_site getWidth 480
set inst [dict get $fixture inst]
ownership_fixture::set_property $inst getName {brick.cpu.u_core.g_nib[0].named_buffer}
set hierarchical [physical::db_assignment $wrapper_plan $block]
check {[dict get $hierarchical owners [$inst getName]] eq "tiny0"} "explicit nibble hierarchy overrides buffer heuristics"
check {![dict exists $hierarchical movable [$inst getName]]} "functional hierarchy is not eligible for regrouping"
ownership_fixture::set_property $inst getName wire0

set ::data_lib_cells {}
rejects {physical::db_assignment $wrapper_plan $block} "missing buffer Liberty"
set bad_port [ownership_fixture::object {name X direction output function !A tristate_enable {}}]
set bad_corner [ownership_fixture::object [dict create is_buffer 1 is_inverter 0 \
    full_name bad_corner/buf filename bad.lib ports [list $a_port $bad_port]]]
set ::data_lib_cells [list $lib_cell $bad_corner]
rejects {physical::db_assignment $wrapper_plan $block} "nontransparent buffer helper"
set ::data_lib_cells [list $lib_cell]
ownership_fixture::set_property $x_port function !A
rejects {physical::db_assignment $wrapper_plan $block} "nontransparent buffer helper"
ownership_fixture::set_property $x_port function A
foreach property {is_inverter is_buffer} value {1 0} {
    ownership_fixture::set_property $lib_cell $property $value
    rejects {physical::db_assignment $wrapper_plan $block} "nontransparent buffer helper"
    ownership_fixture::set_property $lib_cell $property [expr {!$value}]
}
ownership_fixture::set_property $x_port tristate_enable A
rejects {physical::db_assignment $wrapper_plan $block} "nontransparent buffer helper"
ownership_fixture::set_property $x_port tristate_enable {}
ownership_fixture::set_property $lib_cell ports [list $a_port]
rejects {physical::db_assignment $wrapper_plan $block} "nontransparent buffer helper"
ownership_fixture::set_property $lib_cell ports [list $a_port $x_port]
foreach axis {X Y} {
    foreach limit {0 -1 Inf NaN invalid} {
        set ::env(PL_MAX_DISPLACEMENT_$axis) $limit
        rejects {physical::db_assignment $wrapper_plan $block} "invalid helper displacement limit"
    }
    set ::env(PL_MAX_DISPLACEMENT_$axis) [expr {$axis eq "X" ? 500 : 100}]
}
set input [dict get $fixture input]
set saved_pins [$input getITerms]
ownership_fixture::sink $block $input sram OUTPUT
rejects {physical::db_assignment $wrapper_plan $block} "ambiguous or unconnected driver"
ownership_fixture::set_property $input getITerms $saved_pins
set output [dict get $fixture output]
set saved_output_pins [$output getITerms]
ownership_fixture::set_property $output getITerms [list [lindex $saved_output_pins 0]]
rejects {physical::db_assignment $wrapper_plan $block} "unconnected real sink"
ownership_fixture::set_property $output getITerms $saved_output_pins

# Group repair must not rebase coordinates, and every legalization input is
# retained append-only for an independent audit after the tool exits.
set ::ownership_block $block
ownership_fixture::group_base $wrapper_plan $block
set origins [physical::locations]
physical::repair $wrapper_plan
check {[physical::locations] eq $origins} "owner repair never changes a location"
check {[[$inst getGroup] getName] eq "physical_etpu"} "verified data helper migrates to its electrical owner"
physical::record_input $wrapper_plan $::data_evidence_path $origins
physical::record_input $wrapper_plan $::data_evidence_path $origins
set channel [open $::data_evidence_path r]
set records [split [string trim [read $channel]] \n]
close $channel
check {[llength $records] == 2} "multiple legalizations cannot overwrite earlier raw inputs"
foreach record $records {
    check {[dict get $record origins] eq $origins} "persistent raw coordinates remain exact"
    check {[dict get $record observed_locations] eq $origins} "observed coordinates are separate from the acceptance reference"
    check {[dict get $record assignment data_proofs wire0 selected] eq "etpu"} "persistent ownership proof accompanies original origins"
}
# CTS may insert a mixed-region branch near its real sinks, or a source-side
# clock delay far from its sole sink region. Neither is functional fetch logic.
set clock [data_fixture::make $wrapper_plan shared {etpu tiny1} 1339859 710640]
foreach net {input output} {
    ownership_fixture::set_property [dict get $clock $net] getSigType CLOCK
}
set clock_assignment [physical::db_assignment $wrapper_plan [dict get $clock block]]
check {[dict get $clock_assignment owners wire0] eq "etpu"} "mixed clock branch uses a reachable real endpoint region"
check {[dict get $clock_assignment clock_proofs wire0 sinks] eq "etpu tiny1"} "clock provenance retains both actual sink regions"
check {[dict size [dict get $clock_assignment data_proofs]] == 0} "clock evidence is separate from data evidence"
set clock_delay [data_fixture::make $wrapper_plan shared sram 186745 710640]
foreach net {input output} {
    ownership_fixture::set_property [dict get $clock_delay $net] getSigType CLOCK
}
set delay_assignment [physical::db_assignment $wrapper_plan [dict get $clock_delay block]]
check {[dict get $delay_assignment owners wire0] eq "shared"} "source-side SRAM clock delay need not jump beyond vertical budget"
set clock_local [data_fixture::make $wrapper_plan etpu etpu 100000 500000]
foreach net {input output} {
    ownership_fixture::set_property [dict get $clock_local $net] getSigType CLOCK
}
rejects {physical::db_assignment $wrapper_plan [dict get $clock_local block]} "no reachable electrical owner"
ownership_fixture::set_property $x_port function !A
rejects {physical::db_assignment $wrapper_plan [dict get $clock block]} "nontransparent buffer helper"
ownership_fixture::set_property $x_port function A
# A disconnected-output clock load is passive capacitance on a mixed
# subnet, not shared-fetch logic. Keep its first insertion coordinate.
set load_fixture [data_fixture::make $wrapper_plan shared {etpu tiny2} 1296495 0]
set load_block [dict get $load_fixture block]
foreach net {input output} {
    ownership_fixture::set_property [dict get $load_fixture $net] getSigType CLOCK
}
set load [ownership_fixture::helper $load_block clkload15 [dict get $load_fixture output] NULL sg13cmos5l_buf_8]
set inv_load [ownership_fixture::helper $load_block clkload16 [dict get $load_fixture output] NULL sg13cmos5l_inv_2]
foreach cell [list $load $inv_load] {
    ownership_fixture::set_property $cell getLocation {1296495 0}
    ownership_fixture::set_property $cell getBBox [[dict get $load_fixture inst] getBBox]
}
set y_port [ownership_fixture::object {name Y direction output function !A tristate_enable {}}]
set inv_lib [ownership_fixture::object [dict create is_buffer 0 is_inverter 1 \
    full_name fixture/inv filename fixture.lib ports [list $a_port $y_port]]]
set ::load_inv_cells [list $inv_lib]
set load_assignment [physical::db_assignment $wrapper_plan $load_block]
foreach name {clkload15 clkload16} {
    check {[dict get $load_assignment owners $name] eq "etpu"} "passive mixed-region load uses a reachable electrical owner"
    check {[dict get $load_assignment load_proofs $name sinks] eq "etpu tiny2"} "load proof retains both real endpoint regions"
    check {[dict get $load_assignment load_proofs $name candidates] eq "etpu shared tiny2"} "load cannot borrow unrelated region slack"
    check {[dict get $load_assignment load_proofs $name origin] eq {1296495 0}} "load ownership never rebases raw CTS insertion"
}
set ::load_inv_cells {}
rejects {physical::db_assignment $wrapper_plan $load_block} "missing load Liberty"
set ::load_inv_cells [list $inv_lib]
ownership_fixture::set_property $y_port function A
rejects {physical::db_assignment $wrapper_plan $load_block} "invalid clock load Liberty"
ownership_fixture::set_property $y_port function !A
ownership_fixture::set_property $y_port tristate_enable A
rejects {physical::db_assignment $wrapper_plan $load_block} "invalid clock load Liberty"
ownership_fixture::set_property $y_port tristate_enable {}
set bad_inv [ownership_fixture::object [dict create is_buffer 0 is_inverter 1 \
    full_name bad_corner/inv filename bad.lib ports [list $a_port $x_port]]]
set ::load_inv_cells [list $inv_lib $bad_inv]
rejects {physical::db_assignment $wrapper_plan $load_block} "invalid clock load Liberty"
set ::load_inv_cells [list $inv_lib]
set inv_output [lindex [$inv_load getITerms] 1]
ownership_fixture::set_property $inv_output getNet [dict get $load_fixture output]
rejects {physical::db_assignment $wrapper_plan $load_block} "CTS load drives logic"
ownership_fixture::set_property $inv_output getNet NULL
set ::ownership_block $load_block
ownership_fixture::group_base $wrapper_plan $load_block
set load_origins [physical::locations]
physical::repair $wrapper_plan
check {[physical::locations] eq $load_origins} "passive load repair changes membership only"
check {[[$load getGroup] getName] eq "physical_etpu"} "passive load receives the proven physical owner"

set diode_lib [ownership_fixture::object [dict create is_buffer 0 is_inverter 0 \
    full_name fixture/antennanp filename fixture.lib ports [list $a_port]]]
set ::diode_lib_cells [list $diode_lib]
set antenna [data_fixture::make $wrapper_plan shared shared 500000 400000]
set antenna_block [dict get $antenna block]
set ::ownership_block $antenna_block
set before_insertion [physical::locations]
set diode [ownership_fixture::cell $antenna_block ANTENNA_1 sg13cmos5l_antennanp]
set diode_pin [ownership_fixture::pin $diode [dict get $antenna output] INPUT]
ownership_fixture::set_property $diode getLocation {408480 657720}
set diode_box [ownership_fixture::object {xMin 408480 yMin 657720 xMax 409920 yMax 661500}]
ownership_fixture::set_property $diode getBBox $diode_box
set diode_assignment [physical::db_assignment $wrapper_plan $antenna_block]
check {[dict get $diode_assignment owners ANTENNA_1] eq "shared"} "antenna protection consumes its real endpoint region"
check {[dict get $diode_assignment diode_proofs ANTENNA_1 origin] eq {408480 657720}} "native insertion location is observed without a location reset"
check {[dict get $diode_assignment data_proofs wire0 sinks] eq "shared"} "passive diode does not become a functional sink region"
set combined [physical::audit_antenna_insertion $before_insertion 500 100]
check {[dict get $combined ANTENNA_1] eq {408480 657720}} "new diode reference is its first native output"
dict for {name origin} $before_insertion {
    check {[dict get $combined $name] eq $origin} "repeated native repair never resets existing references"
}
check {[physical::audit_antenna_insertion $combined 500 100] eq $combined} "unchanged insertion preserves every original reference"
set bad_origins $before_insertion
dict set bad_origins wire0 {0 0}
rejects {physical::audit_antenna_insertion $bad_origins 500 100} "original-input displacement exceeded"
set bad_origins $before_insertion
dict unset bad_origins wire0
rejects {physical::audit_antenna_insertion $bad_origins 500 100} "unexpected antenna insertion"
set ::diode_lib_cells {}
rejects {physical::db_assignment $wrapper_plan $antenna_block} "missing diode Liberty"
set ::diode_lib_cells [list $diode_lib]
ownership_fixture::set_property $diode_lib ports [list $a_port $x_port]
rejects {physical::db_assignment $wrapper_plan $antenna_block} "invalid antenna diode Liberty"
ownership_fixture::set_property $diode_lib ports [list $a_port]
ownership_fixture::set_property $diode_pin getIoType OUTPUT
rejects {physical::db_assignment $wrapper_plan $antenna_block} "invalid antenna diode connection"
ownership_fixture::set_property $diode_pin getIoType INPUT
set diode_net [$diode_pin getNet]
ownership_fixture::set_property $diode_pin getNet NULL
rejects {physical::db_assignment $wrapper_plan $antenna_block} "invalid antenna diode connection"
ownership_fixture::set_property $diode_pin getNet $diode_net
ownership_fixture::set_property $diode getITerms {}
rejects {physical::db_assignment $wrapper_plan $antenna_block} "invalid antenna diode pins"
ownership_fixture::set_property $diode getITerms [list $diode_pin]
set routed_nets {}
foreach {name type wire} {
    data SIGNAL data_wire
    clock CLOCK clock_wire
    power POWER power_wire
    ground GROUND ground_wire
    unrouted SIGNAL NULL
} {
    set net [ownership_fixture::net $name $type]
    ownership_fixture::set_property $net getWire $wire
    lappend routed_nets $net
}
ownership_fixture::set_property $antenna_block getNets $routed_nets
namespace eval odb {
    proc dbWire_destroy {wire} {
        if {[info exists ::ripup_failure]} { error "native wire destruction failed" }
        lappend ::destroyed_wires $wire
    }
}
set ::destroyed_wires {}
physical::ripup_signals
check {$::destroyed_wires eq {data_wire clock_wire}} "re-legalization rips up all old signal/clock wires but never power/ground"
set ::ripup_failure 1
rejects {physical::ripup_signals} "native wire destruction failed"
unset ::ripup_failure
puts "PHYSICAL_DATA_HELPERS_PASS (static API fixture only)"

# SPDX-License-Identifier: Apache-2.0
# Current one-SRAM architecture, not the legacy br_stage capacity experiment.
# The caller serializes plan.json:physical_target into ::physical_plan. No JSON
# parser, shell execution, implicit legacy fallback, or invented pin map here.
set physical_saved_helpers [info exists ::staged_helpers_only]
if {$physical_saved_helpers} { set physical_helpers_value $::staged_helpers_only }
set ::staged_helpers_only 1
source [file join [file dirname [info script]] floorplan.tcl]
if {$physical_saved_helpers} {
    set ::staged_helpers_only $physical_helpers_value
} else {
    unset ::staged_helpers_only
}
unset physical_saved_helpers

namespace eval physical {
    proc fail {message} { error "physical: $message" }

    proc cts_load {name master} {
        return [expr {[regexp {^clkload[0-9]+$} $name] &&
            [regexp {^sg13cmos5l_(inv|buf)_[0-9]+$} $master]}]
    }

    proc hold_delay {name master} {
        return [expr {[regexp {^hold[0-9]+$} $name] &&
            [regexp {^sg13cmos5l_dlygate4sd[123]_1$} $master]}]
    }

    proc antenna_diode {name master} {
        return [expr {[regexp {^ANTENNA_[0-9]+$} $name] && $master eq "sg13cmos5l_antennanp"}]
    }

    proc check_antenna_diode {inst} {
        set pins 0
        foreach pin [$inst getITerms] {
            if {[$pin getSigType] in {POWER GROUND}} { continue }
            set net [$pin getNet]
            if {[$pin getIoType] ne "INPUT" || $net eq "NULL" || [$net getSigType] ni {SIGNAL CLOCK}} {
                fail "invalid antenna diode connection: [$inst getName]"
            }
            incr pins
        }
        if {$pins != 1} { fail "invalid antenna diode pins: [$inst getName]" }
    }

    proc helper {master {name ""}} {
        return [expr {[regexp {^sg13cmos5l_(tiehi|tielo|buf_[0-9]+)$} $master] ||
            [cts_load $name $master] || [hold_delay $name $master] || [antenna_diode $name $master]}]
    }

    # The PDK's three delay masters implement X=A. Repair inserts these at
    # top level, like buffers; require their live signal topology as well.
    proc check_hold_delay {inst} {
        set inputs 0
        set outputs 0
        set input_net ""
        set output_net ""
        foreach pin [$inst getITerms] {
            if {[$pin getSigType] in {POWER GROUND}} { continue }
            set net [$pin getNet]
            if {$net eq "NULL"} { fail "hold delay disconnected: [$inst getName]" }
            if {[$net getSigType] ne "SIGNAL"} { fail "hold delay on non-signal net: [$inst getName]" }
            switch -- [$pin getIoType] {
                INPUT { incr inputs; set input_net $net }
                OUTPUT { incr outputs; set output_net $net }
                default { fail "unexpected hold delay pin: [$inst getName]" }
            }
        }
        if {$inputs != 1 || $outputs != 1} { fail "unexpected hold delay pins: [$inst getName]" }
        if {$input_net eq $output_net} { fail "hold delay shorts its input/output: [$inst getName]" }
    }

    # CTS balances sink capacitance with output-disconnected clock loads.
    # A name alone must not exempt a functional inverter from ownership.
    proc check_cts_load {inst} {
        set inputs 0
        set outputs 0
        foreach pin [$inst getITerms] {
            if {[$pin getSigType] in {POWER GROUND}} { continue }
            set net [$pin getNet]
            switch -- [$pin getIoType] {
                INPUT {
                    if {$net eq "NULL" || [$net getSigType] ne "CLOCK"} {
                        fail "CTS load lacks clock input: [$inst getName]"
                    }
                    incr inputs
                }
                OUTPUT {
                    if {$net ne "NULL"} { fail "CTS load drives logic: [$inst getName]" }
                    incr outputs
                }
                default { fail "unexpected CTS load pin: [$inst getName]" }
            }
        }
        if {$inputs != 1 || $outputs != 1} { fail "unexpected CTS load pins: [$inst getName]" }
    }

    proc finite {value} {
        return [expr {[string is double -strict $value] &&
            ![catch {expr {abs($value) < Inf}} valid] && $valid}]
    }

    proc valid_rect {rect} {
        if {[llength $rect] != 4} { fail "rectangle needs four coordinates" }
        foreach v $rect {
            if {![finite $v]} {
                fail "non-finite rectangle coordinate"
            }
        }
        lassign $rect x0 y0 x1 y1
        if {$x0 >= $x1 || $y0 >= $y1} { fail "empty rectangle" }
    }

    proc halo {plan} {
        lassign [dict get $plan sram_origin] x y
        lassign [dict get $plan sram_size] w h
        set d [dict get $plan sram_halo_um]
        return [list [expr {$x-$d}] [expr {$y-$d}] [expr {$x+$w+$d}] [expr {$y+$h+$d}]]
    }

    proc reserved {plan} {
        lassign [dict get $plan die] x0 y0 x1 y1
        set d [dict get $plan corridor_um]
        return [concat [list \
            [list $x0 $y0 [expr {$x0+$d}] $y1] \
            [list [expr {$x1-$d}] $y0 $x1 $y1] \
            [list $x0 $y0 $x1 [expr {$y0+$d}]] \
            [list $x0 [expr {$y1-$d}] $x1 $y1]] [dict get $plan channels]]
    }

    proc validate {plan} {
        set wrapper [expr {[dict get $plan top] eq "tt_um_protocol_emulator"}]
        if {!$wrapper && [dict get $plan top] ne "br_brick"} { fail "requires current br_brick, not br_stage" }
        set macro_path [expr {$wrapper ? "brick/data_sram/u_macro" : "data_sram/u_macro"}]
        if {[dict get $plan die] ne {0 0 1724.16 710.64}} { fail "wrong fixed die" }
        set parameters [dict get $plan synth_parameters]
        if {[llength $parameters] != 6 ||
            [lindex $parameters 0] ni {HAS_LO=0 HAS_LO=1} ||
            [lindex $parameters 1] ni {HAS_HI=0 HAS_HI=1} ||
            [lrange $parameters 2 end] ne {N_EXT=8 N_LUT=4 N_OUT=8 ACC_W=32}} {
            fail "wrong synthesis parameters: preserve cascade and full-size blocks"
        }
        set d [dict get $plan corridor_um]
        if {![finite $d] || $d <= 0 || $d >= 355.32} { fail "invalid corridor" }
        if {[dict get $plan sram_master] ne "RM_IHPSG13_1P_64x16_c2" ||
            [dict get $plan sram_instance] ne $macro_path ||
            [dict get $plan sram_size] ne {236.8 64.36} || [dict get $plan sram_halo_um] <= 0} {
            fail "wrong SRAM contract"
        }
        # At this SRAM origin, 50 um straps miss the short VDDARRAY! pins.
        if {[dict get $plan pdn_hpitch_um] != 20} { fail "requires characterized 20 um PDN pitch" }
        set limit [dict get $plan max_region_utilization]
        if {$limit <= 0 || $limit > 0.85} { fail "invalid utilization limit" }
        set regions [dict get $plan regions]
        if {[lsort [dict keys $regions]] ne {efpga etpu shared sram tiny0 tiny1 tiny2 tiny3}} {
            fail "requires four tiny CPUs, shared fetch, one eFPGA/SRAM/eTPU"
        }
        for {set t 0} {$t < 4} {incr t} {
            set expected [list [format {cpu/u_core/g_nib[%d]} [expr {2*$t}]] \
                               [format {cpu/u_core/g_nib[%d]} [expr {2*$t+1}]]]
            if {[dict get $regions tiny$t prefixes] ne $expected} { fail "wrong nibble pair tiny$t" }
        }
        foreach {name prefixes} {shared cpu efpga {fabric efpga_memory} sram {data_sram cpu_memory sram_arbiter} etpu accelerator} {
            if {[dict get $regions $name prefixes] ne $prefixes} { fail "wrong $name ownership" }
        }
        set inner [list $d $d [expr {1724.16-$d}] [expr {710.64-$d}]]
        dict for {name spec} $regions {
            set box [dict get $spec rect]
            valid_rect $box
            if {![staged::contained $inner $box]} { fail "$name invades perimeter corridor" }
            dict for {other other_spec} $regions {
                if {[string compare $name $other] < 0 && [staged::intersects $box [dict get $other_spec rect]]} {
                    fail "$name overlaps $other"
                }
            }
        }
        foreach box [reserved $plan] {
            valid_rect $box
            if {![staged::contained [dict get $plan die] $box]} { fail "reserved space outside die" }
            dict for {name spec} $regions {
                if {[staged::intersects $box [dict get $spec rect]]} { fail "$name invades routing channel" }
            }
        }
        # U path: 0 NW -> 1 NE -> 2 SE -> 3 SW, not numeric row-major order.
        foreach {a b axis} {tiny0 tiny1 x tiny3 tiny2 x tiny3 tiny0 y tiny2 tiny1 y} {
            lassign [dict get $regions $a rect] ax ay bx by
            lassign [dict get $regions $b rect] cx cy dx dy
            if {($axis eq "x" && ($bx >= $cx || $ay != $cy || $by != $dy)) ||
                ($axis eq "y" && ($by >= $cy || $ax != $cx || $bx != $dx))} { fail "not a U: $a/$b" }
        }
        foreach west {efpga sram shared} {
            if {[lindex [dict get $regions $west rect] 2] >= [lindex [dict get $regions tiny0 rect] 0]} {
                fail "$west is not west of the U"
            }
        }
        if {[lindex [dict get $regions etpu rect] 0] <= [lindex [dict get $regions tiny1 rect] 2]} {
            fail "eTPU is not east of the U"
        }
        if {![staged::contained [dict get $regions sram rect] [halo $plan]]} { fail "SRAM halo outside region" }
        return $plan
    }

    # Longest hierarchy prefix wins: nibble cells must never fall into shared
    # fetch just because both live below cpu. Matching is at a path boundary.
    proc owner {plan name} {
        set name [staged::normalized $name]
        if {[dict get $plan top] eq "tt_um_protocol_emulator"} {
            # Mapped wrapper/brick glue has no child hierarchy. Do not turn an
            # unknown child module into shared logic via a blanket prefix.
            if {[regexp {^_[0-9]+_$} $name]} { return shared }
            if {[regexp {^brick/_[0-9]+_$} $name]} { return sram }
            if {[staged::belongs $name {brick/g_sram_host/host_memory}]} { return sram }
            if {![string match "brick/*" $name]} { return "" }
            set name [string range $name 6 end]
        }
        set result ""
        set length -1
        dict for {region spec} [dict get $plan regions] {
            foreach prefix [dict get $spec prefixes] {
                if {[staged::belongs $name [list $prefix]] && [string length $prefix] > $length} {
                    set result $region
                    set length [string length $prefix]
                }
            }
        }
        return $result
    }

    proc required_prefixes {{plan ""}} {
        set result {cpu/u_core/u_imem cpu_memory fabric efpga_memory sram_arbiter accelerator/port accelerator/matrix}
        for {set i 0} {$i < 8} {incr i} { lappend result [format {cpu/u_core/g_nib[%d]} $i] }
        # LUTs are generate statements inside br_efpga, not module instances;
        # synthesis may erase their generate names. N_LUT=4 is instead checked
        # in the synthesis contract and RTL capacity bench, never inferred from
        # arbitrary mapped-cell name counts.
        if {$plan ne "" && [dict get $plan top] eq "tt_um_protocol_emulator"} {
            set result [lmap prefix $result { string cat brick/ $prefix }]
            lappend result brick/g_sram_host/host_memory
        }
        return $result
    }

    # Inventory is plain Tcl data, allowing the exact production classifier to
    # be tested without claiming a mocked OpenDB is a placement result.
    # Entry: name, master, isBlock, master width/height in microns.
    proc inventory {plan entries} {
        validate $plan
        set seen {}
        set srams 0
        set owners {}
        foreach entry $entries {
            lassign $entry name master block width height
            set n [staged::normalized $name]
            set hardware_name $n
            if {[dict get $plan top] eq "tt_um_protocol_emulator" && [string match "brick/*" $n]} {
                set hardware_name [string range $n 6 end]
            }
            if {[regexp {(^|/)(cache|g_bridge\[[0-9]+\]|g_etpu\[[0-9]+\])(/|$)} $hardware_name] ||
                [regexp {^cpu/u_core/g_nib\[([0-9]+)\]/} $hardware_name -> i] && $i >= 8 ||
                [regexp {^fabric/g_lut\[([0-9]+)\]/} $hardware_name -> i] && $i >= 4} {
                fail "legacy or excess hardware: $name"
            }
            set region [owner $plan $name]
            if {$block} {
                if {$master ne [dict get $plan sram_master] || $n ne [dict get $plan sram_instance]} {
                    fail "unexpected hard macro: $name ($master)"
                }
                lassign [dict get $plan sram_size] w h
                if {abs($width-$w) > 0.001 || abs($height-$h) > 0.001} { fail "SRAM dimensions disagree with LEF" }
                incr srams
            } else {
                foreach prefix [required_prefixes $plan] {
                    if {[staged::belongs $n [list $prefix]] && ![helper $master $name]} { dict set seen $prefix 1 }
                }
            }
            if {$region eq ""} {
                if {![helper $master $name] || $block} { fail "unowned logic: $name ($master)" }
                set region shared
            }
            dict set owners $name $region
        }
        if {$srams != 1} { fail "expected exactly one SRAM, found $srams" }
        foreach prefix [required_prefixes $plan] {
            if {![dict exists $seen $prefix]} { fail "missing live hierarchy: $prefix" }
        }
        return $owners
    }

    proc db_inventory {block} {
        set dbu [$block getDbUnitsPerMicron]
        set entries {}
        foreach inst [$block getInsts] {
            set m [$inst getMaster]
            if {[cts_load [$inst getName] [$m getName]]} { check_cts_load $inst }
            if {[hold_delay [$inst getName] [$m getName]]} { check_hold_delay $inst }
            if {[antenna_diode [$inst getName] [$m getName]]} { check_antenna_diode $inst }
            lappend entries [list [$inst getName] [$m getName] [$m isBlock] \
                [expr {double([$m getWidth])/$dbu}] [expr {double([$m getHeight])/$dbu}]]
        }
        return $entries
    }

    # Only transparent, electrically checked cells participate in ownership
    # tracing. Hierarchy remains authoritative for every functional endpoint.
    proc db_topology {block} {
        set kinds {}
        set links {}
        foreach inst [$block getInsts] {
            set name [$inst getName]
            set master [[$inst getMaster] getName]
            if {[antenna_diode $name $master]} {
                check_antenna_diode $inst
                set input ""
                foreach pin [$inst getITerms] {
                    if {[$pin getSigType] ni {POWER GROUND}} { set input [$pin getNet] }
                }
                dict set kinds $name diode
                dict set links $name [list $input NULL]
                continue
            } elseif {[cts_load $name $master]} {
                check_cts_load $inst
                set kind load
            } elseif {[hold_delay $name $master]} {
                check_hold_delay $inst
                set kind hold
            } elseif {[regexp {^sg13cmos5l_buf_[0-9]+$} $master]} {
                set kind buffer
            } else {
                continue
            }
            set pins {}
            foreach pin [$inst getITerms] {
                if {[$pin getSigType] in {POWER GROUND}} { continue }
                dict lappend pins [$pin getIoType] [$pin getNet]
            }
            if {[lsort [dict keys $pins]] ne {INPUT OUTPUT} ||
                [llength [dict get $pins INPUT]] != 1 || [llength [dict get $pins OUTPUT]] != 1} {
                fail "ambiguous helper pins: $name"
            }
            set input [lindex [dict get $pins INPUT] 0]
            set output [lindex [dict get $pins OUTPUT] 0]
            if {$input eq "NULL" || ($kind ne "load" && $output eq "NULL")} {
                fail "unconnected helper: $name"
            }
            if {$kind ne "load"} {
                if {$input eq $output} { fail "helper cycle: $name" }
                set type [$input getSigType]
                if {$type ni {CLOCK SIGNAL} || [$output getSigType] ne $type} {
                    fail "inconsistent helper net types: $name"
                }
                if {$kind eq "buffer" && $type eq "CLOCK"} { set kind clock }
            }
            dict set kinds $name $kind
            dict set links $name [list $input $output]
        }
        return [dict create kinds $kinds links $links]
    }

    # Check both sides of every traversed net. A multiple-driver net is not a
    # license to guess an owner; top-level outputs are explicit shared sinks.
    proc net_endpoints {net} {
        set drivers {}
        set sinks {}
        foreach pin [$net getITerms] {
            if {[$pin getSigType] in {POWER GROUND}} { continue }
            set name [[$pin getInst] getName]
            switch -- [$pin getIoType] {
                OUTPUT { lappend drivers [list cell $name] }
                INPUT { lappend sinks [list cell $name] }
                default { fail "ambiguous net direction: [$net getName]" }
            }
        }
        foreach pin [$net getBTerms] {
            switch -- [$pin getIoType] {
                INPUT { lappend drivers [list port [$pin getName]] }
                OUTPUT { lappend sinks [list port [$pin getName]] }
                default { fail "ambiguous port direction: [$net getName]" }
            }
        }
        if {[llength $drivers] != 1} { fail "ambiguous or unconnected driver: [$net getName]" }
        return [list $drivers $sinks]
    }

    proc trace_regions {net direction topology owners visiting memo_name} {
        upvar 1 $memo_name memo
        set key [list [$net getName] $direction]
        if {$key in $visiting} { fail "helper cycle: [$net getName]" }
        if {[dict exists $memo $key]} { return [dict get $memo $key] }
        lappend visiting $key
        lassign [net_endpoints $net] drivers sinks
        set endpoints [expr {$direction eq "sink" ? $sinks : $drivers}]
        set regions {}
        foreach endpoint $endpoints {
            lassign $endpoint type name
            if {$type eq "port"} {
                lappend regions shared
                continue
            }
            if {![dict exists $topology kinds $name]} {
                lappend regions [dict get $owners $name]
                continue
            }
            set kind [dict get $topology kinds $name]
            if {$kind eq "diode"} {
                if {$direction ne "sink"} { fail "antenna diode drives net: $name" }
                continue
            }
            if {$kind eq "load"} {
                if {$direction ne "sink"} { fail "clock load drives net: $name" }
                continue
            }
            lassign [dict get $topology links $name] input output
            set next [expr {$direction eq "sink" ? $output : $input}]
            if {[$next getSigType] ne [$net getSigType]} { fail "helper changes net type: $name" }
            set regions [concat $regions [trace_regions $next $direction $topology $owners $visiting memo]]
        }
        if {![llength $regions]} { fail "unconnected real $direction: [$net getName]" }
        set regions [lsort -unique $regions]
        dict set memo $key $regions
        return $regions
    }

    proc helper_views {master kind} {
        set cells [get_lib_cells -quiet */$master]
        if {![llength $cells]} { fail "missing $kind Liberty: $master" }
        set views {}
        foreach cell $cells {
            set ports {}
            set iterator [$cell liberty_port_iterator]
            while {[$iterator has_next]} {
                set port [$iterator next]
                lappend ports [list [get_property $port name] [get_property $port direction] \
                    [$port function] [$port tristate_enable]]
            }
            $iterator finish
            if {$kind eq "diode"} {
                if {[get_property $cell is_buffer] || [get_property $cell is_inverter] ||
                    $ports ne {{A input {} {}}}} { fail "invalid antenna diode Liberty: $master" }
            } elseif {$kind eq "load"} {
                set buffer [expr {[get_property $cell is_buffer] && ![get_property $cell is_inverter] &&
                    [lsort $ports] eq {{A input {} {}} {X output A {}}}}]
                set inverter [expr {![get_property $cell is_buffer] && [get_property $cell is_inverter] &&
                    [lsort $ports] eq {{A input {} {}} {Y output !A {}}}}]
                if {!$buffer && !$inverter} { fail "invalid clock load Liberty: $master" }
            } elseif {![get_property $cell is_buffer] || [get_property $cell is_inverter] ||
                [lsort $ports] ne {{A input {} {}} {X output A {}}}} {
                fail "nontransparent buffer helper: $master"
            }
            lappend views [list [get_property $cell full_name] [get_property $cell filename]]
        }
        return $views
    }

    # Functional hierarchy never moves. A local buffer belongs to its
    # real endpoint region; a cross-region link may also use shared routing
    # infrastructure. Select a reachable electrical owner, not arbitrary spare
    # space. No instance location or displacement reference is changed here.
    proc data_region {plan block inst candidates rows x_limit y_limit} {
        foreach limit [list $x_limit $y_limit] {
            if {![finite $limit] || $limit <= 0} { fail "invalid helper displacement limit" }
        }
        set dbu [$block getDbUnitsPerMicron]
        if {$dbu <= 0} { fail "invalid helper database units" }
        lassign [staged::rect_list [$inst getBBox]] ix0 iy0 ix1 iy1
        set best Inf
        set selected ""
        foreach candidate [lsort -unique $candidates] {
            lassign [db_box [dict get $plan regions $candidate rect] $dbu] x0 y0 x1 y1
            # A continuous rectangle can be reachable while its last complete
            # placement row is not. Test actual site origins, without moving
            # the helper or treating the nearest site as a new origin.
            foreach row $rows {
                lassign $row rx0 ry0 rx1 ry1 pitch height
                if {$iy1-$iy0 != $height || $ry0 < $y0 || $ry1 > $y1} { continue }
                set first [expr {$rx0+ceil(double(max($rx0,$x0)-$rx0)/$pitch)*$pitch}]
                set last [expr {$rx0+floor(double(min($rx1,$x1)-($ix1-$ix0)-$rx0)/$pitch)*$pitch}]
                if {$first > $last} { continue }
                set nearest [expr {$rx0+round(double($ix0-$rx0)/$pitch)*$pitch}]
                set nx [expr {max($first,min($last,$nearest))}]
                set dx [expr {abs($nx-$ix0)}]
                set dy [expr {abs($ry0-$iy0)}]
                if {$dx > $x_limit*$dbu || $dy > $y_limit*$dbu} { continue }
                set distance [expr {double($dx)*$dx+double($dy)*$dy}]
                if {$distance < $best} { set best $distance; set selected $candidate }
            }
        }
        if {$selected eq ""} { fail "no reachable electrical owner: [$inst getName] candidates=$candidates" }
        return $selected
    }

    proc db_assignment {plan block} {
        set owners [inventory $plan [db_inventory $block]]
        set topology [db_topology $block]
        set movable {}
        set proofs [dict create buffer {} clock {} load {} diode {}]
        set views {}
        set memo {}
        set rows {}
        if {[dict get $plan top] eq "tt_um_protocol_emulator" ||
            "diode" in [dict values [dict get $topology kinds]]} {
            foreach row [$block getRows] {
                set site [$row getSite]
                set pitch [$site getWidth]
                set height [$site getHeight]
                if {$pitch <= 0 || $height <= 0} { fail "invalid helper row site" }
                lappend rows [concat [staged::rect_list [$row getBBox]] [list $pitch $height]]
            }
        }
        dict for {name kind} [dict get $topology kinds] {
            if {[owner $plan $name] ne ""} { continue }
            if {$kind eq "diode" || ($kind in {buffer clock load} && [dict get $plan top] eq "tt_um_protocol_emulator")} {
                set inst [$block findInst $name]
                set master [[$inst getMaster] getName]
                if {![dict exists $views $master]} {
                    dict set views $master [helper_views $master [expr {$kind in {diode load} ? $kind : "buffer"}]]
                }
                lassign [dict get $topology links $name] input output
                set sources [trace_regions $input source $topology $owners {} memo]
                # Passive clock loads share their driving subnet's real
                # endpoints; a mixed subnet does not imply fetch ownership.
                set sink_net [expr {$kind in {diode load} ? $input : $output}]
                set sinks [trace_regions $sink_net sink $topology $owners {} memo]
                set candidates [lsort -unique [concat $sources $sinks]]
                if {[llength $candidates] > 1} {
                    set candidates [lsort -unique [concat $candidates {shared}]]
                }
                set region [data_region $plan $block $inst $candidates $rows \
                    $::env(PL_MAX_DISPLACEMENT_X) $::env(PL_MAX_DISPLACEMENT_Y)]
                dict set owners $name $region
                dict set movable $name 1
                dict set proofs $kind $name [dict create sources $sources sinks $sinks \
                    candidates $candidates selected $region origin [$inst getLocation] \
                    bbox [staged::rect_list [$inst getBBox]] views [dict get $views $master]]
                continue
            }
            if {$kind ni {clock load hold}} { continue }
            lassign [dict get $topology links $name] input output
            # Even a locally terminating branch must have a connected,
            # unambiguous source. Trace loads via their driving clock subnet.
            trace_regions $input source $topology $owners {} memo
            set net [expr {$kind eq "load" ? $input : $output}]
            set regions [trace_regions $net sink $topology $owners {} memo]
            set region shared
            if {[llength $regions] == 1} { set region [lindex $regions 0] }
            dict set owners $name $region
            dict set movable $name 1
        }
        return [dict create owners $owners movable $movable \
                    data_proofs [dict get $proofs buffer] clock_proofs [dict get $proofs clock] \
                    load_proofs [dict get $proofs load] diode_proofs [dict get $proofs diode]]
    }

    proc record_input {plan path origins} {
        set assignment [db_assignment $plan [ord::get_db_block]]
        set channel [open $path a]
        try {
            puts $channel [dict create origins $origins observed_locations [locations] assignment $assignment]
        } finally {
            close $channel
        }
    }

    proc db_box {box dbu} {
        set result {}
        foreach v $box { lappend result [expr {int(round($v*$dbu))}] }
        return $result
    }

    proc apply {plan} {
        validate $plan
        set block [ord::get_db_block]
        set dbu [$block getDbUnitsPerMicron]
        if {[staged::rect_list [$block getDieArea]] ne [db_box [dict get $plan die] $dbu]} { fail "actual die differs" }
        if {![llength [$block getRows]]} { fail "no placement rows" }
        set owners [dict get [db_assignment $plan $block] owners]
        dict for {name spec} [dict get $plan regions] {
            set box [db_box [dict get $spec rect] $dbu]
            if {![staged::contained [staged::rect_list [$block getCoreArea]] $box]} { fail "$name outside actual row core" }
            if {[$block findRegion physical_$name] ne "NULL"} { fail "already applied: $name" }
            set region [odb::dbRegion_create $block physical_$name]
            $region setRegionType EXCLUSIVE
            odb::dbBox_create $region {*}$box
            set group [odb::dbGroup_create $block physical_$name]
            $region addGroup $group
        }
        foreach inst [$block getInsts] {
            set region [dict get $owners [$inst getName]]
            if {[[$inst getMaster] isBlock]} {
                $inst setOrient R0
                $inst setLocation {*}[db_box [dict get $plan sram_origin] $dbu]
                $inst setPlacementStatus FIRM
            } else {
                [$block findGroup physical_$region] addInst $inst
            }
        }
        # Hard placement blockages, not metal obstructions: routing may use the
        # perimeter, inter-tiny-CPU gaps and the SRAM signal-access halo.
        foreach box [concat [reserved $plan] [list [halo $plan]]] {
            odb::dbBlockage_create $block {*}[db_box $box $dbu]
        }
        capacity $plan $block
        puts "PHYSICAL_CONSTRAINTS_APPLIED tiny_cpus=4 nibbles=8 srams=1 efpgas=1 etpus=1 corridor_um=[dict get $plan corridor_um]"
    }

    proc capacity {plan block} {
        set dbu [$block getDbUnitsPerMicron]
        dict for {name spec} [dict get $plan regions] {
            set group [$block findGroup physical_$name]
            if {$group eq "NULL"} { fail "missing fence $name" }
            set area 0.0
            foreach inst [$group getInsts] {
                set m [$inst getMaster]
                set area [expr {$area + double([$m getWidth])*[$m getHeight]}]
            }
            set obstacles {}
            if {$name eq "sram"} { lappend obstacles [db_box [halo $plan] $dbu] }
            set available [staged::row_area $block [db_box [dict get $spec rect] $dbu] $obstacles]
            if {$available <= 0} { fail "no row capacity: $name" }
            set util [expr {$area/$available}]
            puts [format "PHYSICAL_CAPACITY %s cells_um2=%.3f row_um2=%.3f utilization=%.4f" $name \
                [expr {$area/$dbu/$dbu}] [expr {$available/$dbu/$dbu}] $util]
            if {$util > [dict get $plan max_region_utilization]} { fail "overfull $name: $util" }
        }
    }

    proc repair {plan} {
        set block [ord::get_db_block]
        set assignment [db_assignment $plan $block]
        set owners [dict get $assignment owners]
        foreach inst [$block getInsts] {
            if {[[$inst getMaster] isBlock]} { continue }
            set group [$inst getGroup]
            set expected [$block findGroup physical_[dict get $owners [$inst getName]]]
            if {$expected eq "NULL"} { fail "missing repair fence" }
            if {$group eq "NULL"} {
                if {![helper [[$inst getMaster] getName] [$inst getName]]} { fail "ungrouped non-helper: [$inst getName]" }
                $expected addInst $inst
            } elseif {$group ne $expected} {
                if {![dict exists $assignment movable [$inst getName]] ||
                    [$group getName] ni [lmap region [dict keys [dict get $plan regions]] { string cat physical_ $region }]} {
                    fail "wrong group: [$inst getName]"
                }
                puts "PHYSICAL_HELPER_MOVE [$inst getName] [$group getName] -> [$expected getName]"
                $group removeInst $inst
                $expected addInst $inst
            }
        }
        capacity $plan $block
    }

    proc locations {} {
        set result {}
        foreach inst [[ord::get_db_block] getInsts] {
            dict set result [$inst getName] [$inst getLocation]
        }
        return $result
    }

    proc audit_unchanged {origins} {
        set current [locations]
        if {[dict size $current] != [dict size $origins]} {
            fail "zero-insertion antenna repair changed the instance inventory"
        }
        dict for {name origin} $origins {
            if {![dict exists $current $name] || [dict get $current $name] ne $origin} {
                fail "zero-insertion antenna repair moved or replaced $name"
            }
        }
        puts "PHYSICAL_UNCHANGED_OK instances=[dict size $origins]"
    }

    proc audit_displacement {origins x_limit y_limit} {
        foreach limit [list $x_limit $y_limit] {
            if {![finite $limit] || $limit <= 0} { fail "invalid displacement limit" }
        }
        set block [ord::get_db_block]
        set dbu [$block getDbUnitsPerMicron]
        if {$dbu <= 0 || [dict size $origins] != [llength [$block getInsts]]} {
            fail "legalization changed the instance inventory"
        }
        set max_x 0
        set max_y 0
        foreach inst [$block getInsts] {
            set name [$inst getName]
            if {![dict exists $origins $name]} { fail "new legalization instance: $name" }
            lassign [dict get $origins $name] x y
            lassign [$inst getLocation] nx ny
            set dx [expr {abs($nx-$x)}]
            set dy [expr {abs($ny-$y)}]
            if {$dx > $x_limit*$dbu || $dy > $y_limit*$dbu} {
                fail "original-input displacement exceeded: $name dx_um=[expr {double($dx)/$dbu}] dy_um=[expr {double($dy)/$dbu}] limits_um=$x_limit,$y_limit"
            }
            set max_x [expr {max($max_x,$dx)}]
            set max_y [expr {max($max_y,$dy)}]
        }
        puts "PHYSICAL_DISPLACEMENT_OK max_x_um=[expr {double($max_x)/$dbu}] max_y_um=[expr {double($max_y)/$dbu}] limits_um=$x_limit,$y_limit"
    }

    # Re-legalizing after detailed routing invalidates all incident wires,
    # not just the new diode's net. Rebuild signal/clock routing, never PG.
    proc ripup_signals {} {
        set count 0
        foreach net [[ord::get_db_block] getNets] {
            if {[$net getSigType] in {POWER GROUND}} { continue }
            set wire [$net getWire]
            if {$wire eq "NULL"} { continue }
            odb::dbWire_destroy $wire
            incr count
        }
        puts "PHYSICAL_SIGNAL_RIPUP wires=$count (power/ground untouched)"
    }

    proc audit_antenna_insertion {origins x_limit y_limit} {
        set combined $origins
        set added 0
        foreach inst [[ord::get_db_block] getInsts] {
            set name [$inst getName]
            if {[dict exists $origins $name]} { continue }
            if {![antenna_diode $name [[$inst getMaster] getName]]} {
                fail "unexpected antenna insertion: $name"
            }
            check_antenna_diode $inst
            dict set combined $name [$inst getLocation]
            incr added
        }
        # Existing instances retain their pre-insertion origins. New diode
        # coordinates are observed, never changed, before staged legalization.
        audit_displacement $combined $x_limit $y_limit
        puts "PHYSICAL_ANTENNA_INSERTION_OK new_diodes=$added (new origins are first observed insertion outputs)"
        return $combined
    }

    proc require_zero_pdn {metrics} {
        foreach key {design__power_grid_violation__count design__power_grid_violation__count__net:VPWR design__power_grid_violation__count__net:VGND} {
            if {![dict exists $metrics $key]} { fail "missing PDN metric: $key" }
        }
        dict for {key value} $metrics {
            if {[string match design__power_grid_violation__count* $key] && (![finite $value] || $value != 0)} {
                fail "STOP: PDN violation or invalid metric: $key=$value"
            }
        }
    }

    proc require_zero_placement {metrics} {
        if {![dict exists $metrics design__violations]} { fail "missing placement checker metric" }
        set value [dict get $metrics design__violations]
        if {![finite $value] || $value != 0} { fail "STOP: placement violations=$value" }
        dict for {key value} $metrics {
            if {[regexp -nocase {(overlap|padding).*count$} $key] && (![finite $value] || $value != 0)} {
                fail "STOP: placement violations $key=$value"
            }
        }
    }

    proc audit {plan metrics} {
        require_zero_pdn $metrics
        require_zero_placement $metrics
        audit_outlines $plan
    }

    # Metric gates run on fresh LibreLane step results. The database audit also
    # runs inside each tool invocation, before views are accepted by the flow.
    proc audit_outlines {plan} {
        set block [ord::get_db_block]
        set dbu [$block getDbUnitsPerMicron]
        set owners [dict get [db_assignment $plan $block] owners]
        foreach inst [$block getInsts] {
            if {[$inst getPlacementStatus] ni {PLACED FIRM LOCKED}} { fail "unplaced: [$inst getName]" }
            set name [dict get $owners [$inst getName]]
            set box [staged::rect_list [$inst getBBox]]
            if {![staged::contained [db_box [dict get $plan regions $name rect] $dbu] $box]} {
                fail "placed outline escapes $name: [$inst getName]"
            }
            if {[[$inst getMaster] isBlock]} {
                lassign [dict get $plan sram_origin] x y
                lassign [dict get $plan sram_size] w h
                if {[$inst getOrient] ne "R0" || $box ne [db_box [list $x $y [expr {$x+$w}] [expr {$y+$h}]] $dbu]} {
                    fail "SRAM moved or rotated"
                }
            } else {
                set group [$inst getGroup]
                if {$group eq "NULL" || [$group getName] ne "physical_$name"} { fail "placed group mismatch" }
                if {[staged::intersects $box [db_box [halo $plan] $dbu]]} { fail "cell in SRAM halo" }
            }
        }
        capacity $plan $block
        puts "PHYSICAL_OUTLINES_OK (geometry only; metric gates run separately, NOT signoff)"
    }
}

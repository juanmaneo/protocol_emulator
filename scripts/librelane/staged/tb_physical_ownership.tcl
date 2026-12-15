# SPDX-License-Identifier: Apache-2.0
# OpenDB-boundary fixtures: production assignment and repair run unchanged.
namespace eval ownership_fixture {
    variable objects {}
    variable serial 0

    proc object {properties} {
        variable objects
        variable serial
        set handle ::ownership_fixture::object[incr serial]
        dict set objects $handle $properties
        interp alias {} $handle {} ::ownership_fixture::dispatch $handle
        return $handle
    }

    proc dispatch {handle method args} {
        variable objects
        switch -- $method {
            addInst {
                set inst [lindex $args 0]
                if {[$inst getGroup] ne "NULL"} { error "addInst without removal" }
                dict set objects $inst getGroup $handle
                dict set objects $handle getInsts [concat [dict get $objects $handle getInsts] [list $inst]]
                return
            }
            removeInst {
                set inst [lindex $args 0]
                set members [dict get $objects $handle getInsts]
                set index [lsearch -exact $members $inst]
                if {$index < 0} { error "removeInst from wrong group" }
                dict set objects $handle getInsts [lreplace $members $index $index]
                dict set objects $inst getGroup NULL
                return
            }
            findGroup { return [dict get $objects $handle groups [lindex $args 0]] }
            findInst {
                foreach inst [$handle getInsts] {
                    if {[$inst getName] eq [lindex $args 0]} { return $inst }
                }
                return NULL
            }
            liberty_port_iterator {
                return [object [dict create ports [$handle ports] index 0]]
            }
            has_next { return [expr {[$handle index] < [llength [$handle ports]]}] }
            next {
                set index [$handle index]
                dict set objects $handle index [expr {$index+1}]
                return [lindex [$handle ports] $index]
            }
            finish { return }
            default { return [dict get $objects $handle $method] }
        }
    }

    proc set_property {handle method value} {
        variable objects
        dict set objects $handle $method $value
    }

    proc append_property {handle method value} {
        set_property $handle $method [concat [$handle $method] [list $value]]
    }

    proc net {name {type CLOCK}} {
        return [object [dict create getName $name getSigType $type getITerms {} getBTerms {}]]
    }

    proc port {wire name direction} {
        set pin [object [dict create getName $name getIoType $direction]]
        append_property $wire getBTerms $pin
        return $pin
    }

    proc pin {inst wire direction} {
        set pin [object [dict create getInst $inst getNet $wire getIoType $direction getSigType SIGNAL]]
        append_property $inst getITerms $pin
        if {$wire ne "NULL"} { append_property $wire getITerms $pin }
        return $pin
    }

    proc cell {block name master {macro 0}} {
        set view [object [dict create getName $master isBlock $macro getWidth 1920 getHeight 3780]]
        if {$macro} {
            set_property $view getWidth 236800
            set_property $view getHeight 64360
        }
        set bbox [object [dict create xMin 500000 yMin 400000 xMax 501920 yMax 403780]]
        set inst [object [dict create getName $name getMaster $view getITerms {} getGroup NULL \
            getLocation {500000 400000} getBBox $bbox]]
        append_property $block getInsts $inst
        return $inst
    }

    proc helper {block name input output {master sg13cmos5l_buf_4}} {
        set inst [cell $block $name $master]
        pin $inst $input INPUT
        pin $inst $output OUTPUT
        return $inst
    }

    proc base {plan} {
        set block [object [dict create getDbUnitsPerMicron 1000 getInsts {} getRows {} fixture_plan $plan]]
        foreach prefix [physical::required_prefixes $plan] {
            cell $block $prefix/reg_q sg13cmos5l_dfrbp_1
        }
        cell $block [dict get $plan sram_instance] RM_IHPSG13_1P_64x16_c2 1
        dict for {region spec} [dict get $plan regions] {
            set group [object [dict create getName physical_$region getInsts {}]]
            variable objects
            dict set objects $block groups physical_$region $group
            lassign [physical::db_box [dict get $spec rect] 1000] x0 y0 x1 y1
            set box [object [dict create xMin $x0 yMin $y0 xMax $x1 yMax [expr {$y0+3780}]]]
            set site [object [dict create getWidth 480 getHeight 3780]]
            set row [object [dict create getBBox $box getSite $site getSiteCount [expr {($x1-$x0)/480}]]]
            append_property $block getRows $row
        }
        return $block
    }

    proc sink {block wire region {direction INPUT}} {
        variable serial
        set local_plan [$block fixture_plan]
        set prefix [lindex [dict get $local_plan regions $region prefixes] 0]
        if {[dict get $local_plan top] eq "tt_um_protocol_emulator"} { set prefix brick/$prefix }
        set inst [cell $block $prefix/sink$serial sg13cmos5l_dfrbp_1]
        pin $inst $wire $direction
        return $inst
    }

    proc local {plan} {
        set block [base $plan]
        set root [net root]
        port $root clk INPUT
        set trunk [net trunk]
        set leaf [net leaf]
        set branch [helper $block clkbuf_0 $root $trunk]
        set buffer [helper $block clkbuf_1 $trunk $leaf]
        set load [helper $block clkload0 $leaf NULL]
        set inverter [helper $block clkload1 $leaf NULL sg13cmos5l_inv_2]
        set sink [sink $block $leaf tiny2]
        return [dict create block $block root $root trunk $trunk leaf $leaf branch $branch buffer $buffer load $load inverter $inverter sink $sink]
    }

    proc group_base {plan block} {
        set owners [physical::inventory $plan [physical::db_inventory $block]]
        foreach inst [$block getInsts] {
            if {[[$inst getMaster] isBlock]} { continue }
            [$block findGroup physical_[dict get $owners [$inst getName]]] addInst $inst
        }
    }
}

# The assertions use the same public DB entry points as placement/CTS wrappers.
set fixture [ownership_fixture::local $plan]
set block [dict get $fixture block]
set assignment [physical::db_assignment $plan $block]
foreach name {clkbuf_0 clkbuf_1 clkload0 clkload1} {
    check {[dict get $assignment owners $name] eq "tiny2"} "local clock branch and loads follow real sinks"
}
check {[dict size [dict get $assignment owners]] == [llength [$block getInsts]]} "every instance counted exactly once"
set mixed [ownership_fixture::sink $block [dict get $fixture trunk] tiny1]
ownership_fixture::helper $block clkload2 [dict get $fixture trunk] NULL
set assignment [physical::db_assignment $plan $block]
check {[dict get $assignment owners clkbuf_0] eq "shared"} "cross-region clock trunk remains shared"
check {[dict get $assignment owners clkbuf_1] eq "tiny2"} "local descendant remains local under shared trunk"
check {[dict get $assignment owners clkload0] eq "tiny2"} "dummy load follows its own subnet, not shared ancestor"
check {[dict get $assignment owners clkload2] eq "shared"} "dummy load on mixed-region subnet remains shared"

set block [ownership_fixture::base $plan]
set source [ownership_fixture::net data_source SIGNAL]
ownership_fixture::sink $block $source shared OUTPUT
set first [ownership_fixture::net data_first SIGNAL]
set last [ownership_fixture::net data_last SIGNAL]
set output [ownership_fixture::net data_output SIGNAL]
ownership_fixture::helper $block hold0 $source $first sg13cmos5l_dlygate4sd3_1
set data_buffer [ownership_fixture::helper $block data_buffer $first $last]
ownership_fixture::helper $block hold1 $last $output sg13cmos5l_dlygate4sd1_1
set sink [ownership_fixture::sink $block $output tiny3]
set assignment [physical::db_assignment $plan $block]
foreach name {hold0 hold1} {
    check {[dict get $assignment owners $name] eq "tiny3"} "hold chain traces through data buffer to one destination"
}
check {[dict get $assignment owners data_buffer] eq "shared" && ![dict exists $assignment movable data_buffer]} "ordinary data buffer never reassigned"
ownership_fixture::port $output output OUTPUT
set assignment [physical::db_assignment $plan $block]
check {[dict get $assignment owners hold0] eq "shared"} "port-facing hold chain remains shared"
check {[dict get $assignment owners hold1] eq "shared"} "mixed port and local hold destinations remain shared"

set fixture [ownership_fixture::local $plan]
set block [dict get $fixture block]
set branch [dict get $fixture branch]
set old_name [$branch getName]
ownership_fixture::set_property $branch getName cpu/u_core/g_nib\[0\]/clock_buffer
set assignment [physical::db_assignment $plan $block]
check {[dict get $assignment owners [$branch getName]] eq "tiny0" && ![dict exists $assignment movable [$branch getName]]} "hierarchy ownership is authoritative even for clock buffers"
ownership_fixture::set_property $branch getName $old_name

# Multiple drivers, ambiguous directions, missing sources/sinks, cycles and net
# type changes must fail, never silently select shared or partially move cells.
set root [dict get $fixture root]
set port [lindex [$root getBTerms] 0]
ownership_fixture::port $root duplicate INPUT
rejects {physical::db_assignment $plan $block} "ambiguous or unconnected driver"
ownership_fixture::set_property $root getBTerms [list $port]
ownership_fixture::set_property $port getIoType INOUT
rejects {physical::db_assignment $plan $block} "ambiguous port direction"
ownership_fixture::set_property $port getIoType INPUT
set sink_pin [lindex [[dict get $fixture sink] getITerms] 0]
ownership_fixture::set_property $sink_pin getIoType INOUT
rejects {physical::db_assignment $plan $block} "ambiguous net direction"
ownership_fixture::set_property $sink_pin getIoType INPUT
set leaf [dict get $fixture leaf]
set saved_pins [$leaf getITerms]
ownership_fixture::set_property $leaf getITerms [lrange $saved_pins 0 end-1]
rejects {physical::db_assignment $plan $block} "unconnected real sink"
ownership_fixture::set_property $leaf getITerms $saved_pins
set saved_ports [$root getBTerms]
ownership_fixture::set_property $root getBTerms {}
rejects {physical::db_assignment $plan $block} "ambiguous or unconnected driver"
ownership_fixture::set_property $root getBTerms $saved_ports
set branch_input [lindex [$branch getITerms] 0]
ownership_fixture::set_property $branch_input getNet NULL
rejects {physical::db_assignment $plan $block} "unconnected helper"
ownership_fixture::set_property $branch_input getNet $root
set branch_pins [$branch getITerms]
ownership_fixture::set_property $branch getITerms [list $branch_input]
rejects {physical::db_assignment $plan $block} "ambiguous helper pins"
ownership_fixture::set_property $branch getITerms $branch_pins
set trunk [dict get $fixture trunk]
ownership_fixture::set_property $trunk getSigType SIGNAL
rejects {physical::db_assignment $plan $block} "inconsistent helper net types"
ownership_fixture::set_property $trunk getSigType CLOCK
set branch_output [lindex [$branch getITerms] 1]
ownership_fixture::set_property $branch_output getNet $root
rejects {physical::db_assignment $plan $block} "helper cycle"
ownership_fixture::set_property $branch_output getNet $trunk

set block_cycle [ownership_fixture::base $plan]
set cycle0 [ownership_fixture::net cycle0]
set cycle1 [ownership_fixture::net cycle1]
ownership_fixture::helper $block_cycle clkbuf_0 $cycle0 $cycle1
ownership_fixture::helper $block_cycle clkbuf_1 $cycle1 $cycle0
ownership_fixture::sink $block_cycle $cycle1 tiny2
rejects {physical::db_assignment $plan $block_cycle} "helper cycle"

set load [dict get $fixture load]
set load_output [lindex [$load getITerms] 1]
ownership_fixture::set_property $load_output getNet $leaf
rejects {physical::db_assignment $plan $block} "CTS load drives logic"
ownership_fixture::set_property $load_output getNet NULL
set load_input [lindex [$load getITerms] 0]
ownership_fixture::set_property $load_input getNet NULL
rejects {physical::db_assignment $plan $block} "CTS load lacks clock input"
ownership_fixture::set_property $load_input getNet $leaf
ownership_fixture::set_property $load getName not_a_dummy
rejects {physical::db_assignment $plan $block} "unconnected helper"
ownership_fixture::set_property $load getName clkload0
set load_master [$load getMaster]
ownership_fixture::set_property $load_master getName sg13cmos5l_dfrbp_1
rejects {physical::db_assignment $plan $block} "unowned logic"
ownership_fixture::set_property $load_master getName sg13cmos5l_buf_4

set hold_block [ownership_fixture::base $plan]
set hold_input [ownership_fixture::net hold_input SIGNAL]
set hold_output [ownership_fixture::net hold_output SIGNAL]
ownership_fixture::sink $hold_block $hold_input shared OUTPUT
set delay [ownership_fixture::helper $hold_block hold0 $hold_input $hold_output sg13cmos5l_dlygate4sd3_1]
ownership_fixture::sink $hold_block $hold_output tiny0
ownership_fixture::sink $hold_block $hold_output tiny1
set assignment [physical::db_assignment $plan $hold_block]
check {[dict get $assignment owners hold0] eq "shared"} "cross-region hold remains shared"
ownership_fixture::sink $hold_block $hold_output tiny3 OUTPUT
rejects {physical::db_assignment $plan $hold_block} "ambiguous or unconnected driver"

# Actual production repair, using fake groups and real row/capacity arithmetic.
namespace eval ord {
    proc get_db_block {} { return $::ownership_block }
}
set ::ownership_block $block
ownership_fixture::group_base $plan $block
physical::repair $plan
check {[[dict get $fixture branch] getGroup] eq [$block findGroup physical_tiny2]} "verified clock helper migrates before legalization"
set members {}
dict for {name spec} [dict get $plan regions] {
    set members [concat $members [[$block findGroup physical_$name] getInsts]]
}
check {[llength $members] == [llength [$block getInsts]] - 1 && [llength [lsort -unique $members]] == [llength $members]} "repair counts each standard cell once, macro separately"
set sink [dict get $fixture sink]
[$sink getGroup] removeInst $sink
[$block findGroup physical_shared] addInst $sink
rejects {physical::repair $plan} "wrong group"
[$sink getGroup] removeInst $sink
[$block findGroup physical_tiny2] addInst $sink
set rogue [ownership_fixture::object {getName rogue getInsts {}}]
[$branch getGroup] removeInst $branch
$rogue addInst $branch
rejects {physical::repair $plan} "wrong group"
$rogue removeInst $branch
[$block findGroup physical_shared] addInst $branch
ownership_fixture::set_property $root getBTerms {}
rejects {physical::repair $plan} "ambiguous or unconnected driver"
check {[$branch getGroup] eq [$block findGroup physical_shared]} "invalid topology fails before any group transfer"
ownership_fixture::set_property $root getBTerms $saved_ports
set data_in [ownership_fixture::net data_in SIGNAL]
set data_out [ownership_fixture::net data_out SIGNAL]
ownership_fixture::port $data_in input INPUT
set ordinary [ownership_fixture::helper $block ordinary $data_in $data_out]
ownership_fixture::sink $block $data_out tiny2
[$block findGroup physical_tiny2] addInst $ordinary
rejects {physical::repair $plan} "wrong group"
puts "PHYSICAL_OWNERSHIP_PASS (static OpenDB boundary, no placement claim)"

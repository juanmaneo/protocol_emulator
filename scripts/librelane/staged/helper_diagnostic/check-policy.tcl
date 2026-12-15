# Test public assignment/repair APIs with fake OpenDB/Liberty boundaries.
# The caller supplies the serialized plan used by the physical flow.
if {![info exists ::physical_plan] && [llength $argv] == 1} {source [lindex $argv 0]}
if {![info exists ::physical_plan]} {error "pass a serialized physical plan as the only argument"}
set experiment_root [file dirname [file normalize [info script]]]
set staged_root [file dirname $experiment_root]
source [file join $staged_root physical.tcl]
set plan $::physical_plan
set checks 0
proc check {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error "FAIL: $message"}
    incr ::checks
}
proc rejects {script pattern} {
    set code [catch {uplevel 1 $script} message]
    check {$code == 1 && [string match *$pattern* $message]} "expected $pattern, got $message"
}
source [file join $staged_root tb_physical_ownership.tcl]
rename ownership_fixture::dispatch ownership_fixture::original_dispatch
proc ownership_fixture::dispatch {handle method args} {
    variable objects
    switch -- $method {
        findInst {
            foreach instance [$handle getInsts] {
                if {[$instance getName] eq [lindex $args 0]} {return $instance}
            }
            return NULL
        }
        getLocation {return {1368000 489370}}
        liberty_port_iterator {
            return [object [dict create pending [$handle ports]]]
        }
        has_next {return [expr {[llength [dict get $objects $handle pending]] != 0}]}
        next {
            set pending [dict get $objects $handle pending]
            dict set objects $handle pending [lrange $pending 1 end]
            return [lindex $pending 0]
        }
        finish {return}
        default {return [original_dispatch $handle $method {*}$args]}
    }
}
set lib_input [ownership_fixture::object {name A direction input function {} tristate_enable {}}]
set lib_output [ownership_fixture::object {name X direction output function A tristate_enable {}}]
set lib_cells {}
foreach scene {fast slow typ} {
    lappend lib_cells [ownership_fixture::object [dict create is_buffer 1 is_inverter 0 \
        full_name $scene/sg13cmos5l_buf_4 filename $scene.lib ports [list $lib_input $lib_output]]]
}
proc get_lib_cells {args} {return $::lib_cells}
proc get_property {object property} {return [$object $property]}
source $experiment_root/helper-policy.tcl
rejects {helper_policy::install {}} "missing accepted CTS inventory"
helper_policy::install {frozen-sentinel 1}
rejects {helper_policy::install {sentinel 1}} "policy already installed"
set test_block [ownership_fixture::base $plan]
set input_net [ownership_fixture::net repair_input SIGNAL]
set first_net [ownership_fixture::net repair_first SIGNAL]
set output_net [ownership_fixture::net repair_output SIGNAL]
ownership_fixture::sink $test_block $input_net etpu OUTPUT
set repair_cell [ownership_fixture::helper $test_block rebuffer9000 $input_net $first_net]
set frozen_cell [ownership_fixture::helper $test_block fanout9001 $first_net $output_net]
ownership_fixture::sink $test_block $output_net etpu
set ::helper_policy::accepted {fanout9001 1}
set tested [physical::db_assignment $plan $test_block]
check {[dict get $tested owners rebuffer9000] eq "etpu"} "new single-region ordinary helper follows full electrical graph"
check {[dict get $tested owners fanout9001] eq "shared" && ![dict exists $tested movable fanout9001]} "old transparent downstream helper remains frozen/shared"
check {[llength [dict get $tested ordinary_proofs rebuffer9000 liberty sg13cmos5l_buf_4]] == 3} "every traversed buffer has three-view transparency proof"
check {[dict size [dict get $tested ordinary_proofs rebuffer9000 nets]] == 3} "complete input and downstream net census retained"
set side_sink [ownership_fixture::sink $test_block $output_net tiny1]
set tested [physical::db_assignment $plan $test_block]
check {[dict get $tested owners rebuffer9000] eq "shared"} "mixed downstream branch cannot be reassigned"
set output_pins [$output_net getITerms]
ownership_fixture::set_property $output_net getITerms [lrange $output_pins 0 end-1]
set input_source [lindex [$input_net getITerms] 0]
set source_inst [$input_source getInst]
set original_source_name [$source_inst getName]
ownership_fixture::set_property $source_inst getName cpu_memory/source
set tested [physical::db_assignment $plan $test_block]
check {[dict get $tested owners rebuffer9000] eq "shared"} "single destination does not authorize ordinary cross-region reassignment"
ownership_fixture::set_property $source_inst getName $original_source_name
set output_port [ownership_fixture::port $output_net external OUTPUT]
set tested [physical::db_assignment $plan $test_block]
check {[dict get $tested owners rebuffer9000] eq "shared"} "output port keeps the branch shared"
ownership_fixture::set_property $output_net getBTerms {}
set original_repair_name [$repair_cell getName]
ownership_fixture::set_property $repair_cell getName cpu/u_core/g_nib\[0\]/owned_buffer
set tested [physical::db_assignment $plan $test_block]
check {[dict get $tested owners cpu/u_core/g_nib\[0\]/owned_buffer] eq "tiny0" && ![dict exists $tested movable cpu/u_core/g_nib\[0\]/owned_buffer]} "hierarchy-owned new buffer retains explicit owner"
ownership_fixture::set_property $repair_cell getName $original_repair_name
set source_pins [$input_net getITerms]
ownership_fixture::pin $source_inst $input_net OUTPUT
rejects {physical::db_assignment $plan $test_block} "ambiguous or unconnected driver"
ownership_fixture::set_property $input_net getITerms $source_pins
set root_input [lindex [$repair_cell getITerms] 0]
ownership_fixture::set_property $root_input getNet NULL
rejects {physical::db_assignment $plan $test_block} "unconnected helper"
ownership_fixture::set_property $root_input getNet $input_net
set output_driver [lindex [$output_net getITerms] 0]
ownership_fixture::set_property $output_net getITerms [list $output_driver]
rejects {physical::db_assignment $plan $test_block} "unconnected real sink"
ownership_fixture::set_property $output_net getITerms [lrange $output_pins 0 end-1]
set receiver_pin [lindex [$output_net getITerms] 1]
ownership_fixture::set_property $receiver_pin getIoType INOUT
rejects {physical::db_assignment $plan $test_block} "ambiguous net direction"
ownership_fixture::set_property $receiver_pin getIoType INPUT
set saved_libraries $lib_cells
set lib_cells [lrange $lib_cells 0 1]
set ::helper_policy::library_cache {}
rejects {physical::db_assignment $plan $test_block} "expected three Liberty views"
set lib_cells $saved_libraries
ownership_fixture::set_property $lib_output function !A
rejects {physical::db_assignment $plan $test_block} "not an electrically transparent"
ownership_fixture::set_property $lib_output function A
ownership_fixture::set_property $lib_output tristate_enable EN
rejects {physical::db_assignment $plan $test_block} "not an electrically transparent"
ownership_fixture::set_property $lib_output tristate_enable {}
set cycle_block [ownership_fixture::base $plan]
set cycle_a [ownership_fixture::net repair_cycle_a SIGNAL]
set cycle_b [ownership_fixture::net repair_cycle_b SIGNAL]
ownership_fixture::helper $cycle_block rebuffer9002 $cycle_a $cycle_b
ownership_fixture::helper $cycle_block rebuffer9003 $cycle_b $cycle_a
ownership_fixture::sink $cycle_block $cycle_b etpu
rejects {physical::db_assignment $plan $cycle_block} "helper cycle"
set ::helper_policy::accepted {fanout9001 1}
set ::ownership_block $test_block
ownership_fixture::group_base $plan $test_block
physical::repair $plan
check {[$repair_cell getGroup] eq [$test_block findGroup physical_etpu]} "production repair applies the proven new-only owner"
check {[$frozen_cell getGroup] eq [$test_block findGroup physical_shared]} "production repair does not migrate old downstream helper"
puts "HELPER_POLICY_STATIC_PASS assertions=$checks (no physical placement claim)"

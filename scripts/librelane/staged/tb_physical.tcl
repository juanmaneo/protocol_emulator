# SPDX-License-Identifier: Apache-2.0
# Run in a Tcl interpreter with ::physical_plan loaded from plan.json.
# These are static contract tests, NOT OpenROAD placement/PDN simulations.
source [file join [file dirname [info script]] physical.tcl]
set checks 0
proc check {condition message} {
    if {![uplevel 1 [list expr $condition]]} { error "FAIL: $message" }
    incr ::checks
}
proc rejects {script pattern} {
    set code [catch {uplevel 1 $script} message]
    check {$code == 1 && [string match "*${pattern}*" $message]} "expected $pattern, got: $message"
}
set plan [physical::validate $::physical_plan]
incr checks
for {set i 0} {$i < 8} {incr i} {
    foreach name [list [format {cpu/u_core/g_nib[%d]/u_nib/reg_q} $i] \
                      [format {cpu.u_core.g_nib\[%d\].u_nib.reg_q} $i]] {
        check {[physical::owner $plan $name] eq "tiny[expr {$i/2}]"} "nibble pair ownership"
    }
}
check {[physical::owner $plan cpu/u_core/u_imem/g_bank\[0\]/storage/q] eq "shared"} "shared instruction memory"
check {[physical::owner $plan cpu/u_core/pc_q] eq "shared"} "shared PC"
check {[physical::owner $plan cpuX/u_core/reg_q] eq ""} "prefix boundary"
check {[physical::owner $plan fabric/g_lut\[0\]/reg_q] eq "efpga"} "eFPGA"
check {[physical::owner $plan accelerator/port/state] eq "etpu"} "single eTPU port"
check {[physical::owner $plan cpu_memory/state] eq "sram"} "shared CPU SRAM adapter"

set entries {}
foreach prefix [physical::required_prefixes] {
    lappend entries [list $prefix/reg_q sg13cmos5l_dfrbp_1 0 4.8 3.78]
}
lappend entries {data_sram/u_macro RM_IHPSG13_1P_64x16_c2 1 236.8 64.36}
lappend entries {input1 sg13cmos5l_buf_4 0 3.84 3.78}
set owners [physical::inventory $plan $entries]
for {set i 0} {$i < 8} {incr i} {
    set prefix [format {cpu/u_core/g_nib[%d]} $i]
    set missing {}
    foreach entry $entries {
        if {![staged::belongs [lindex $entry 0] [list $prefix]]} { lappend missing $entry }
    }
    rejects {physical::inventory $plan $missing} "missing live hierarchy"
}
check {[dict get $owners input1] eq "shared"} "top-level helper ownership"
foreach {name master} {clkload27 sg13cmos5l_inv_2 clkload29 sg13cmos5l_inv_1 clkload31 sg13cmos5l_inv_8} {
    set loads [physical::inventory $plan [concat $entries [list [list $name $master 0 1.92 3.78]]]]
    check {[dict get $loads $name] eq "shared"} "CTS load must consume shared capacity"
}
foreach name {functional_inverter clkloadX other/clkload27 clkload27_extra} {
    rejects {physical::inventory $plan [concat $entries [list [list $name sg13cmos5l_inv_2 0 1.92 3.78]]]} "unowned logic"
}
rejects {physical::inventory $plan [concat $entries {{clkload27 sg13cmos5l_dfrbp_1 0 4.8 3.78}}]} "unowned logic"
foreach master {sg13cmos5l_dlygate4sd1_1 sg13cmos5l_dlygate4sd2_1 sg13cmos5l_dlygate4sd3_1} {
    set delays [physical::inventory $plan [concat $entries [list [list hold4437 $master 0 7.68 3.78]]]]
    check {[dict get $delays hold4437] eq "shared"} "hold delay must consume shared capacity"
}
foreach name {functional_delay holdX other/hold4437 hold4437_extra} {
    rejects {physical::inventory $plan [concat $entries [list [list $name sg13cmos5l_dlygate4sd3_1 0 7.68 3.78]]]} "unowned logic"
}
foreach master {sg13cmos5l_dlygate4sd4_1 sg13cmos5l_dlygate4sd3_2 sg13cmos5l_dfrbp_1} {
    rejects {physical::inventory $plan [concat $entries [list [list hold4437 $master 0 7.68 3.78]]]} "unowned logic"
}
check {[dict get $owners data_sram/u_macro] eq "sram"} "one actual SRAM"
rejects {physical::inventory $plan [lrange $entries 1 end]} "missing live hierarchy"
rejects {physical::inventory $plan [lreplace $entries end-1 end-1]} "exactly one SRAM"
rejects {physical::inventory $plan [concat $entries {{other/u_macro RM_IHPSG13_1P_64x16_c2 1 236.8 64.36}}]} "unexpected hard macro"
rejects {physical::inventory $plan [concat $entries {{fabric/g_bridge[2]/reg_q sg13cmos5l_dfrbp_1 0 4.8 3.78}}]} "legacy or excess"
rejects {physical::inventory $plan [concat $entries {{cpu/u_core/g_nib[8]/reg_q sg13cmos5l_dfrbp_1 0 4.8 3.78}}]} "legacy or excess"
rejects {physical::inventory $plan [concat $entries {{fabric/g_lut[4]/reg_q sg13cmos5l_dfrbp_1 0 4.8 3.78}}]} "legacy or excess"
rejects {physical::inventory $plan [concat $entries {{unexpected/reg_q sg13cmos5l_dfrbp_1 0 4.8 3.78}}]} "unowned logic"
set wrong [lreplace $entries end-1 end-1 {data_sram/u_macro RM_IHPSG13_1P_64x16_c2 1 64.36 236.8}]
rejects {physical::inventory $plan $wrong} "dimensions disagree"

set bad $plan
dict set bad regions tiny2 prefixes [dict get $plan regions tiny3 prefixes]
rejects {physical::validate $bad} "wrong nibble pair"
set bad $plan
dict set bad regions tiny2 rect [dict get $plan regions tiny3 rect]
dict set bad regions tiny3 rect [dict get $plan regions tiny2 rect]
rejects {physical::validate $bad} "not a U"
set bad $plan
dict set bad regions efpga rect {0 390 400 670}
rejects {physical::validate $bad} "perimeter corridor"
set bad $plan
dict set bad regions shared rect {440 40 820 670}
rejects {physical::validate $bad} "overlaps"
set bad $plan
dict set bad channels {{960 40 1000 670} {780 320 1270 390} {650 40 690 670}}
rejects {physical::validate $bad} "routing channel"
set bad $plan
dict set bad regions tiny0 rect {690 390 960 670}
rejects {physical::validate $bad} "overlaps"
set bad $plan
dict set bad channels {{945 320 1010 400}}
rejects {physical::validate $bad} "routing channel"
set bad $plan
dict set bad sram_origin {390 100}
rejects {physical::validate $bad} "halo outside"
set bad $plan
dict set bad regions efpga rect [dict get $plan regions etpu rect]
dict set bad regions etpu rect [dict get $plan regions efpga rect]
rejects {physical::validate $bad} "not west of the U"
set bad $plan
dict set bad top br_stage
rejects {physical::validate $bad} "requires current"
set bad $plan
dict set bad synth_parameters {HAS_LO=1 HAS_HI=1 N_EXT=8 N_LUT=8 N_OUT=8 ACC_W=32}
rejects {physical::validate $bad} "wrong synthesis parameters"
set bad $plan
dict set bad regions shared rect {440 40 Inf 670}
rejects {physical::validate $bad} "non-finite"

set bad $plan
dict set bad pdn_hpitch_um 50
rejects {physical::validate $bad} "20 um PDN pitch"
set bad $plan
dict unset bad pdn_hpitch_um
rejects {physical::validate $bad} "pdn_hpitch_um"

set zero {}
foreach key {design__power_grid_violation__count design__power_grid_violation__count__net:VPWR design__power_grid_violation__count__net:VGND} {
    dict set zero $key 0
}
physical::require_zero_pdn $zero
incr checks
foreach key [dict keys $zero] {
    foreach value {1 -1 NaN Inf missing} {
        set bad $zero
        if {$value eq "missing"} { dict unset bad $key } else { dict set bad $key $value }
        rejects {physical::require_zero_pdn $bad} "PDN"
    }
}
set bad $zero
dict set bad design__power_grid_violation__count__net:OTHER 1
rejects {physical::require_zero_pdn $bad} "PDN"
physical::require_zero_placement {design__violations 0}
incr checks
rejects {physical::require_zero_placement {}} "missing placement"
foreach value {1 -1 NaN Inf} {
    rejects {physical::require_zero_placement [dict create design__violations $value]} "placement violations"
}
rejects {physical::require_zero_placement {design__violations 0 design__instance__overlap__count 1}} "placement violations"
rejects {physical::require_zero_placement {design__violations 0 design__instance__padding__count 1}} "placement violations"
# The full inclusive corners of the die are reserved, not just four open strips.
foreach point {{0 0 1 1} {1723 0 1724 1} {0 709 1 710} {1723 709 1724 710}} {
    set hit 0
    foreach box [physical::reserved $plan] {
        if {[staged::contained $box $point]} { set hit 1 }
    }
    check {$hit} "unreserved corridor corner"
}
set bad $plan
dict set bad max_region_utilization 0.851
rejects {physical::validate $bad} "utilization limit"

# Fake only the OpenDB object boundary, not capacity/row arithmetic. These
# deliberately tiny rows test the exact threshold; they are not P&R evidence.
namespace eval capacity_fixture {
    variable cell_width 85
    proc block {method args} {
        switch -- $method {
            getDbUnitsPerMicron { return 1 }
            findGroup { return ::capacity_fixture::group }
            getRows { return ::capacity_fixture::row }
            default { error "unexpected block method $method" }
        }
    }
    proc group {method} {
        if {$method ne "getInsts"} { error "unexpected group method $method" }
        return ::capacity_fixture::inst
    }
    proc inst {method} {
        if {$method ne "getMaster"} { error "unexpected inst method $method" }
        return ::capacity_fixture::master
    }
    proc master {method} {
        variable cell_width
        switch -- $method {
            getWidth { return $cell_width }
            getHeight { return 1 }
            default { error "unexpected master method $method" }
        }
    }
    proc row {method} {
        switch -- $method {
            getBBox { return ::capacity_fixture::bbox }
            getSite { return ::capacity_fixture::site }
            getSiteCount { return 100 }
            default { error "unexpected row method $method" }
        }
    }
    proc bbox {method} {
        switch -- $method {
            xMin - yMin { return 0 }
            xMax { return 100 }
            yMax { return 1 }
            default { error "unexpected bbox method $method" }
        }
    }
    proc site {method} {
        if {$method ni {getWidth getHeight}} { error "unexpected site method $method" }
        return 1
    }
}
set capacity_plan [dict create max_region_utilization 0.85 regions [dict create shared [dict create rect {0 0 100 1}]]]
physical::capacity $capacity_plan ::capacity_fixture::block
incr checks
set ::capacity_fixture::cell_width 86
rejects {physical::capacity $capacity_plan ::capacity_fixture::block} "overfull shared"
# Probe the real DB inventory entry point with only its OpenDB boundary faked.
namespace eval cts_fixture {
    variable instance_name clkload27
    variable master_name sg13cmos5l_inv_2
    variable clock_type CLOCK
    variable driven_net NULL
    variable input_net ::cts_fixture::net
    variable input_direction INPUT
    variable include_output 1
    proc block {method} {
        switch -- $method {
            getDbUnitsPerMicron { return 1000 }
            getInsts { return ::cts_fixture::inst }
            default { error "unexpected block method $method" }
        }
    }
    proc inst {method} {
        variable include_output
        variable instance_name
        switch -- $method {
            getMaster { return ::cts_fixture::master }
            getName { return $instance_name }
            getITerms {
                if {$include_output} { return {::cts_fixture::input ::cts_fixture::output ::cts_fixture::power} }
                return {::cts_fixture::input ::cts_fixture::power}
            }
            default { error "unexpected instance method $method" }
        }
    }
    proc master {method} {
        variable master_name
        switch -- $method {
            getName { return $master_name }
            isBlock { return 0 }
            getWidth { return 1920 }
            getHeight { return 3780 }
            default { error "unexpected master method $method" }
        }
    }
    proc input {method} {
        variable input_net
        variable input_direction
        switch -- $method {
            getSigType { return SIGNAL }
            getNet { return $input_net }
            getIoType { return $input_direction }
            default { error "unexpected input method $method" }
        }
    }
    proc output {method} {
        variable driven_net
        switch -- $method {
            getSigType { return SIGNAL }
            getNet { return $driven_net }
            getIoType { return OUTPUT }
            default { error "unexpected output method $method" }
        }
    }
    proc power {method} {
        if {$method eq "getSigType"} { return POWER }
        error "unexpected power method $method"
    }
    proc net {method} {
        variable clock_type
        if {$method eq "getSigType"} { return $clock_type }
        error "unexpected net method $method"
    }
    proc sink_net {method} {
        if {$method eq "getSigType"} { return SIGNAL }
        error "unexpected sink net method $method"
    }
}
check {[physical::db_inventory ::cts_fixture::block] eq {{clkload27 sg13cmos5l_inv_2 0 1.92 3.78}}} "real inventory accepts clock-only dummy load"
set ::cts_fixture::clock_type SIGNAL
rejects {physical::db_inventory ::cts_fixture::block} "CTS load lacks clock input"
set ::cts_fixture::clock_type CLOCK
set ::cts_fixture::input_net NULL
rejects {physical::db_inventory ::cts_fixture::block} "CTS load lacks clock input"
set ::cts_fixture::input_net ::cts_fixture::net
set ::cts_fixture::driven_net ::cts_fixture::net
rejects {physical::db_inventory ::cts_fixture::block} "CTS load drives logic"
set ::cts_fixture::driven_net NULL
set ::cts_fixture::input_direction INOUT
rejects {physical::db_inventory ::cts_fixture::block} "unexpected CTS load pin"
set ::cts_fixture::input_direction INPUT
set ::cts_fixture::include_output 0
rejects {physical::db_inventory ::cts_fixture::block} "unexpected CTS load pins"
set ::cts_fixture::include_output 1
set ::cts_fixture::instance_name hold4437
set ::cts_fixture::clock_type SIGNAL
set ::cts_fixture::driven_net ::cts_fixture::sink_net
foreach master {sg13cmos5l_dlygate4sd1_1 sg13cmos5l_dlygate4sd2_1 sg13cmos5l_dlygate4sd3_1} {
    set ::cts_fixture::master_name $master
    check {[lindex [physical::db_inventory ::cts_fixture::block] 0 1] eq $master} "real inventory accepts connected hold delay"
}
set ::cts_fixture::input_net NULL
rejects {physical::db_inventory ::cts_fixture::block} "hold delay disconnected"
set ::cts_fixture::input_net ::cts_fixture::net
set ::cts_fixture::driven_net NULL
rejects {physical::db_inventory ::cts_fixture::block} "hold delay disconnected"
set ::cts_fixture::driven_net ::cts_fixture::net
rejects {physical::db_inventory ::cts_fixture::block} "hold delay shorts"
set ::cts_fixture::driven_net ::cts_fixture::sink_net
set ::cts_fixture::clock_type CLOCK
rejects {physical::db_inventory ::cts_fixture::block} "hold delay on non-signal net"
set ::cts_fixture::clock_type SIGNAL
set ::cts_fixture::input_direction INOUT
rejects {physical::db_inventory ::cts_fixture::block} "unexpected hold delay pin"
set ::cts_fixture::input_direction INPUT
set ::cts_fixture::include_output 0
rejects {physical::db_inventory ::cts_fixture::block} "unexpected hold delay pins"
source [file join [file dirname [info script]] tb_physical_ownership.tcl]
puts "PHYSICAL_STATIC_PASS checks=$checks (no OpenROAD execution)"

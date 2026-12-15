# Diagnostic only. Replay the retained production wrapper from accepted CTS.
# The only placement experiment is the separately patched default negotiation
# legalizer, not production's diamond legalizer. No manual cell insertions.
source /experiment/prepare-env.tcl
source /experiment/boundary.tcl
source /experiment/timing-v2.tcl
source /owned/helper-policy.tcl

proc boundary::leave_repair {command code result operation} {
    variable count
    variable initial
    replay_check::record /result/repair-$count-return.tcl-list [list code $code result $result]
    if {$code} {error "original repair call failed: $result"}
    set phase [expr {$count == 1 ? "after-setup" : "after-hold"}]
    capture $phase
    timing $phase
    if {$count == 1} {
        helper_policy::install $initial
        physical::repair $::physical_plan
        set assignment [physical::db_assignment $::physical_plan [ord::get_db_block]]
        replay_check::record /result/setup-ordinary-proofs.tcl-list [dict get $assignment ordinary_proofs]
        foreach name {fanout579 fanout580} {
            if {![dict exists $initial $name] || [dict get $assignment owners $name] ne "shared"} {
                error "frozen ordinary helper owner changed: $name"
            }
        }
        set ::setup_snapshot [replay_check::snapshot]
        replay_check::record /result/setup-origin-state.tcl-list $::setup_snapshot
    }
}

proc boundary::before_dpl {command operation} {
    variable count
    if {$count != 2} {error "unexpected repair count: $count"}
    trace remove execution ::physical_original_placement enter ::boundary::before_dpl
    replay_check::record /result/production-dpl-invocation.tcl-list $command
    if {[llength $command] != 4 ||
        [lrange $command 0 2] ne {physical_original_placement -use_diamond_legalizer -max_displacement} ||
        [llength [lindex $command 3]] != 2 ||
        [lindex $command 3 0] != 500 || [lindex $command 3 1] != 100} {
        error "production placement invocation changed: $command"
    }
    set raw [replay_check::snapshot]
    dict for {name fields} [dict get $::setup_snapshot cells] {
        if {![dict exists $raw cells $name]} {error "hold repair removed setup cell: $name"}
        if {[dict get $fields location] ne [dict get $raw cells $name location]} {
            error "hold repair moved a pre-existing cell: $name"
        }
    }
    set assignment [physical::db_assignment $::physical_plan [ord::get_db_block]]
    replay_check::record /result/repaired-ordinary-proofs.tcl-list [dict get $assignment ordinary_proofs]
    replay_check::record /result/raw-origin-state.tcl-list $raw
    capture diagnostic-pre-dpl
    set dpl_call {physical_original_placement -max_displacement {500 100}}
    replay_check::record /result/diagnostic-dpl-invocation.tcl-list $dpl_call
    set dpl_code [catch {{*}$dpl_call} dpl_result dpl_options]
    replay_check::record /result/dpl-return.tcl-list [list code $dpl_code result $dpl_result]
    write_db /result/after-default-dpl.odb
    set placed [replay_check::snapshot]
    replay_check::record /result/placed-state.tcl-list $placed
    set comparison [replay_check::compare $raw $placed]
    replay_check::record /result/raw-origin-displacement.tcl-list $comparison
    if {$dpl_code} {return -options $dpl_options $dpl_result}
    check_placement -verbose
    physical::repair $::physical_plan
    physical::audit_outlines $::physical_plan
    physical::audit $::physical_plan $::physical_metrics
    set checked [replay_check::snapshot]
    set comparison [replay_check::compare $raw $checked]
    replay_check::require_displacement $comparison
    replay_check::record /result/placement-passed.tcl-list [list comparison $comparison]
    source $::env(SCRIPTS_DIR)/openroad/common/set_power_nets.tcl
    if {$::env(VDD_NET) ne "VPWR" || $::env(GND_NET) ne "VGND"} {error "unexpected supply rails"}
    set_global_connections
    power placed-candidate
    set powered [replay_check::snapshot]
    foreach state_name {checked powered} {
        set filtered [set $state_name]
        dict for {name fields} [dict get $filtered cells] {
            set signals {}
            foreach pin [dict get $fields pins] {
                if {[lindex $pin 1] ni {POWER GROUND}} {lappend signals $pin}
            }
            dict set filtered cells $name pins $signals
        }
        set ${state_name}_signals $filtered
    }
    set power_comparison [replay_check::compare $checked_signals $powered_signals]
    if {[dict get $power_comparison moved] != 0} {error "power reconnection moved cells"}
    replay_check::record /result/power-geometry-preserved.tcl-list $power_comparison
    write_db /result/powered-candidate.odb
    write_sdc -no_timestamp /result/powered-candidate.sdc
    estimate_parasitics -placement
    timing placed-candidate
    report_checks -path_delay min_max -sort_by_slack -group_path_count 10 \
        -fields {slew cap input net fanout} -format full_clock_expanded -digits 6
    report_check_types -max_slew -max_capacitance -max_fanout -violators
    set summary [list scope global_all_scenes hold_ws_ns [worst_slack -min] setup_ws_ns [worst_slack -max] \
        hold_tns_ns [total_negative_slack -min] setup_tns_ns [total_negative_slack -max] \
        slew_violations [sta::max_slew_violation_count] cap_violations [sta::max_capacitance_violation_count] \
        fanout_violations [sta::max_fanout_violation_count] parasitics placement_estimated signoff 0]
    replay_check::record /result/final-timing.tcl-list $summary
    foreach key {hold_ws_ns setup_ws_ns hold_tns_ns setup_tns_ns} {
        if {[dict get $summary $key] < 0} {error "diagnostic candidate rejected by unchanged STA: $summary"}
    }
    foreach key {slew_violations cap_violations fanout_violations} {
        if {[dict get $summary $key] != 0} {error "diagnostic candidate rejected by electrical checks: $summary"}
    }
    puts "DIAGNOSTIC_GATES_PASSED not_production_legalizer=1 not_signoff=1"
    exit 0
}

source /audit/step24/physical-wrapper.tcl
error "diagnostic replay did not stop at the placement boundary"

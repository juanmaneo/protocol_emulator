# SPDX-License-Identifier: Apache-2.0
# Single-clock characterization constraints (legacy br_stage or br_brick).
# 10.4 ns clock; I/O budgets are 20 % of the period on each side.
# NOT an external-PHY ULPI interface constraint: no 60 MHz source clock,
# PHY min/max input/output timing, bus turnaround or CDC is modeled here.
# Do not add a fictitious ULPI clock on a data pin or false-path live brick links.

set clk_period 10.4
set io_delay [expr {$clk_period * 0.2}]

create_clock -name clk -period $clk_period [get_ports clk]
set clocks [get_clocks clk]

set_clock_uncertainty 0.25 $clocks
set_clock_transition 0.15 $clocks

# LibreLane sets OPENLANE_SDC_IDEAL_CLOCKS before CTS; propagate afterwards.
if { [info exists ::env(OPENLANE_SDC_IDEAL_CLOCKS)] && $::env(OPENLANE_SDC_IDEAL_CLOCKS) } {
    unset_propagated_clock [all_clocks]
} else {
    set_propagated_clock [all_clocks]
}

set clk_input [get_ports clk]
set data_inputs [lsearch -all -inline -not -exact [all_inputs] $clk_input]

set_driving_cell -lib_cell sg13cmos5l_buf_4 -pin X $clk_input
set_driving_cell -lib_cell sg13cmos5l_buf_4 -pin X $data_inputs

set_input_delay $io_delay -clock $clocks $data_inputs
set_output_delay $io_delay -clock $clocks [all_outputs]

# 6 fF external load on every output.
set_load 0.006 [all_outputs]

# Same as the std-cell liberty default_max_fanout checked at signoff.
set_max_fanout 8 [current_design]

set_timing_derate -early 0.95
set_timing_derate -late 1.05

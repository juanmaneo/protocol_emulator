# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Timing constraints of the hard macros that the Tiny Tapeout top places (tt_*.json).
# Same 96 MHz clock as the top. Each side of a port gets 20 % of the period, so a path
# that enters and leaves a macro keeps 60 % of the period for its own logic.
# The eFPGA gets 29 %: at the top, its combinational int_in -> ext_out path sits between
# the eFPGA client registers and the uo_out output delay, and at 20 % it was hardened
# to 4.25 ns, 0.13 ns too slow for the top's slow corner. 29 % leaves it 4.13 ns.

set clk_period 10.4
set io_fraction 0.2
if {[info exists ::env(DESIGN_NAME)] && $::env(DESIGN_NAME) eq "br_efpga"} {
    set io_fraction 0.29
}
set io_delay [expr {$clk_period * $io_fraction}]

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

# A top-level route of a few hundred micrometres on every output.
set_load 0.03 [all_outputs]

# Same as the std-cell liberty default_max_fanout checked at signoff.
set_max_fanout 8 [current_design]

set_timing_derate -early 0.95
set_timing_derate -late 1.05

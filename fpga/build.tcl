# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

set root [file normalize [file join [file dirname [info script]] ..]]
set out [file join $root target fpga]
set part xc7a35ticsg324-1L
set netlist [file join $out arty_a7_top.v]
set bitstream [file join $out arty_a7_top.bit]
set constraints [file join $root fpga arty_a7.xdc]

if {![file exists $netlist]} {
    error "missing $netlist; run scripts/fpga_synth.sh first"
}
if {[llength [get_parts -quiet $part]] == 0} {
    error "Vivado does not include the Arty A7-35T part $part"
}

read_verilog $netlist
link_design -top arty_a7_top -part $part
read_xdc $constraints
# Do not leave a stale image available to the programming script if this route fails timing.
file delete -force $bitstream
opt_design
place_design
phys_opt_design
route_design
report_drc -file [file join $out drc.rpt]
report_timing -delay_type max -max_paths 20 -path_type full_clock_expanded \
    -file [file join $out critical_paths.rpt]
report_timing_summary -file [file join $out timing_summary.rpt]
report_utilization -file [file join $out vivado_utilization.rpt]
set worst_paths [get_timing_paths -quiet -delay_type max -max_paths 1]
if {[llength $worst_paths] == 0} {
    error "no constrained setup paths found; refusing to write a bitstream"
}
set worst_slack [get_property SLACK [lindex $worst_paths 0]]
puts "Worst setup slack: $worst_slack ns"
if {[expr {$worst_slack < 0.0}]} {
    error "setup timing failed by [expr {-$worst_slack}] ns; refusing to write a bitstream"
}
write_bitstream -force $bitstream

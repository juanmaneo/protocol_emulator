# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Run at repository root: vivado -mode batch -source fpga/build_qdf.tcl
# Requires qualified QDF_TT_{INPUT,OUTPUT}_{MIN,MAX}_NS environment budgets.
set_param general.maxThreads 1
set out target/fpga/qdf-vivado
file mkdir $out
foreach source {fpga/arty_a7_uart_rx.sv fpga/arty_a7_qdf_uart_tx.sv fpga/arty_a7_qdf_bridge.sv fpga/arty_a7_qdf_top.sv} {
    read_verilog -sv $source
}
read_xdc fpga/arty_a7_qdf.xdc
synth_design -top arty_a7_qdf_top -part xc7a35ticsg324-1L
opt_design
place_design
route_design
report_timing_summary -delay_type min_max -check_timing_verbose -report_unconstrained -file $out/timing.rpt
report_cdc -file $out/cdc.rpt
report_drc -file $out/drc.rpt
report_io -file $out/io.rpt
report_utilization -file $out/utilization.rpt
write_checkpoint -force $out/routed.dcp
foreach delay_type {max min} {
    set paths [get_timing_paths -delay_type $delay_type -max_paths 1]
    if {[llength $paths] == 0 || [get_property SLACK $paths] < 0} {
        error "QDF $delay_type timing is absent or failing; inspect timing.rpt"
    }
}
# No bitstream is silently reused or overwritten, and no old artifact is deleted.
# Review unconstrained paths/CDC/electrical DRCs before explicit bitstream opt-in.
if {![info exists ::env(QDF_REVIEWED_REPORTS)] || $::env(QDF_REVIEWED_REPORTS) ne "yes"} {
    error "Routed reports written. Review all constraints, CDC, and DRC; rerun with QDF_REVIEWED_REPORTS=yes only after review"
}
write_bitstream $out/arty_a7_qdf.bit

# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Dedicated QDF host image. Pin assignments from the existing Arty master-XDC.
set_property PACKAGE_PIN E3 [get_ports clk100]
set_property IOSTANDARD LVCMOS33 [get_ports clk100]
create_clock -name clk100 -period 10.000 [get_ports clk100]
set_property PACKAGE_PIN D9 [get_ports btn0]
set_property PACKAGE_PIN A9 [get_ports uart_txd_in]
set_property PACKAGE_PIN D10 [get_ports uart_rxd_out]
set_property IOSTANDARD LVCMOS33 [get_ports {btn0 uart_txd_in uart_rxd_out}]
foreach pin {G13 B11 A11 D12 D13 B18 A18 K16} index {0 1 2 3 4 5 6 7} {
    set_property PACKAGE_PIN $pin [get_ports [format {ja[%d]} $index]]
}
foreach pin {E15 E16 D15 C15 J17 J18 K15 J15} index {0 1 2 3 4 5 6 7} {
    set_property PACKAGE_PIN $pin [get_ports [format {jb[%d]} $index]]
}
set_property PACKAGE_PIN U12 [get_ports {jc[0]}]
set_property PACKAGE_PIN V12 [get_ports {jc[1]}]
set_property IOSTANDARD LVCMOS33 [get_ports {ja[*] jb[*] jc[*]}]
# Select/step/MOSI remain defined while the FPGA and TT exchange ownership.
# These weak pull-downs are not a substitute for verified level shifting.
set_property PULLDOWN true [get_ports {jb[2] jb[3] jb[4]}]
set_property SLEW SLOW [get_ports {ja[*] jb[*] jc[*] uart_rxd_out}]
# Registered divider: first TT rising edge at reference edge 9 (40 ns), then
# falling at 90 ns and next rising at 140 ns. No generated clock is used inside FPGA.
create_generated_clock -name tt_clk -source [get_ports clk100] -edges {9 19 29} [get_ports {jc[0]}]
# No fabricated board budgets. Values must include clock/data flight skew,
# level shifters, TT setup/hold and clock-to-output at the selected voltage/PVT.
foreach variable {QDF_TT_INPUT_MIN_NS QDF_TT_INPUT_MAX_NS QDF_TT_OUTPUT_MIN_NS QDF_TT_OUTPUT_MAX_NS} {
    if {![info exists ::env($variable)] || ![string is double -strict $::env($variable)]} {
        error "Supply measured/qualified $variable for this specific TT board and cable"
    }
}
# Only DONE/MISO are sampled. Other TT debug pins are deliberately unused.
set_input_delay -clock tt_clk -min $::env(QDF_TT_INPUT_MIN_NS) [get_ports {jb[5] jb[6]}]
set_input_delay -clock tt_clk -max $::env(QDF_TT_INPUT_MAX_NS) [get_ports {jb[5] jb[6]}]
set_output_delay -clock tt_clk -min $::env(QDF_TT_OUTPUT_MIN_NS) [get_ports {ja[*] jb[0] jb[2] jb[3] jb[4] jc[1]}]
set_output_delay -clock tt_clk -max $::env(QDF_TT_OUTPUT_MAX_NS) [get_ports {ja[*] jb[0] jb[2] jb[3] jb[4] jc[1]}]
# Cut only genuinely asynchronous inputs at their first synchronizer stage.
set_property ASYNC_REG true [get_cells -hier -regexp {.*receiver/rx_pipe_reg\[[01]\]}]
set_false_path -from [get_ports uart_txd_in] -to [get_cells -hier -regexp {.*receiver/rx_pipe_reg\[0\]}]
set_false_path -from [get_ports btn0] -to [get_cells -hier -regexp {reset_pipe_reg\[0\]}]
# UART TX is asynchronous at the far receiver, not TT-synchronous.
set_false_path -to [get_ports uart_rxd_out]

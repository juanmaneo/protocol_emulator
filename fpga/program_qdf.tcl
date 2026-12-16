# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Require exact, operator-selected target and device names; never program first match.
if {$argc != 2} {error "usage: vivado -mode batch -source fpga/program_qdf.tcl -tclargs EXACT_TARGET EXACT_DEVICE"}
set target_name [lindex $argv 0]
set device_name [lindex $argv 1]
set bitstream target/fpga/qdf-vivado/arty_a7_qdf.bit
if {![file isfile $bitstream]} {error "No reviewed QDF bitstream at $bitstream"}
open_hw_manager
connect_hw_server
set selected_target {}
foreach target [get_hw_targets] {
    if {$target eq $target_name} {lappend selected_target $target}
}
if {[llength $selected_target] != 1} {error "Exact hardware target not found uniquely"}
open_hw_target [lindex $selected_target 0]
set selected_device {}
foreach device [get_hw_devices] {
    if {$device eq $device_name} {lappend selected_device $device}
}
if {[llength $selected_device] != 1} {error "Exact hardware device not found uniquely"}
set_property PROGRAM.FILE $bitstream [lindex $selected_device 0]
program_hw_devices [lindex $selected_device 0]
close_hw_manager

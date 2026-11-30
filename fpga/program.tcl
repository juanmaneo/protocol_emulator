# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Programs the Arty A7-35T over JTAG with the bitstream built by fpga/build.tcl.

set root [file normalize [file join [file dirname [info script]] ..]]
set bitstream [file join $root target fpga arty_a7_top.bit]

if {![file exists $bitstream]} {
    error "missing $bitstream; run scripts/fpga_vivado.sh first"
}

open_hw_manager
connect_hw_server -allow_non_jtag

set targets [get_hw_targets]
if {[llength $targets] == 0} {
    error "no JTAG hardware target found; check the Arty A7 USB cable, power, and udev permissions"
}
open_hw_target [lindex $targets 0]

set devices [get_hw_devices xc7a35t*]
if {[llength $devices] == 0} {
    error "no xc7a35t JTAG device found on the connected hardware target"
}
set device [lindex $devices 0]

current_hw_device $device
refresh_hw_device -update_hw_probes false $device
set_property PROBES.FILE {} $device
set_property FULL_PROBES.FILE {} $device
set_property PROGRAM.FILE $bitstream $device
program_hw_devices $device
refresh_hw_device $device

close_hw_target
disconnect_hw_server
close_hw_manager

# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Unit tests of inventory selection/error handling, NOT a Vivado or hardware test.
set source_file [file join [file dirname [info script]] cascade_inventory.tcl]
proc check_case {name setup expected_code expected_message expected_closed} {
    global source_file
    set child [interp create]
    try {
        interp eval $child {
            array unset env CASCADE_*
            set argv {tools}
            set fixture_part xc7a35ticsg324-1L
            set fixture_device_part test-jtag-part
            set fixture_targets {board-low board-high}
            set fixture_devices {device0}
            set fixture_closed 0
            proc version {args} { return unit-test }
            proc get_parts {args} { return $::fixture_part }
            proc open_hw_manager {} {}
            proc close_hw_manager {} { incr ::fixture_closed }
            proc connect_hw_server {args} {}
            proc get_hw_targets {} { return $::fixture_targets }
            proc open_hw_target {target} { set ::opened $target }
            proc close_hw_target {} {}
            proc get_hw_devices {} { return $::fixture_devices }
            proc get_property {property device} { return $::fixture_device_part }
            proc exit {code} { error "EXIT:$code" }
        }
        interp eval $child $setup
        set caught [catch {interp eval $child [list source $source_file]} message]
        if {!$caught || $message ne "EXIT:$expected_code"} {
            error "FAIL: $name: expected exit $expected_code, got $message"
        }
        if {[interp eval $child {set fixture_closed}] != $expected_closed} {
            error "FAIL: $name: hardware manager cleanup mismatch"
        }
        # A failed entry point retains the error caught before it called exit.
        if {$expected_code && ![string match $expected_message [interp eval $child {set message}]]} {
            error "FAIL: $name: wrong diagnostic: [interp eval $child {set message}]"
        }
    } finally {
        interp delete $child
    }
}

set hardware_setup {
    set argv {hardware}
    set env(CASCADE_HW_SERVER) test-server
    set env(CASCADE_HW_TARGET_LO) board-low
    set env(CASCADE_HW_TARGET_HI) board-high
    set env(CASCADE_DEVICE_PART) test-jtag-part
}
check_case tools {} 0 {} 0
check_case part_missing {set fixture_part {}} 1 {*exact part unavailable*} 0
check_case missing_server {set argv {hardware}} 1 {*CASCADE_HW_SERVER*} 0
check_case two_boards $hardware_setup 0 {} 1
check_case same_board "$hardware_setup; set env(CASCADE_HW_TARGET_HI) board-low" \
    1 {*must be distinct*} 0
check_case missing_target "$hardware_setup; set fixture_targets {board-low}" \
    1 {*exact hardware target unavailable*} 1
check_case no_glob_selection "$hardware_setup; set env(CASCADE_HW_TARGET_LO) board-*" \
    1 {*exact hardware target unavailable*} 1
check_case missing_device_part "$hardware_setup; unset env(CASCADE_DEVICE_PART)" \
    1 {*CASCADE_DEVICE_PART*} 0
check_case wrong_device_part "$hardware_setup; set fixture_device_part other-jtag-part" \
    1 {*expected one*found 0*} 1
check_case missing_device "$hardware_setup; set fixture_devices {}" \
    1 {*expected one*found 0*} 1
check_case ambiguous_device "$hardware_setup; set fixture_devices {device0 device1}" \
    1 {*expected one*found 2*} 1
check_case invalid_mode {set argv {program}} 1 {*expected tools or hardware*} 0
puts PASS

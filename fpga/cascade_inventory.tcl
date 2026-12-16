# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Read-only Vivado gate. The default part comes from the existing single-Arty
# build; it is NOT a statement that an attached board or cascade design exists.
namespace eval cascade_inventory {
    proc required_env {name} {
        if {![info exists ::env($name)] || $::env($name) eq ""} {
            error "set $name explicitly; automatic hardware selection is forbidden"
        }
        return $::env($name)
    }

    proc run {mode} {
        if {$mode ni {tools hardware}} {
            error "expected tools or hardware"
        }
        set part xc7a35ticsg324-1L
        if {[info exists ::env(CASCADE_PART)]} {
            set part [required_env CASCADE_PART]
        }
        puts "Vivado: [version -short]"
        if {[lsearch -exact [get_parts -quiet $part] $part] < 0} {
            error "exact part unavailable: $part"
        }
        puts "Part available: $part"
        if {$mode eq "hardware"} {
            set server [required_env CASCADE_HW_SERVER]
            set low [required_env CASCADE_HW_TARGET_LO]
            set high [required_env CASCADE_HW_TARGET_HI]
            # JTAG PART is not necessarily the full package/speed-grade part.
            set device_part [required_env CASCADE_DEVICE_PART]
            if {$low eq $high} {
                error "lower and upper boards must be distinct exact hardware targets"
            }
            open_hw_manager
            try {
                connect_hw_server -url $server
                set targets [get_hw_targets]
                puts "Discovered targets: $targets"
                foreach target [list $low $high] {
                    if {[lsearch -exact $targets $target] < 0} {
                        error "exact hardware target unavailable: $target"
                    }
                    open_hw_target $target
                    try {
                        set matches {}
                        foreach device [get_hw_devices] {
                            if {[get_property PART $device] eq $device_part} {
                                lappend matches $device
                            }
                        }
                        if {[llength $matches] != 1} {
                            error "expected one $device_part device on $target, found [llength $matches]"
                        }
                        puts "Device available: $target / [lindex $matches 0] ($device_part)"
                    } finally {
                        close_hw_target
                    }
                }
            } finally {
                close_hw_manager
            }
        }
        puts "AVAILABLE: $mode"
    }
}

if {[catch {
    if {[llength $argv] != 1} { error "expected one inventory mode" }
    cascade_inventory::run [lindex $argv 0]
} message]} {
    puts stderr "BLOCKED: $message"
    exit 1
}
exit 0

# SPDX-License-Identifier: Apache-2.0
# Explicit, fresh-process guide repair; never a routing or signoff waiver.
namespace eval physical_lower {
    proc fail {message} { error "STOP: lower-metal guides: $message" }

    proc read_guide {path} {
        set stream [open $path r]
        try {
            set text [read $stream]
        } finally {
            close $stream
        }
        set result {}
        set name ""
        set state name
        set rectangles {}
        foreach line [split $text \n] {
            set line [string trim $line]
            if {$line eq ""} { continue }
            switch -- $state {
                name {
                    if {[dict exists $result $line]} { fail "duplicate net in $path: $line" }
                    set name $line
                    set rectangles {}
                    set state open
                }
                open {
                    if {$line ne "("} { fail "missing opening delimiter in $path" }
                    set state rectangles
                }
                rectangles {
                    if {$line eq ")"} {
                        if {![llength $rectangles]} { fail "empty guide for $name" }
                        dict set result $name [lsort $rectangles]
                        set state name
                    } else {
                        if {![regexp {^(-?[0-9]+) +(-?[0-9]+) +(-?[0-9]+) +(-?[0-9]+) +(Metal[1-4])$} $line -> x0 y0 x1 y1 layer]} {
                            fail "invalid guide rectangle in $path: $line"
                        }
                        if {$x0 >= $x1 || $y0 >= $y1} { fail "nonpositive guide rectangle in $path" }
                        lappend rectangles [list $x0 $y0 $x1 $y1 $layer]
                    }
                }
            }
        }
        if {$state ne "name" || ![dict size $result]} { fail "incomplete guide file: $path" }
        return $result
    }

    # All other guides must survive byte-for-byte modulo order/whitespace.
    # A guide is only a routing hint: actual antenna checking is still required.
    proc audit_guides {before_path after_path names} {
        set before [read_guide $before_path]
        set after [read_guide $after_path]
        if {[lsort [dict keys $before]] ne [lsort [dict keys $after]]} {
            fail "guide net census changed"
        }
        foreach name $names {
            if {![dict exists $before $name]} { fail "selected net has no guide: $name" }
        }
        dict for {name rectangles} $after {
            if {$name ni $names} {
                if {$rectangles ne [dict get $before $name]} { fail "unselected guide changed: $name" }
            } else {
                foreach rectangle $rectangles {
                    if {[lindex $rectangle 4] ni {Metal1 Metal2 Metal3}} {
                        fail "selected guide exceeds Metal3: $name"
                    }
                }
            }
        }
        puts "PHYSICAL_LOWER_GUIDES_OK selected=[llength $names] total=[dict size $after] (guides only, NOT antenna acceptance)"
    }

    proc grid_axis {coordinates} {
        if {[llength $coordinates] < 2} { fail "missing native GCell grid" }
        set origin [lindex $coordinates 0]
        set pitch [expr {[lindex $coordinates 1]-$origin}]
        if {$pitch <= 0} { fail "invalid native GCell pitch" }
        set previous $origin
        foreach coordinate [lrange $coordinates 1 end] {
            if {$coordinate-$previous != $pitch} { fail "nonuniform native GCell grid" }
            set previous $coordinate
        }
        return [list $origin $pitch]
    }

    # GRT derives a 6.3 um grid at M3, versus 7.2 um at M4 in this PDK.
    # Keep original native GCells for DRT; these are hints, not metal shapes.
    proc snap_guides {raw output names x_axis y_axis} {
        set guides [read_guide $raw]
        lassign $x_axis ox px
        lassign $y_axis oy py
        foreach name $names {
            set snapped {}
            foreach rectangle [dict get $guides $name] {
                lassign $rectangle x0 y0 x1 y1 layer
                set lx [expr {$ox+int(floor(double($x0-$ox)/$px))*$px}]
                set ly [expr {$oy+int(floor(double($y0-$oy)/$py))*$py}]
                set ux [expr {$ox+int(ceil(double($x1-$ox)/$px))*$px}]
                set uy [expr {$oy+int(ceil(double($y1-$oy)/$py))*$py}]
                if {$layer eq "Metal1"} {
                    # Below-minimum-layer pin access is one native GCell.
                    for {set x $lx} {$x < $ux} {incr x $px} {
                        for {set y $ly} {$y < $uy} {incr y $py} {
                            lappend snapped [list $x $y [expr {$x+$px}] [expr {$y+$py}] $layer]
                        }
                    }
                } elseif {$layer eq "Metal2"} {
                    # DRT models one GCell centerline per guide. A widened
                    # vertical box can put that line between pin-access cells.
                    for {set x $lx} {$x < $ux} {incr x $px} {
                        lappend snapped [list $x $ly [expr {$x+$px}] $uy $layer]
                    }
                    # One old GCell can straddle two original-grid columns.
                    # Its vertical strips need horizontal access between them.
                    if {$ux-$lx > $px} {
                        for {set y $ly} {$y < $uy} {incr y $py} {
                            lappend snapped [list $lx $y $ux [expr {$y+$py}] Metal3]
                        }
                    }
                } else {
                    for {set y $ly} {$y < $uy} {incr y $py} {
                        lappend snapped [list $lx $y $ux [expr {$y+$py}] $layer]
                    }
                    if {$uy-$ly > $py} {
                        for {set x $lx} {$x < $ux} {incr x $px} {
                            lappend snapped [list $x $ly [expr {$x+$px}] $uy Metal2]
                        }
                    }
                }
            }
            dict set guides $name [lsort -unique $snapped]
        }
        set stream [open $output {WRONLY CREAT EXCL}]
        try {
            dict for {name rectangles} $guides {
                puts $stream $name
                puts $stream "("
                foreach rectangle $rectangles { puts $stream $rectangle }
                puts $stream ")"
            }
        } finally {
            close $stream
        }
    }

    # Run in a fresh native process with the staged physical API loaded.
    # Reload the frozen input, then rip up ordinary wires, read these guides,
    # and run full DRT at Metal4: native DRT rejects partly routed databases.
    proc prepare {names output {input_state detailed}} {
        if {$input_state ni {detailed global}} {
            fail "input state must be detailed or global"
        }
        if {![llength $names] || [llength [lsort -unique $names]] != [llength $names]} {
            fail "selection must be nonempty and unique"
        }
        if {![info exists ::env(RT_MAX_LAYER)] || $::env(RT_MAX_LAYER) ne "Metal4"} {
            fail "requires the unchanged Metal4 ceiling"
        }
        if {[file exists $output] || [file exists $output.before] || [file exists $output.raw]} { fail "refusing to overwrite guide evidence" }
        if {[llength [info commands ::physical_lower::native_global_route]]} {
            fail "nested guide repair is forbidden"
        }
        set block [ord::get_db_block]
        if {$input_state eq "global"} {
            foreach candidate [$block getNets] {
                if {[$candidate getWire] ne "NULL"} {
                    fail "global input retains ordinary wires"
                }
            }
        }
        set nets {}
        foreach name $names {
            set net [$block findNet $name]
            if {$net eq "NULL" || [$net getSigType] ne "SIGNAL"} { fail "not an exact signal net: $name" }
            if {$input_state eq "detailed" && [$net getWire] eq "NULL"} {
                fail "selected net is not detailed-routed: $name"
            }
            if {[llength [$net getSWires]]} { fail "selected net has special wires: $name" }
            foreach terminal [$net getITerms] {
                set inst [$terminal getInst]
                if {[physical::antenna_diode [$inst getName] [[$inst getMaster] getName]]} {
                    physical::check_antenna_diode $inst
                }
            }
            lappend nets $net
        }
        # OpenDB/guide names escape array brackets; STA names do not.
        # Resolve the translated spellings back to the exact native objects.
        set sta_names {}
        foreach name $names {
            lappend sta_names [regsub -all {\\([\[\]])} $name {\1}]
        }
        set resolved {}
        foreach sta_net [get_nets $sta_names] {
            lappend resolved [sta::sta_to_db_net $sta_net]
        }
        if {[lsort $resolved] ne [lsort $nets]} { fail "native net patterns are not an exact selection" }
        set grid [$block getGCellGrid]
        if {$grid eq "NULL"} { fail "missing native GCell grid" }
        set x_axis [grid_axis [$grid getGridX]]
        set y_axis [grid_axis [$grid getGridY]]
        set before [physical::locations]
        write_guides $output.before
        if {$input_state eq "detailed"} {
            foreach net $nets { odb::dbWire_destroy [$net getWire] }
        }
        set_nets_to_route $sta_names
        rename ::global_route ::physical_lower::native_global_route
        proc ::global_route {args} {
            # Native GRT uses the combined maximum during layer assignment.
            # Only selected SIGNAL nets reroute; other guides are audited.
            set_routing_layers -signal Metal2-Metal3 -clock Metal2-Metal3
            uplevel 1 [list ::physical_lower::native_global_route {*}$args]
        }
        try {
            source $::env(SCRIPTS_DIR)/openroad/common/grt.tcl
            write_guides $output.raw
            physical::audit_unchanged $before
            audit_guides $output.before $output.raw $names
            snap_guides $output.raw $output $names $x_axis $y_axis
            audit_guides $output.before $output $names
        } finally {
            rename ::global_route {}
            rename ::physical_lower::native_global_route ::global_route
            # This capability narrows selected guides, not final DRT layers.
            source $::env(SCRIPTS_DIR)/openroad/common/set_routing_layers.tcl
        }
    }
}

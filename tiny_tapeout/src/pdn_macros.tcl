# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Supply ties of the hardened blocks: eight pe_nibble, the instruction memory,
# the eFPGA and the eTPU.  Each block has full-height Metal4 VPWR/VGND strap
# pairs, and no grid layer above Metal4 may reach it.  pdngen stops the top
# straps at each block's obstructions, and CutRows leaves no rail in the halo.
# After pdngen, each block strap is extended north and south across the halo
# to the nearest same-net Metal1 rail and tied to it with pdngen's own via
# stack, as pdn_sram.tcl does for the SRAM.
# config.json places every block at x mod 50 um between 10 and 41 um, so its
# strap pairs stay at least 2.8 um from the top strap pairs (11.83 to
# 18.03 um mod 50); check_clearance fails closed if that ever changes.
namespace eval pe_pdn_macros {
    # Master and instance count of every block that pdn_sram.tcl does not handle.
    variable expected {pe_nibble 8 pe_instruction_memory 1 br_efpga 1 etpu_single 1}
    variable halo 10000
    variable strap_width 2100
    # Extensions overlap their strap so the database sees one connected shape,
    # and end past the landing rail so the via stack is enclosed.
    variable overlap 1000
    variable rail_margin 360
    # Metal4 clearance to other-net special wires, above the 0.24 um wide-metal rule.
    variable clearance 1000
    variable straps {}
    variable extensions {}

    proc require {condition message} {
        if {![uplevel 1 [list expr $condition]]} {
            error "pe_pdn_macros: $message"
        }
    }

    proc coords {box} {
        return [list [$box xMin] [$box yMin] [$box xMax] [$box yMax]]
    }

    # Every hard block except the SRAM, checked against the expected inventory.
    proc instances {} {
        variable expected
        set found [dict create]
        set insts {}
        foreach inst [[ord::get_db_block] getInsts] {
            set master [$inst getMaster]
            if {![$master isBlock]} { continue }
            set name [$master getName]
            if {$name eq "RM_IHPSG13_1P_64x16_c2"} { continue }
            require {[dict exists $expected $name]} "unexpected block [$inst getName] ($name)"
            require {[$inst getOrient] in {R0 MX}} \
                "block [$inst getName] orientation [$inst getOrient], expected R0 or MX"
            dict incr found $name
            lappend insts $inst
        }
        dict for {name count} $expected {
            set n [expr {[dict exists $found $name] ? [dict get $found $name] : 0}]
            require {$n == $count} "expected $count $name, found $n"
        }
        return $insts
    }

    # Every Metal4 supply strap of every block, in die coordinates.  R0 and MX
    # keep x, and the straps run the full block height in both.
    proc collect_straps {} {
        variable straps
        variable strap_width
        set straps {}
        foreach inst [instances] {
            lassign [coords [$inst getBBox]] bx0 by0 bx1 by1
            set height [expr {$by1 - $by0}]
            foreach {mterm_name net_name} {VPWR VPWR VGND VGND} {
                set iterm [$inst findITerm $mterm_name]
                require {$iterm != "NULL"} "[$inst getName] has no $mterm_name"
                set net [$iterm getNet]
                require {$net != "NULL" && [$net getName] == $net_name} \
                    "[$inst getName] $mterm_name is not on $net_name"
                set count 0
                foreach mpin [[$iterm getMTerm] getMPins] {
                    foreach box [$mpin getGeometry] {
                        require {[[$box getTechLayer] getName] == "Metal4"} \
                            "[$inst getName] $mterm_name has non-Metal4 geometry"
                        lassign [coords $box] x0 y0 x1 y1
                        require {$x1 - $x0 == $strap_width} \
                            "[$inst getName] $mterm_name strap is [expr {$x1 - $x0}] wide"
                        require {$y0 == 0 && $y1 == $height} \
                            "[$inst getName] $mterm_name strap is not full height"
                        lappend straps [dict create inst [$inst getName] net $net_name \
                            x0 [expr {$bx0 + $x0}] x1 [expr {$bx0 + $x1}] y0 $by0 y1 $by1]
                        incr count
                    }
                }
                require {$count > 0} "[$inst getName] has no $mterm_name strap"
            }
        }
    }

    # The nearest same-net Metal1 rail past the halo that runs under the whole strap.
    proc landing_rail {net_name x0 x1 limit direction} {
        set best ""
        foreach box [[pe_pdn_sram::swire $net_name] getWires] {
            if {[$box isVia] || [[$box getTechLayer] getName] ne "Metal1"} { continue }
            lassign [coords $box] rx0 ry0 rx1 ry1
            if {$rx0 > $x0 || $rx1 < $x1} { continue }
            set y [expr {($ry0 + $ry1) / 2}]
            if {$direction eq "south" && $ry1 <= $limit && ($best eq "" || $y > $best)} { set best $y }
            if {$direction eq "north" && $ry0 >= $limit && ($best eq "" || $y < $best)} { set best $y }
        }
        return $best
    }

    # An extension must keep clear of every other-net Metal4 special wire.
    proc check_clearance {net_name box} {
        variable clearance
        lassign $box x0 y0 x1 y1
        set other [expr {$net_name eq "VPWR" ? "VGND" : "VPWR"}]
        foreach shape [[pe_pdn_sram::swire $other] getWires] {
            if {[$shape isVia] || [[$shape getTechLayer] getName] ne "Metal4"} { continue }
            lassign [coords $shape] sx0 sy0 sx1 sy1
            if {$sx0 < $x1 + $clearance && $sx1 > $x0 - $clearance &&
                $sy0 < $y1 + $clearance && $sy1 > $y0 - $clearance} {
                error "pe_pdn_macros: $net_name extension $box is within\
                    [expr {$clearance / 1000.0}] um of $other Metal4 $sx0 $sy0 $sx1 $sy1"
            }
        }
    }

    proc add_extensions {} {
        variable straps
        variable extensions
        variable halo
        variable overlap
        variable rail_margin
        set m4 [[ord::get_db_tech] findLayer Metal4]
        set vias [pe_pdn_sram::native_stack]
        set extensions {}
        foreach strap $straps {
            set net [dict get $strap net]
            set inst [dict get $strap inst]
            set x0 [dict get $strap x0]
            set x1 [dict get $strap x1]
            require {$x0 % 5 == 0 && $x1 % 5 == 0} "strap x $x0 $x1 is off the 5 nm grid"
            set cx [expr {($x0 + $x1) / 2}]
            set by0 [dict get $strap y0]
            set by1 [dict get $strap y1]
            set planned {}
            foreach direction {south north} {
                if {$direction eq "south"} {
                    set y [landing_rail $net $x0 $x1 [expr {$by0 - $halo}] south]
                    require {$y ne ""} "no $net rail south of $inst at x $cx"
                    set box [list $x0 [expr {$y - $rail_margin}] $x1 [expr {$by0 + $overlap}]]
                } else {
                    set y [landing_rail $net $x0 $x1 [expr {$by1 + $halo}] north]
                    require {$y ne ""} "no $net rail north of $inst at x $cx"
                    set box [list $x0 [expr {$by1 - $overlap}] $x1 [expr {$y + $rail_margin}]]
                }
                require {[lindex $box 3] - [lindex $box 1] < 2 * $halo} \
                    "$net extension of $inst at x $cx is [expr {([lindex $box 3] - [lindex $box 1]) / 1000.0}] um long"
                check_clearance $net $box
                lappend planned [list $direction $box $y]
            }
            set sw [pe_pdn_sram::swire $net]
            foreach item $planned {
                lassign $item direction box y
                set sbox [odb::dbSBox_create $sw $m4 {*}$box STRIPE $::odb::dbSBox_VERTICAL]
                require {$sbox != "NULL"} "cannot create extension $box"
                foreach via $vias {
                    set vbox [odb::dbSBox_create $sw $via $cx $y STRIPE]
                    require {$vbox != "NULL" && [$vbox isVia]} "cannot place [$via getName] at $cx $y"
                }
                lappend extensions [list $net $inst $direction $box $cx $y]
            }
        }
        puts "pe_pdn_macros: added [llength $extensions] block Metal4 extensions with native M1-M4 stacks"
    }

    # The x ranges that block straps cut, for the exported-pin audit.
    proc footprints {} {
        set boxes {}
        foreach inst [instances] {
            lappend boxes [coords [$inst getBBox]]
        }
        return $boxes
    }

    proc post {} {
        collect_straps
        add_extensions
    }
}

# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Tiny Tapeout single-layer grid (Metal4 straps and Metal1 rails, as the
# template's PDN_MULTILAYER 0) plus the one data SRAM.  The SRAM has 56 Metal4
# supply fingers and no grid layer above Metal4 may be used, so each finger is
# extended through the macro halo to the nearest same-net Metal1 rail and tied
# to it with the via stack pdngen itself uses for strap/rail crossings.
# pdn_macros.tcl ties the hardened blocks the same way.
source $::env(SCRIPTS_DIR)/openroad/common/io.tcl
source [file join [file dirname [info script]] pdn_macros.tcl]
source $::env(SCRIPTS_DIR)/openroad/common/set_global_connections.tcl
set_global_connections

set_voltage_domain -name CORE -power $::env(VDD_NET) -ground $::env(GND_NET)

namespace eval pe_pdn_sram {
    variable sram_path brick.data_sram.u_macro
    variable sram_master RM_IHPSG13_1P_64x16_c2
    # Macro origin and size in DBU (1 nm); config.json places it at (60.48, 80.64) N.
    variable sram_box {60480 80640 297280 145000}
    # Construction-only obstructions: the 10 um halo on every grid layer, and a
    # taller Metal4 band that keeps regular straps clear of the extensions.
    variable halo_box {50480 70640 307280 155000}
    variable band_box {50480 62500 307280 166000}
    variable halo_layers {Metal1 Metal2 Metal3 Via1 Via2 Via3}
    # Landing rails: below the macro row 16 (VGND 64.26, VPWR 68.04) and above
    # it row 41 (VPWR 158.76, VGND 162.54).
    variable rails {south {VGND 64260 VPWR 68040} north {VPWR 158760 VGND 162540}}
    variable south_end 63900
    variable north_end 162900
    variable ext_width 2100
    variable finger_width 2810
    # Extensions overlap their finger so the database sees one connected shape.
    variable overlap 1000
    variable stack {via1_2_2100_440_1_5_410_410 via2_3_2100_440_1_5_410_410 via3_4_2100_440_1_5_410_410}
    variable expected_fingers {VDD! 20 VDDARRAY! 16 VSS! 20}
    variable obstructions {}
    variable fingers {}
    variable extensions {}

    proc require {condition message} {
        if {![uplevel 1 [list expr $condition]]} {
            error "pe_pdn_sram: $message"
        }
    }

    proc coords {box} {
        return [list [$box xMin] [$box yMin] [$box xMax] [$box yMax]]
    }

    proc sram {} {
        variable sram_path
        variable sram_master
        variable sram_box
        set inst [[ord::get_db_block] findInst $sram_path]
        require {$inst != "NULL"} "missing $sram_path"
        set master [$inst getMaster]
        require {[$master getName] == $sram_master} "unexpected SRAM master [$master getName]"
        require {[$inst getOrient] == "R0"} "SRAM orientation is [$inst getOrient], expected R0"
        require {[coords [$inst getBBox]] == $sram_box} "SRAM box is [coords [$inst getBBox]], expected $sram_box"
        return $inst
    }

    proc reserve {} {
        variable obstructions
        variable halo_box
        variable band_box
        variable halo_layers
        set block [ord::get_db_block]
        set tech [ord::get_db_tech]
        sram
        require {[llength [$block getObstructions]] == 0} \
            "block already has [llength [$block getObstructions]] obstructions"
        set obstructions {}
        foreach {layer_name box} [concat [join [lmap l $halo_layers {list $l $halo_box}]] [list Metal4 $band_box]] {
            set layer [$tech findLayer $layer_name]
            require {$layer != "NULL"} "missing layer $layer_name"
            set obs [odb::dbObstruction_create $block $layer {*}$box]
            require {$obs != "NULL"} "cannot reserve $layer_name"
            lappend obstructions [list $obs $layer_name $box]
        }
        puts "pe_pdn_sram: reserved halo $halo_box on $halo_layers and Metal4 band $band_box"
    }

    proc release {} {
        variable obstructions
        set block [ord::get_db_block]
        set existing [$block getObstructions]
        require {[llength $existing] == [llength $obstructions]} \
            "expected [llength $obstructions] obstructions before release, found [llength $existing]"
        foreach item $obstructions {
            lassign $item obs layer_name box
            require {[lsearch -exact $existing $obs] >= 0} "construction obstruction on $layer_name vanished"
            set bbox [$obs getBBox]
            require {[[$bbox getTechLayer] getName] == $layer_name && [coords $bbox] == $box} \
                "construction obstruction on $layer_name changed"
            odb::dbObstruction_destroy $obs
        }
        require {[llength [$block getObstructions]] == 0} "obstructions remain after release"
        set obstructions {}
    }

    # Every Metal4 rectangle of the three SRAM supply terminals, in die coordinates.
    proc collect_fingers {} {
        variable fingers
        variable expected_fingers
        variable finger_width
        variable sram_box
        set inst [sram]
        lassign [$inst getOrigin] ox oy
        lassign $sram_box -> by0 -> by1
        set nets {VDD! VPWR VDDARRAY! VPWR VSS! VGND}
        set fingers {}
        foreach {mterm_name expected} $expected_fingers {
            set iterm [$inst findITerm $mterm_name]
            require {$iterm != "NULL"} "missing SRAM terminal $mterm_name"
            set net [$iterm getNet]
            require {$net != "NULL" && [$net getName] == [dict get $nets $mterm_name]} \
                "SRAM $mterm_name is not on [dict get $nets $mterm_name]"
            set count 0
            foreach mpin [[$iterm getMTerm] getMPins] {
                foreach box [$mpin getGeometry] {
                    require {[[$box getTechLayer] getName] == "Metal4"} "SRAM $mterm_name has non-Metal4 geometry"
                    lassign [coords $box] x0 y0 x1 y1
                    require {$x1 - $x0 == $finger_width} "SRAM $mterm_name finger is [expr {$x1 - $x0}] wide"
                    set y0 [expr {$oy + $y0}]
                    set y1 [expr {$oy + $y1}]
                    set directions {}
                    if {$y0 == $by0} { lappend directions south }
                    if {$y1 == $by1} { lappend directions north }
                    require {$directions != {}} "SRAM $mterm_name finger reaches neither macro edge"
                    lappend fingers [dict create net [$net getName] mterm $mterm_name \
                        x0 [expr {$ox + $x0}] x1 [expr {$ox + $x1}] y0 $y0 y1 $y1 directions $directions]
                    incr count
                }
            }
            require {$count == $expected} "SRAM $mterm_name has $count Metal4 fingers, expected $expected"
        }
    }

    proc swire {net_name} {
        set net [[ord::get_db_block] findNet $net_name]
        require {$net != "NULL"} "missing net $net_name"
        set swires [$net getSWires]
        require {[llength $swires] == 1} "$net_name has [llength $swires] special wires, expected 1"
        return [lindex $swires 0]
    }

    # The pdngen via stack used at regular strap/rail crossings, checked against
    # a real crossing so the copied stack matches the native one.
    proc native_stack {} {
        variable stack
        set block [ord::get_db_block]
        set vias {}
        foreach name $stack {
            set via [$block findVia $name]
            require {$via != "NULL"} "pdngen did not create $name"
            lappend vias $via
        }
        set seen {}
        foreach box [[swire VPWR] getWires] {
            if {![$box isVia]} { continue }
            set via [$box getBlockVia]
            if {$via == "NULL"} { continue }
            set name [$via getName]
            if {[lsearch -exact $stack $name] >= 0} { dict incr seen $name }
        }
        foreach name $stack {
            require {[dict exists $seen $name] && [dict get $seen $name] > 100} \
                "native stack via $name is not used on the regular VPWR grid"
        }
        return $vias
    }

    proc rail_y {net direction} {
        variable rails
        foreach {rail_net y} [dict get $rails $direction] {
            if {$rail_net == $net} { return $y }
        }
        error "pe_pdn_sram: no $direction landing rail for $net"
    }

    proc add_extensions {} {
        variable fingers
        variable extensions
        variable ext_width
        variable finger_width
        variable south_end
        variable north_end
        variable overlap
        set m4 [[ord::get_db_tech] findLayer Metal4]
        set vias [native_stack]
        set extensions {}
        set inset [expr {($finger_width - $ext_width) / 2}]
        foreach finger $fingers {
            set net [dict get $finger net]
            set sw [swire $net]
            set x0 [expr {[dict get $finger x0] + $inset}]
            set x1 [expr {$x0 + $ext_width}]
            require {$x0 % 5 == 0 && $x1 % 5 == 0} "extension x $x0 $x1 is off the 5 nm grid"
            set cx [expr {($x0 + $x1) / 2}]
            foreach direction [dict get $finger directions] {
                if {$direction == "south"} {
                    set box [list $x0 $south_end $x1 [expr {[dict get $finger y0] + $overlap}]]
                } else {
                    set box [list $x0 [expr {[dict get $finger y1] - $overlap}] $x1 $north_end]
                }
                set sbox [odb::dbSBox_create $sw $m4 {*}$box STRIPE $::odb::dbSBox_VERTICAL]
                require {$sbox != "NULL"} "cannot create extension $box"
                set y [rail_y $net $direction]
                foreach via $vias {
                    set vbox [odb::dbSBox_create $sw $via $cx $y STRIPE]
                    require {$vbox != "NULL" && [$vbox isVia]} "cannot place [$via getName] at $cx $y"
                }
                lappend extensions [list $net [dict get $finger mterm] $direction $box $cx $y]
            }
        }
        puts "pe_pdn_sram: added [llength $extensions] SRAM Metal4 extensions with native M1-M4 stacks"
    }

    # Precheck needs each exported power rectangle within 10 um of both the
    # bottom and the top die edge.  Straps cut by the SRAM or a hardened block
    # stay in the grid, but only full-height rectangles are exported.
    proc export_full_height_pins {} {
        variable band_box
        set block [ord::get_db_block]
        lassign [coords [$block getDieArea]] -> die_y0 -> die_y1
        # A block LEF obstructs Metal4 only where the block uses it, so a strap
        # may stop in the halo or over an unused block edge: it is cut by a
        # block if it touches the block widened by its halo.  pdngen stops a
        # strap at metal spacing from a cut, so every cut is widened by 1 um.
        lassign $band_box bx0 by0 bx1 by1
        set cuts [list [list $bx0 [expr {$by0 - 1000}] $bx1 [expr {$by1 + 1000}]]]
        set h [expr {$pe_pdn_macros::halo + 1000}]
        foreach box [pe_pdn_macros::footprints] {
            lassign $box x0 y0 x1 y1
            lappend cuts [list [expr {$x0 - $h}] [expr {$y0 - $h}] [expr {$x1 + $h}] [expr {$y1 + $h}]]
        }
        foreach net_name {VPWR VGND} {
            set bterm [$block findBTerm $net_name]
            require {$bterm != "NULL"} "missing BTerm $net_name"
            set bpins [$bterm getBPins]
            require {[llength $bpins] == 1} "$net_name has [llength $bpins] BPins, expected 1"
            set old [lindex $bpins 0]
            set keep {}
            set drop 0
            foreach box [$old getBoxes] {
                set layer [$box getTechLayer]
                require {[$layer getName] == "Metal4"} "$net_name pin on [$layer getName]"
                lassign [coords $box] x0 y0 x1 y1
                require {$x1 - $x0 >= 2100} "$net_name pin narrower than 2.1 um"
                if {$y0 - $die_y0 <= 10000 && $die_y1 - $y1 <= 10000} {
                    lappend keep [list $layer $x0 $y0 $x1 $y1]
                } else {
                    set cut 0
                    foreach c $cuts {
                        lassign $c cx0 cy0 cx1 cy1
                        if {$x0 < $cx1 && $x1 > $cx0 && $y0 <= $cy1 && $y1 >= $cy0} { set cut 1 }
                    }
                    require {$cut} "$net_name partial pin $x0 $y0 $x1 $y1 is not cut by the SRAM band or a block"
                    incr drop
                }
            }
            require {$drop > 0} "$net_name has no cut pin fragments"
            require {[llength $keep] >= 4} "$net_name keeps only [llength $keep] full-height pins"
            set new [odb::dbBPin_create $bterm]
            foreach k $keep {
                odb::dbBox_create $new {*}$k
            }
            $new setPlacementStatus [$old getPlacementStatus]
            odb::dbBPin_destroy $old
            puts "pe_pdn_sram: $net_name exports [llength $keep] full-height Metal4 pins, not $drop cut fragments"
        }
    }

    proc audit_layers {} {
        set allowed {Metal1 Metal2 Metal3 Metal4 Via1 Via2 Via3}
        foreach net [[ord::get_db_block] getNets] {
            foreach sw [$net getSWires] {
                foreach box [$sw getWires] {
                    if {[$box isVia]} {
                        set via [$box getTechVia]
                        if {$via == "NULL"} { set via [$box getBlockVia] }
                        set names [lmap vb [$via getBoxes] {[$vb getTechLayer] getName}]
                    } else {
                        set names [list [[$box getTechLayer] getName]]
                    }
                    foreach name $names {
                        require {[lsearch -exact $allowed $name] >= 0} \
                            "special shape on forbidden layer $name (net [$net getName])"
                    }
                }
            }
        }
    }

    proc post {} {
        release
        collect_fingers
        add_extensions
        pe_pdn_macros::post
        export_full_height_pins
        audit_layers
    }
}

pe_pdn_sram::require {$::env(PDN_MULTILAYER) == 0} "the SRAM grid replaces the single-layer template grid"
pe_pdn_sram::require {$::env(PDN_VERTICAL_LAYER) == "Metal4" && $::env(PDN_RAIL_LAYER) == "Metal1"} \
    "the SRAM grid expects Metal4 straps and Metal1 rails"
set pe_grid_args {}
if {$::env(PDN_ENABLE_PINS)} { lappend pe_grid_args -pins Metal4 }
define_pdn_grid -name stdcell_grid -starts_with POWER -voltage_domain CORE {*}$pe_grid_args
set pe_stripe_args {}
if {$::env(PDN_EXTEND_TO) == "core_ring"} { lappend pe_stripe_args -extend_to_core_ring }
if {$::env(PDN_EXTEND_TO) == "boundary"} { lappend pe_stripe_args -extend_to_boundary }
add_pdn_stripe -grid stdcell_grid -layer Metal4 \
    -width $::env(PDN_VWIDTH) -pitch $::env(PDN_VPITCH) \
    -offset $::env(PDN_VOFFSET) -spacing $::env(PDN_VSPACING) \
    -starts_with POWER {*}$pe_stripe_args
add_pdn_stripe -grid stdcell_grid -layer Metal1 -width $::env(PDN_RAIL_WIDTH) -followpins
add_pdn_connect -grid stdcell_grid -layers {Metal1 Metal4}

pe_pdn_sram::reserve
rename pdngen pe_pdn_sram_native_pdngen
proc pdngen {args} {
    pe_pdn_sram_native_pdngen {*}$args
    pe_pdn_sram::post
}

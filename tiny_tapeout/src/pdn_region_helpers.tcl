# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# Hard-block inventory of the flattened wrapper, checked by PDN_CFG before the
# grid is built.  Every block is a fixed rectangular macro that config.json
# places, so no placement region or fence is created: only the glue between
# the blocks is placed as standard cells.
namespace eval pe_regions {
    # Exact post-flatten instance path (deferred flatten keeps the dotted
    # hierarchy, and OpenDB escapes the brackets) and master of every block.
    variable blocks [dict create \
        brick.data_sram.u_macro RM_IHPSG13_1P_64x16_c2 \
        brick.cpu.u_core.u_imem pe_instruction_memory \
        brick.fabric br_efpga \
        brick.accelerator etpu_single]
    for {set k 0} {$k < 8} {incr k} {
        dict set blocks "brick.cpu.u_core.g_nib\\\[$k\\\].u_nib" pe_nibble
    }

    # Fail closed if a block is missing, renamed, duplicated or soft.
    proc members {} {
        variable blocks
        set found [dict create]
        foreach inst [[ord::get_db_block] getInsts] {
            set name [$inst getName]
            set master [$inst getMaster]
            if {![$master isBlock] && ![dict exists $blocks $name]} { continue }
            if {![dict exists $blocks $name] || [$master getName] ne [dict get $blocks $name] ||
                ![$master isBlock]} {
                error "pe_regions: unexpected macro $name ([$master getName])"
            }
            if {[dict exists $found $name]} { error "pe_regions: duplicate macro $name" }
            dict set found $name $inst
        }
        dict for {name master} $blocks {
            if {![dict exists $found $name]} { error "pe_regions: missing macro $name ($master)" }
        }
        return $found
    }
}

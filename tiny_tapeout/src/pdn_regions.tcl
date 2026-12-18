# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# GeneratePDN's database feeds placement. Validate the flattened wrapper's
# macro, eFPGA and eTPU inventory before building the single-layer grid with
# its SRAM ties and the two block fences. Full staged U integration is absent.
source [file join [file dirname [info script]] pdn_region_helpers.tcl]
pe_regions::members
source [file join [file dirname [info script]] pdn_sram.tcl]
pe_regions::create

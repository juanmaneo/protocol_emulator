# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# GeneratePDN's database feeds placement. Validate the flattened wrapper's
# hard-block inventory before building the single-layer grid with its SRAM and
# block ties. No placement region is created: every block is a fixed macro.
source [file join [file dirname [info script]] pdn_region_helpers.tcl]
pe_regions::members
source [file join [file dirname [info script]] pdn_sram.tcl]

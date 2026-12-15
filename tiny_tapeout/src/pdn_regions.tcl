# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# GeneratePDN's database feeds placement. Validate the flattened wrapper's
# macro/CPU inventory before building the unchanged default grid and CPU fence.
# Later CTS/resizer helpers are not covered: full staged U integration is absent.
source [file join [file dirname [info script]] pdn_region_helpers.tcl]
pe_regions::members
source $::env(SCRIPTS_DIR)/openroad/common/pdn_cfg.tcl
pe_regions::create

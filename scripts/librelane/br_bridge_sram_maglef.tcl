# SPDX-License-Identifier: Apache-2.0
# Builds the abstract (LEF-only) Magic view of the PDK SRAM macro used as a
# DRC blackbox via MAGIC_DRC_MAGLEFS. The full GDS is still checked by the
# official IHP KLayout deck. The output (maglef/RM_IHPSG13_1P_64x16_c2.mag) is
# committed; regenerate it manually only if the PDK SRAM LEF changes, from the
# repo root (PDK=<absolute path of target/pdk>):
#   docker run --rm --user $(id -u):$(id -g) -v $PWD:$PWD -v $PDK:$PDK -w $PWD \
#     -e PDK_ROOT=$PDK ghcr.io/librelane/librelane:3.1.0.dev8 \
#     magic -dnull -noconsole \
#     -rcfile $PDK/ihp-sg13cmos5l/libs.tech/magic/ihp-sg13cmos5l.magicrc \
#     scripts/librelane/br_bridge_sram_maglef.tcl
crashbackups disable
locking disable
set macro RM_IHPSG13_1P_64x16_c2
set here [file dirname [file normalize [info script]]]
set pdk $::env(PDK_ROOT)/ihp-sg13cmos5l
lef read $pdk/libs.ref/sg13cmos5l_sram/lef/$macro.lef
load $macro

save $here/maglef/$macro.mag
quit -noprompt

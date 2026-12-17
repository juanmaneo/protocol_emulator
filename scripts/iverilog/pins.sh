# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
# shellcheck shell=sh
# Shared pins are consumed by install.sh and check.sh, not by this source-only file.
# shellcheck disable=SC2034
# Source identity is distinct from the post-release fix: this is not an upstream HEAD build.
readonly IVERILOG_REPOSITORY=https://github.com/steveicarus/iverilog.git
readonly IVERILOG_BASE=dfeee909ed9f20b4870dd93423156c0170c0e1ff
readonly IVERILOG_FIX=708c77e540732adcef08506aee97e9005902c7bf
readonly IVERILOG_VERSION=v13_0+input-var-708c77e54073
readonly IVERILOG_PATCH_SHA256=4acc6acd1536d7ebf6128ba902d5eb5a5ee27ec1f5da932fec621e151e550a93

// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
// The public runner compiles from the repository root. Keep the exhaustive checks in one bench.
`include "spade/test/tb_alu_prefix.sv"
module tb;
  tb_alu_prefix prefix_checks();
endmodule

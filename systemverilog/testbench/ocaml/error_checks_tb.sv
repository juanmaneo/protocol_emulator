// Elaboration-only tops: each one instantiates a module with one parameter set, so iverilog
// runs the $error checks of the emitted SystemVerilog. A bad value must print the message.
// Each bad top breaks one clause of its check, so a clause that goes missing is caught.
module tb_etpu_good;
  etpu #(.ACC_W(32)) dut ();
endmodule

module tb_etpu_bad;
  etpu #(.ACC_W(4)) dut ();
endmodule

module tb_pe_cache_good;
  pe_cache #(.LINES(2)) dut ();
endmodule

module tb_pe_cache_bad;
  pe_cache #(.LINES(3)) dut ();
endmodule

module tb_pe_cache_wide;
  pe_cache #(.LINES(128)) dut ();
endmodule

// LINES=0 also causes a zero-sized unpacked array diagnostic. The runner still requires
// the explicit parameter $error; an ordinary compiler failure alone is not a pass.
module tb_pe_cache_zero;
  pe_cache #(.LINES(0)) dut ();
endmodule

module tb_br_cache_bad;
  br_cache #(.LINES(3)) dut ();
endmodule

module tb_hier_good;
  pe_cache_hier #(.L1_LINES(1), .L2_LINES(2), .L3_LINES(4)) dut ();
endmodule

module tb_hier_bad;
  pe_cache_hier #(.L1_LINES(4), .L2_LINES(2), .L3_LINES(8)) dut ();
endmodule

module tb_top_bad;
  protocol_emulator #(.SLICES(1)) dut ();
endmodule

module tb_hier_bad_order;
  pe_cache_hier #(.L1_LINES(1), .L2_LINES(4), .L3_LINES(2)) dut ();
endmodule

module tb_etpu_wide;
  etpu #(.ACC_W(40)) dut ();
endmodule

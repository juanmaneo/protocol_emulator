# Behavioral RTL for simulations, in compile order. The physical info.yaml manifest omits the
# hardened implementations because src/config.json supplies their port-only macro views instead.
pe_pkg.sv
pe_alu_slice.sv
pe_nibble.sv
pe_instruction_memory_bank.sv
pe_instruction_memory.sv
protocol_emulator.sv
pe_cpu32.sv
br_cpu_sram_client.sv
br_efpga.sv
br_efpga_client.sv
br_sram_arbiter.sv
br_sram_macro.sv
etpu.sv
etpu_port.sv
etpu_single.sv
br_brick.sv
tt_um_protocol_emulator.sv

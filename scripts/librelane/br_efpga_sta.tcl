# Post-route timing for a bridge run, split into register-to-register and pin-to-pin paths.
# Run inside the dev image after `librelane` has written target/librelane/runs/<DESIGN>/final.
# Set DESIGN (br_efpga or br_bridge), RUN (the run's final dir) and LIB (liberty of the corner).
read_liberty $::env(LIB)
foreach lib $::env(EXTRA_LIBS) { read_liberty $lib }
read_db $::env(RUN)/odb/$::env(DESIGN).odb
read_sdc $::env(RUN)/sdc/$::env(DESIGN).sdc
set_propagated_clock [all_clocks]

puts "== register to register =="
report_checks -from [all_registers -clock_pins] -to [all_registers -data_pins] -format end -group_path_count 3
puts "== input to register =="
report_checks -from [all_inputs] -to [all_registers -data_pins] -format end -group_path_count 3
puts "== register to output =="
report_checks -from [all_registers -clock_pins] -to [all_outputs] -format end -group_path_count 3
puts "== input to output (combinational) =="
report_checks -from [all_inputs] -to [all_outputs] -format end -group_path_count 3

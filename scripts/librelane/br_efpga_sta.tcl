# Post-route timing for br_efpga, split into register-to-register and pin-to-pin paths.
# Run inside the dev image after `librelane` has written target/librelane/runs/br_efpga/final.
read_liberty $::env(LIB)
read_db $::env(RUN)/odb/br_efpga.odb
read_sdc $::env(RUN)/sdc/br_efpga.sdc
set_propagated_clock [all_clocks]

puts "== register to register =="
report_checks -from [all_registers -clock_pins] -to [all_registers -data_pins] -format end -group_path_count 3
puts "== input to register =="
report_checks -from [all_inputs] -to [all_registers -data_pins] -format end -group_path_count 3
puts "== register to output =="
report_checks -from [all_registers -clock_pins] -to [all_outputs] -format end -group_path_count 3
puts "== input to output (combinational) =="
report_checks -from [all_inputs] -to [all_outputs] -format end -group_path_count 3

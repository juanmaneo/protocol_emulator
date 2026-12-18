# Makefile
# See https://docs.cocotb.org/en/stable/quickstart.html for more info

# defaults
SIM ?= icarus
FST ?= -fst # Use more efficient FST format
TOPLEVEL_LANG ?= verilog
SRC_DIR = $(abspath $(CURDIR)/../systemverilog/rtl)
# Use canonical sources: the legacy src/ aliases omit newer brick modules.
PROJECT_SOURCES = br_efpga.sv br_efpga_client.sv br_sram_arbiter.sv br_cache.sv br_sram_macro.sv br_bridge.sv pe_pkg.sv pe_alu_slice.sv pe_nibble.sv pe_instruction_memory_bank.sv pe_instruction_memory.sv protocol_emulator.sv pe_cpu32.sv pe_cache.sv pe_cache_bridge.sv pe_cache_hier.sv etpu.sv etpu_port.sv etpu_dual.sv br_etpu_grid.sv br_cpu_sram_client.sv etpu_single.sv br_brick.sv ../tiny_tapeout/tt_um_protocol_emulator.sv

ifneq ($(GATES),yes)

# RTL simulation:
SIM_BUILD				= sim_build/rtl
VERILOG_SOURCES += $(addprefix $(SRC_DIR)/,$(PROJECT_SOURCES))
# The PDK SRAM macro is not installed in CI, so the RTL run uses a stand-in for it.
VERILOG_SOURCES += $(CURDIR)/RM_IHPSG13_1P_64x16_c2_sim.sv

else

# Gate level simulation:
SIM_BUILD				= sim_build/gl
COMPILE_ARGS    += -DGL_TEST
COMPILE_ARGS    += -DFUNCTIONAL
COMPILE_ARGS    += -DSIM
# Cell models for the PDK in $(PDK) (ihp-sg13cmos5l or ihp-sg13g2), e.g. sg13cmos5l_stdcell.v
PDK ?= ihp-sg13cmos5l
PDK_CELL_PREFIX = $(patsubst ihp-%,%,$(PDK))
PDK_LIBS_REF = $(PDK_ROOT)/$(PDK)/libs.ref
VERILOG_SOURCES += $(PDK_LIBS_REF)/$(PDK_CELL_PREFIX)_io/verilog/$(PDK_CELL_PREFIX)_io.v
# Newer PDK versions ship the UDP (user-defined primitive) models in a separate file
VERILOG_SOURCES += $(wildcard $(PDK_LIBS_REF)/$(PDK_CELL_PREFIX)_stdcell/verilog/$(PDK_CELL_PREFIX)_udp.v)
VERILOG_SOURCES += $(PDK_LIBS_REF)/$(PDK_CELL_PREFIX)_stdcell/verilog/$(PDK_CELL_PREFIX)_stdcell.v

# this gets copied in by the GDS action workflow
VERILOG_SOURCES += $(CURDIR)/gate_level_netlist.v
# The netlist keeps the data SRAM as a hard macro instance, so it needs the PDK's model of it.
PDK_SRAM_VERILOG = $(PDK_LIBS_REF)/$(PDK_CELL_PREFIX)_sram/verilog
VERILOG_SOURCES += $(PDK_SRAM_VERILOG)/RM_IHPSG13_1P_64x16_c2.v $(PDK_SRAM_VERILOG)/RM_IHPSG13_1P_core_behavioral.v
# The nibbles, instruction memory, eFPGA and eTPU are hardened blocks; the top netlist instantiates
# them, so the run needs their unpowered gate-level netlists too.
VERILOG_SOURCES += $(wildcard $(CURDIR)/../tiny_tapeout/src/macros/*/*.nl.v)

endif

# Allow sharing configuration between design and testbench via `include`:
COMPILE_ARGS 		+= -I$(SRC_DIR)

# Include the testbench sources:
VERILOG_SOURCES += $(CURDIR)/tb.v
TOPLEVEL = tb

# List test modules to run, separated by commas and without the .py suffix:
COCOTB_TEST_MODULES = test

# include cocotb's make rules to take care of the simulator setup
include $(shell cocotb-config --makefiles)/Makefile.sim

# SRAM macro unit tests (test_sram_macro.py). The stand-in always runs. The PDK model runs when it is
# installed under target/pdk (scripts/tt_precheck.sh), and then the wrapper suite also runs on it.
# Each run has its own build directory and results file. The cocotb icarus rule runs check_results
# on the results file, so a failed test fails make.
SRAM_TOP = tb_sram_macro
SRAM_PDK_DIR ?= $(CURDIR)/../target/pdk/ihp-sg13cmos5l/libs.ref/sg13cmos5l_sram/verilog
SRAM_PDK_FILES := $(wildcard $(SRAM_PDK_DIR)/RM_IHPSG13_1P_64x16_c2.v $(SRAM_PDK_DIR)/RM_IHPSG13_1P_core_behavioral.v)

sram:
	$(MAKE) sim SIM_BUILD=sim_build/sram_stub TOPLEVEL=$(SRAM_TOP) COCOTB_TEST_MODULES=test_sram_macro COCOTB_RESULTS_FILE=results_sram_stub.xml VERILOG_SOURCES="RM_IHPSG13_1P_64x16_c2_sim.sv tb_sram_macro.sv"

sram-pdk:
	$(MAKE) sim SIM_BUILD=sim_build/sram_pdk TOPLEVEL=$(SRAM_TOP) COCOTB_TEST_MODULES=test_sram_macro COCOTB_RESULTS_FILE=results_sram_pdk.xml VERILOG_SOURCES="$(SRAM_PDK_FILES) tb_sram_macro.sv"

wrapper-pdk:
	$(MAKE) sim SIM_BUILD=sim_build/pdk_wrapper COCOTB_RESULTS_FILE=results_pdk_wrapper.xml VERILOG_SOURCES="../systemverilog/tools/timeunit.sv $(addprefix $(SRC_DIR)/,$(PROJECT_SOURCES)) $(SRAM_PDK_FILES) tb.v"

all: sram
ifeq (2,$(words $(SRAM_PDK_FILES)))
all: sram-pdk wrapper-pdk
endif

clean::
	@$(RM) -r sim_build/sram_stub sim_build/sram_pdk sim_build/pdk_wrapper
	@$(RM) results_sram_stub.xml results_sram_pdk.xml results_pdk_wrapper.xml

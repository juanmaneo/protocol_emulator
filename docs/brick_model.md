# Brick model

This is the Rust model of one Matriochki brick, the machine that `rtl/br_brick.sv` builds from a
32-bit CPU, four bridges, four eTPUs and four eFPGAs. It is the reference for the other language
ports. The code is `crates/protocol_emulator/src/brick.rs` and `src/brick/`, and
`protocol_emulator --brick` runs a program on it.

The spec is [architecture.md](architecture.md) (Target, Bridge block, eTPU, Grid routing, Cache
hierarchy) and [isa.md](isa.md) (sections 3.3 and 6.1). In the runs of section 10, events and
values match the RTL, except where the RTL reads SRAM that was never written (item 4 of section 9).
The busy times of eTPU jobs, the serial client and the fabric outputs match too. LD and ST cycle
counts do not. Section 9 lists every difference.

## 1. What is modelled

| Block | Model | RTL |
| --- | --- | --- |
| 32-bit CPU | `Cpu<8, CpuPort>`: the existing 8-slice model, with its data memory served by the bridges | `pe_cpu32` |
| Bridge | 64 × 16 SRAM and a round-robin arbiter with four clients: the CPU (client 0), two eTPU ports (clients 1 and 2) and the eFPGA serial client (client 3) | `br_bridge` without its cache, `br_sram_arbiter`, SRAM |
| eTPU | `EtpuDual`: one `etpu::Etpu` matrix unit, two operand ports and an edge-triggered start | `etpu_dual`, `etpu_port`, `etpu` |
| eFPGA | four LUT4 cells, each with an optional output register, a 16-line bus, a 176-bit scan chain and a serial client | `br_efpga`, `br_efpga_client` |

Not modelled: the caches (`br_cache` on client 0 of each bridge, and `pe_cache_hier` between the
CPU and the bridges) and the brick link (`HAS_LO`, `HAS_HI`; the model is a stand-alone brick). The
arbiter is plain round robin. The RTL's masking of clients 1 to 3 on a client-0 read, and `cpu_yield`,
are not modelled (section 9, item 3).

## 2. API

```rust
use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};

let mut brick = Brick::new(); // Brick::with_job(job) sets the eTPU job instead
brick.load(&words)?;            // CPU program, as Cpu::load
brick.load_config(1, &config)?; // 177 clocks; FabricConfig::lut, route_ext and route_int
brick.set_ext_in(1, 0b01);      // ext_in[0] of bridge 1
brick.step()?;                  // one clock; Err(Trap) on the clock that traps
brick.ext_out(1);               // this clock's ext_out of bridge 1
brick.etpu_busy(0);
brick.word(addr);               // CPU view of a 32-bit word, without an access
brick.sram(bridge, word);       // one SRAM word, without an access
```

`Cpu` is now `Cpu<SLICES, M>`, where `M: DataMemory` serves the data memory. `M` defaults to
`IdealMemory`, so `Cpu::<8>::new()` and `Cpu::<2>::new()` behave as before. `Cpu::run` and
`Cpu::step` are no longer `const fn`, because they call the memory trait.

## 3. Memory map

CPU word address `a` (7 bits, 0 to 127) selects:

- bridge `a[6:5]`: 0 North, 1 East, 2 West, 3 South;
- SRAM word `2 · a[4:0]` for bits 15:0 of the 32-bit word, and SRAM word `2 · a[4:0] + 1` for
  bits 31:16.

So CPU address 0 is bridge 0, SRAM words 0 and 1. CPU address 35 is bridge 1, SRAM words 6 and 7.
CPU address 127 is bridge 3, SRAM words 62 and 63.

eTPU addresses are SRAM word addresses (6 bits) on the bridge that runs the job, and they wrap
modulo 64. They share storage with the CPU words. With the default job, the operands are CPU word 0
(row 0 at SRAM 0, row 1 at SRAM 1), the stream is CPU word 1 (SRAM 2 and 3), and the results are
CPU word 2 (R0: SRAM 4 low, 5 high) and CPU word 3 (R1: SRAM 6 low, 7 high).

## 4. eFPGA

### 4.1 Configuration

The scan chain has `CFG_BITS` = 176 bits. Bit `n` is numbered as in the header of `rtl/br_efpga.sv`.
`load_config` shifts bit 175 first and bit 0 last, one bit per clock, then makes one update clock:
177 clocks in all. On the update clock, the active configuration takes the chain. Every brick
block runs during these clocks, so a loaded program keeps running. A fabric starts with an all-zero
configuration, which drives zero on every output.

| Bits | Field |
| --- | --- |
| 33i + 0 .. 15 | truth table of LUT i (i = 0 to 3). The output is truth bit `in0 + 2·in1 + 4·in2 + 8·in3` |
| 33i + 16 + 4k .. +3 | bus line of input k of LUT i (k = 0 to 3) |
| 33i + 32 | 1: LUT i drives its output register. 0: it drives its combinational value |
| 132 + 4j .. +3 | bus line that drives `ext_out[j]` (j = 0 to 7) |
| 164 + 4m .. +3 | bus line that drives internal output m: 0 `bit_in`, 1 `shift`, 2 `go` |

Bus lines (4-bit select, 0 to 15):

| Line | Carries |
| --- | --- |
| 0 and 15 | constant 0 |
| 1 to 8 | `ext_in[0]` to `ext_in[7]` |
| 9 to 12 | LUT 0 to LUT 3 (see the rules below) |
| 13 | `busy` of the serial client |
| 14 | `rsp_bit` of the serial client |

Evaluation, per clock:

- A LUT input on lines 9 to 12 reads the LUT's register, not its output. So a LUT never depends
  combinationally on another LUT, and a configuration cannot make a combinational loop. A LUT that
  feeds another LUT takes one clock.
- A LUT's output is its register when its register bit is set, and its truth-table value on its
  inputs otherwise. An output route on lines 9 to 12 takes this output.
- Outputs are combinational. Each external and internal output takes the value of its selected
  bus line in the same clock, so `ext_out` follows `ext_in` without a clock delay.
- At the clock edge, each LUT register takes its truth-table value on its inputs.

### 4.2 Serial client

The fabric drives `bit_in`, `shift` and `go` and reads `busy` and `rsp_bit`. Both are registers,
so no loop through the fabric is combinational. The client is `br_efpga_client`, and it is arbiter
client 3 of its bridge.

- While idle, each clock with `shift` high moves `bit_in` into a 23-bit command, `{write,
  addr[5:0], wdata[15:0]}`, write bit first. The same clock moves the response register left one
  bit. `rsp_bit` is bit 15 of the response.
- A rising `go` (high on this clock, low on the last) starts the command while the client is idle.
  Shifts and `go` edges are ignored while it is busy. A later `go` with no new shifts sends the same
  command again.
- After `go`, the client presents its request on the bridge until the grant, then waits for the
  response. Uncontended, it is busy for 3 clocks: the grant clock, the wait and the response clock.
- A write's response is the word written. After a command, 16 shifts read the response MSB first.

## 5. eTPU

### 5.1 Ports, start and select

Each eTPU has two operand ports, a and b. Each port is one bridge client, as in
`rtl/br_etpu_grid.sv` and the eTPU table of [architecture.md](architecture.md#etpu):

| eTPU | Port a | Port b |
| --- | --- | --- |
| 0 | North, client 1 | East, client 1 |
| 1 | North, client 2 | West, client 1 |
| 2 | South, client 1 | East, client 2 |
| 3 | South, client 2 | West, client 2 |

The start and select bits come from the eFPGA outputs of bridges 0 and 3, as set in
`rtl/br_brick.sv` (lines 120 and 121). `docs/architecture.md` does not fix these bits. The RTL's
choice is a user decision (see the header of `rtl/br_brick.sv`):

| eTPU | start | sel |
| --- | --- | --- |
| 0 | bridge 0, `ext_out[0]` | bridge 0, `ext_out[1]` |
| 1 | bridge 0, `ext_out[2]` | bridge 0, `ext_out[3]` |
| 2 | bridge 3, `ext_out[0]` | bridge 3, `ext_out[1]` |
| 3 | bridge 3, `ext_out[2]` | bridge 3, `ext_out[3]` |

`sel` 0 runs the job on port a and `sel` 1 on port b. Bridges 0 and 3 hold port a of every eTPU,
so with `sel` 0 the job reads the SRAM of bridge 0 or 3.

### 5.2 Start

A job is accepted on a clock where `start` is high, `start` was low on the clock before, and both
ports are idle. `sel` is read on that clock and picks the port for the whole job. Busy is high from
the next clock. A `start` while busy is ignored, and a `start` held high runs one job.

### 5.3 Job

The brick's `ETPU_*` parameters give every eTPU the same job: base address 0, stream address 2,
stream count 2 and result address 4 (`EtpuJob::default`). The port then runs:

1. Read SRAM `base` and `base + 1`. Issue LOAD for each, as weight row 0 and then row 1. Each word
   holds two INT8 values, low byte first.
2. For each of the `stream_count` words from `stream_addr`: read it, and issue STREAM for it.
3. Issue READ twice. R0 and R1 are the ReLU of accumulator rows 0 and 1, each 32 bits. The
   accumulators clear after R1.
4. Write R0 low, R0 high, R1 low and R1 high to `result_addr` to `result_addr + 3`.

`done` is a one-clock pulse on the clock after the response to the last write. Busy falls on the
same edge.

### 5.4 Timing

Each request is one bridge access. Each clock that a request waits for its grant adds one busy
clock. Uncontended, the busy time is 26 + 4N clocks for N stream words:

| Part | Clocks |
| --- | ---: |
| Step 1: two reads, each a request and two waits, then two LOAD clocks | 8 |
| Step 2: per stream word, a request, two waits and a STREAM | 4 N |
| Step 3: READ, two waits, READ, two waits | 6 |
| Step 4: four writes, each a request and two waits | 12 |
| Total | 26 + 4 N |

The matrix unit applies an operation one clock after it is presented, and a READ's value is valid
two clocks after it is presented (`crates/etpu/src/lib.rs`, `Etpu::step`). That is why step 3 takes
6 clocks. The RTL measures the same busy time for N = 0, 1, 2 and 3: 26, 30, 34 and 38 clocks.

## 6. Clocking

`Brick::step` advances one clock. Every block reads the state from the start of the clock:

1. The bridges present their responses, and the CPU steps and presents its request, if any.
2. The fabric outputs are computed from the state at the start of the clock and the external inputs.
3. The requests are collected: the CPU, the eTPU ports and the serial clients.
4. Each bridge grants one request. Its round robin starts at the client after the last grant.
5. The CPU's grant is recorded. The eTPUs, serial clients, fabrics and bridges then take the edge.

A grant in clock `g` performs its access on the edge that ends `g`, and its response is visible in
clock `g + 2`. `cycles()` counts every clock, including the trapping one. After a trap the CPU
stops, and the bridges, eTPUs and fabrics keep clocking. In `rtl/br_brick.sv`, `trap` is an output
of the CPU alone, and no other block takes it.

## 7. Loads and stores

- A 32-bit access is two 16-bit accesses on client 0 of the bridge that holds the word, low half
  first. The high half is requested in the clock that the low response arrives.
- EX stalls until the high response. Uncontended, an access is presented in its first EX clock `c`
  and completes at `c + 4`, so EX holds for 5 clocks. Two accesses in a row complete 5 clocks apart.
  The `ld` or `st` event is printed in the clock that completes the access.
- A write commits on the grant of each half. A read takes each half when it is granted.
- The two halves are separate accesses, so a read can tear. Two writes by other clients, one to each
  half and granted in that order between the two reads, can give an old low half with a new high
  half. `rtl/pe_cache_bridge.sv` describes this race.
- The model's SRAM starts at zero. The RTL's PDK SRAM model powers up with X (section 9).

## 8. Command line, trace and events

```text
protocol_emulator --brick [--events] <program.hex> <cycles> [pins-in]
```

`--slices` must be 8 or omitted, since the brick's CPU is the 32-bit CPU.

- Trace (default): one line per clock that does not trap, `cycle pc pins_out`, as in
  [isa.md section 6](isa.md#6-trace-format). `cycle` counts brick clocks from 1. For a program
  without LD or ST, the trace is the same as `--slices 8`. A test checks every example that has no
  memory access.
- Events (`--events`): the events of [isa.md section 6.1](isa.md#61-events), `out XX`,
  `ld AA VVVVVVVV`, `st AA VVVVVVVV` and `trap PP WWWW`. Within a clock the order is out, then ld
  or st, then trap. A trap ends the CLI run with exit status 1 and a message on stderr, as with
  `--slices 8`. The library keeps clocking the bridges, eTPUs and fabrics after a trap (section 6).

Example, `examples/mem_rw.hex`:

```text
st 03 0000005A
st 45 000000C3
ld 03 0000005A
out 5A
ld 45 000000C3
out C3
```

The CLI never loads an eFPGA configuration, so no eTPU starts from it. The library does that.

## 9. Differences from the RTL

Each difference below is measured in section 10 unless it is marked "by construction".

1. **LD and ST latency.** The model completes every access 4 clocks after it is presented, so EX
   holds 5 clocks. The RTL, with the grid caches (`pe_cache_hier`) and the bridge caches in front
   of the SRAM, responds 10 clocks after acceptance for a store and for a load that misses, and 1
   clock after acceptance for a load that hits. In the runs of section 10 the events are the same.
   The cycles of programs with LD or ST are not, so compare those by events.
2. **Caches.** The model has no cache state. The RTL caches are write-through and snoop foreign
   writes (see [architecture.md](architecture.md#cache-hierarchy)). By the spec's snoop and poison
   rules, a cache returns the SRAM's value, so the caches change timing and not values, for the same
   grant order (item 3). Section 10 covers hits and misses of one client, not races.
3. **Arbitration under contention.** In the cycle that `br_bridge` accepts a client-0 read, it masks
   clients 1 to 3 from the arbiter. In the next cycle, if they request, client 0 is held
   (`cpu_yield`). The model uses plain round robin. Uncontended timing matches. Contended timing,
   and the value of a racing access, can differ.
4. **SRAM power-up.** The model's SRAM is zero. The PDK model powers up with X. A job that reads an
   unwritten word differs. The cross-check job with stream count 3 reads SRAM word 4, which is not
   yet written, and its R0 is X in the RTL. The model reads zero there (test
   `a_stream_word_that_was_never_written_reads_as_zero`).
5. **Fabric.** The layout was checked against the header of `rtl/br_efpga.sv`. The configurations
   of section 10 were compared. Other networks were not compared with the RTL.
6. **Brick link.** Not modelled. The model is a stand-alone brick: `HAS_LO` and `HAS_HI` are clear,
   as in `tb/tb_br_brick.sv`.
7. **Program load.** `tb/tb_br_brick.sv` writes the program one word per clock while reset is held.
   The model loads it at once. Cycle counts start after reset in both.
8. **Start and select bits.** The model uses the bits of section 5.1, which the RTL uses too. The
   docs do not fix them (section 5.1).

## 10. Cross-check against the RTL

The cross-check bench is scratch. It is not in `tb/` or `scripts/sv_check.sh`; it lives in the
ignored `target/tmp/xcheck/` directory, so this section cannot be re-run from a clean checkout.
Moving the bench into `tb/` is a decision for the user. It instantiates `br_brick` with the PDK SRAM model, as
`tb/tb_br_brick.sv` does, loads a program into instruction memory during reset, and prints the
events of section 8.

Method, from the repository root:

1. Compile with Icarus Verilog 13.0, `-g2012 -DFUNCTIONAL`, `scripts/timeunit.sv`, the RTL files
   of the brick section of `scripts/sv_check.sh`, the bench, and the PDK files
   `RM_IHPSG13_1P_64x16_c2.v` and `RM_IHPSG13_1P_core_behavioral.v`.
2. Run `vvp -n <sim> +PROG=<listing> +LIMIT=<clocks>`. The listing is the `.hex` padded with `E000`
   to 64 words. The job and LUT runs take a plusarg each (`+JOB=1`, `+LUT=1|2|3`, `+SERIAL=1`).
3. Compare the event lines with `protocol_emulator --brick --events <program.hex> <cycles>`. The
   events must match in order, and the shorter list must be a prefix of the longer one.

| Run | RTL and model | Result |
| --- | --- | --- |
| `examples/mem_rw.hex` | 6 events | match |
| `examples/trap.hex` | 2 events, model exit status 1 | match |
| Stores and loads through all four bridges, then `out` | 12 events | match |
| One store, then four loads of the same word | 5 events | match |
| Loop of store, load and `out` | model: 427 events in 2000 cycles; RTL: 1056 events in 6000 clocks | all 427 model events match |
| eTPU job, stream counts 0, 1, 2, 3 | busy 26, 30, 34, 38 clocks; R0 0, 6, 6; 3: RTL X | busy matches for all four; R0 matches for 0, 1 and 2; 3 differs (item 4) |
| LUT, AND of two inputs | output 0, 0, 0, 1 | same as `lut_and_of_two_external_inputs_drives_external_output_zero` |
| LUT, registered, one clock late | output 0, 1, 1, 0 | same as `registered_lut_output_follows_its_input_one_clock_later` |
| LUT chain, the second reads the first LUT's register | output 1, 1, 0 | same as `lut_inputs_read_the_registered_value_of_other_luts` |
| Serial client: write `BEEF` to word 5, then read it | busy 3 and 3; write response `BEEF`; read `BEEF` | same as `serial_client_writes_and_reads_the_bridge_sram_in_three_clocks` |

Store and load latency was measured with the bench's stamps: a store responds in 10 clocks, and a
repeated load responds in 1 clock. Section 9, item 1, gives the model's 4.

Not cross-checked: contended arbitration, the serial client under contention, fabric configurations
other than the three LUT runs and the serial run, the read tear (section 7), SRAM power-up content,
and the brick link.

## 11. Tests

- `crates/protocol_emulator/tests/brick.rs` covers the address map and both halves of each SRAM
  word, loads and stores through each bridge, the five-clock EX stall, the eTPU job (values, busy
  time, each port, address wrap and the edge-triggered start), the fabric (LUTs, registers, the
  chain and the bit layout), the serial client, traps and argument errors.
- `crates/protocol_emulator/tests/brick_cli.rs` covers the command line: the trace against
  `--slices 8`, the events, the trap status and the argument errors.

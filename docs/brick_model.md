# Brick model

This is the Rust model of the proposed Matriochki brick: one 32-bit CPU, a single shared 64 × 16
data SRAM, one eFPGA and one single-client eTPU. The current top-level RTL has not yet been updated
to this architecture; this model follows [architecture.md](architecture.md), not the superseded
four-bridge RTL. The code is `crates/protocol_emulator/src/brick.rs` and `src/brick/`.

`protocol_emulator --brick` runs a program on the model. The CPU ISA is in [isa.md](isa.md). The
model is cycle-stepped, but omits the RTL cache hierarchy, so memory latency is intentionally not
cycle-equivalent to a future integrated implementation.

## 1. What is modelled

| Block | Model | Intended hardware role |
| --- | --- | --- |
| CPU | `Cpu<8, CpuPort>`: one shared-fetch 32-bit CPU | `pe_cpu32` |
| Shared memory | One 64 × 16 SRAM with a three-client round-robin arbiter: CPU (0), eTPU (1), eFPGA serial client (2) | Standalone SRAM macro and minimum shared-memory interface |
| eTPU | `EtpuSingle`: one matrix unit, one sequencer and one SRAM client | One `etpu` / `etpu_port` instance, not `etpu_dual` |
| eFPGA | Four LUT4 cells, optional output registers, a 16-line bus and a 176-bit scan chain | `br_efpga` and `br_efpga_client` |

The model has no caches, physical I/O ring, or Tiny Tapeout pin mux. It models one SRAM arbiter,
not a standalone Bridge or cache hierarchy.

## 2. API

```rust
use protocol_emulator::brick::{Brick, EtpuJob, FabricConfig};

let mut brick = Brick::new(); // Brick::with_job(job) sets the eTPU job instead
brick.load(&words)?;             // CPU program, as Cpu::load
brick.load_config(&config)?;     // 177 clocks; FabricConfig::lut, route_ext and route_int
brick.set_ext_in(0b01);          // eFPGA external input bus
brick.step()?;                   // one clock; Err(Trap) on the clock that traps
brick.ext_out();                 // this clock's external output bus
brick.etpu_busy();
brick.word(addr);                // CPU view of a 32-bit word, without an access
brick.sram(word);                // one 16-bit SRAM word, without an access
```

`Cpu` is now `Cpu<SLICES, M>`, where `M: DataMemory` serves the data memory. `M` defaults to
`IdealMemory`, so `Cpu::<8>::new()` and `Cpu::<2>::new()` behave as before. `Cpu::run` and
`Cpu::step` are no longer `const fn`, because they call the memory trait.

## 3. Memory map

The SRAM holds 64 × 16-bit words. CPU data-memory addresses 0 through 31 map to pairs of SRAM
words: CPU word `a` uses SRAM word `2a` for bits 15:0 and `2a + 1` for bits 31:16. Addresses
32 through 127 are outside this baseline memory map: reads return zero and writes are ignored,
without wrapping or aliasing. The eTPU and eFPGA use 6-bit SRAM word addresses and therefore address
the same 64-word storage.

With the default eTPU job, SRAM words 0 and 1 hold the two operand rows, words 2 and 3 hold stream
data, and words 4 through 7 receive the two 32-bit results (low half first).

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
client 2 of the shared SRAM arbiter.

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

The target has one eTPU sequencer with one SRAM client; there is no port selector or second
sequencer. A rising edge on eFPGA `ext_out[0]` starts a job. The model uses one fixed `EtpuJob`
address set and the same shared SRAM as the CPU and eFPGA.

### 5.2 Start

A job is accepted on a clock where `start` is high, `start` was low on the clock before, and the
single eTPU SRAM client is idle. There is no port selector. Busy is high from the next clock. A
`start` while busy is ignored, and a `start` held high runs one job.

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

1. The shared SRAM arbiter presents the client's response, and the CPU steps and presents its
   request, if any.
2. The fabric outputs are computed from the state at the start of the clock and the external inputs.
3. The CPU, eTPU and eFPGA serial-client requests are collected.
4. The three-client arbiter grants at most one request, starting its round robin after the last grant.
5. The CPU's grant is recorded. The eTPU, serial client, fabric and arbiter then take the edge.

A grant in clock `g` performs its access on the edge that ends `g`, and its response is visible in
clock `g + 2`. `cycles()` counts every clock, including the trapping one. After a trap the CPU
stops, while the shared-memory client logic and fabric keep clocking. This is model behavior; the
production RTL has not yet been updated to the proposed brick architecture.

## 7. Loads and stores

- A 32-bit access is two 16-bit accesses through the shared SRAM arbiter, low half first. The high
  half is requested in the clock that the low response arrives.
- EX stalls until the high response. Uncontended, an access is presented in its first EX clock `c`
  and completes at `c + 4`, so EX holds for 5 clocks. Two accesses in a row complete 5 clocks apart.
  The `ld` or `st` event is printed in the clock that completes the access.
- A write commits on the grant of each half. A read takes each half when it is granted.
- The two halves are separate accesses, so a read can tear. Writes by other clients granted between
  the low- and high-half reads can produce a mixed 32-bit value.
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
8. **eTPU start wiring.** The model starts the eTPU from eFPGA `ext_out[0]` (section 5.1). This is
   the proposed architecture contract, not a verified connection in the superseded RTL.

## 10. Historical cross-check against the superseded RTL

The following results are from a scratch bench for the old four-bridge/four-eTPU RTL. They do not
validate the current proposed single-SRAM/single-eTPU architecture. The cross-check bench is not
tracked and cannot be rerun from a clean checkout.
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

- `crates/protocol_emulator/tests/brick.rs` covers the single-SRAM map and endianness, out-of-range
  behavior, CPU loads/stores, one eTPU job on its single client, and the eFPGA serial client sharing
  the same memory. Detailed LUT, sequencer and SRAM-arbiter behavior also has module unit tests.
- `crates/protocol_emulator/tests/brick_cli.rs` covers the command line: the trace against
  `--slices 8`, the events, the trap status and the argument errors.

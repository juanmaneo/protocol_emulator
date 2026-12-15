# Brick model

The cycle-stepped Rust model implements the [Matriochki brick](architecture.md): a 32-bit CPU,
one 64 × 16 data SRAM, one eFPGA and one eTPU. The OCaml and SystemC models use the same topology.
The Rust implementation is in `crates/protocol_emulator/src/brick.rs` and its `brick/` subdirectory.
Run it with `protocol_emulator --brick`. See [status](STATUS.md) for RTL integration and validation.

## 1. What is modelled

| Block | Model | Intended hardware role |
| --- | --- | --- |
| CPU | `Cpu<8, CpuPort>`: one shared-fetch 32-bit CPU | `pe_cpu32` |
| Shared memory | One 64 × 16 SRAM with a three-client round-robin arbiter: CPU (0), eTPU (1), eFPGA serial client (2) | Standalone SRAM macro and minimum shared-memory interface |
| eTPU | `EtpuSingle`: one matrix unit, one sequencer and one SRAM client | One `etpu` and one `etpu_port` instance |
| eFPGA | Four LUT4 cells, optional output registers, a 16-line bus and a 176-bit scan chain | `br_efpga` and `br_efpga_client` |

The model exposes logical CPU and fabric I/O. Harness pin multiplexing and the physical I/O
corridor are outside the model. The TT RTL wrapper additionally enables an optional fourth SRAM
client for [pin-accessible preload/live refill](info.md#serial-sram-host-port); that synchronous
host transport and its separate reset domain are not implemented by these software models.
Model memory setters are not evidence for the host path; its pin-only RTL benches are.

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

The scan chain has `CFG_BITS` = 176 bits. Bit `n` is numbered as in the header of `systemverilog/rtl/br_efpga.sv`.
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
so no loop through the fabric is combinational. The serial adapter models `br_efpga_client` and uses arbiter client 2.

- While idle, each clock with `shift` high moves `bit_in` into a 23-bit command, `{write,
  addr[5:0], wdata[15:0]}`, write bit first. The same clock moves the response register left one
  bit. `rsp_bit` is bit 15 of the response.
- A rising `go` (high on this clock, low on the last) starts the command while the client is idle.
  Shifts and `go` edges are ignored while it is busy. A later `go` with no new shifts sends the same
  command again.
- After `go`, the client presents its request to the SRAM arbiter until the grant, then waits for the
  response. Uncontended, it is busy for 3 clocks: the grant clock, the wait and the response clock.
- A write's response is the word written. After a command, 16 shifts read the response MSB first.

## 5. eTPU

### 5.1 SRAM port

One sequencer accesses the same shared SRAM as the CPU and eFPGA.

### 5.2 Start

A rising edge on eFPGA `ext_out[0]` starts the configured job if the sequencer is idle. Busy is high
from the next clock. A start while busy is ignored, and a start held high runs one job.

### 5.3 Job

`EtpuJob::default` sets base address 0, stream address 2, stream count 2 and result address 4. The
sequencer then runs:

1. Read SRAM `base` and `base + 1`. Issue LOAD for each, as weight row 0 and then row 1. Each word
   holds two INT8 values, low byte first.
2. For each of the `stream_count` words from `stream_addr`: read it, and issue STREAM for it.
3. Issue READ twice. R0 and R1 are the ReLU of accumulator rows 0 and 1, each 32 bits. The
   accumulators clear after R1.
4. Write R0 low, R0 high, R1 low and R1 high to `result_addr` to `result_addr + 3`.

`done` is a one-clock pulse on the clock after the response to the last write. Busy falls on the
same edge.

### 5.4 Timing

Each request is one SRAM access. Each clock that a request waits for its grant adds one busy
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
6 clocks. The RTL measures the sequencer busy time for N = 0, 1, 2 and 3: 26, 30, 34 and 38 clocks.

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
stops, while the shared-memory client logic and fabric keep clocking. Physical timing and I/O multiplexing are outside this model.

## 7. Loads and stores

- A 32-bit access is two 16-bit accesses through the shared SRAM arbiter, low half first. The high
  half is requested in the clock that the low response arrives.
- EX stalls until the high response. Uncontended, an access is presented in its first EX clock `c`
  and completes at `c + 4`, so EX holds for 5 clocks. Two accesses in a row complete 5 clocks apart.
  The `ld` or `st` event is printed in the clock that completes the access.
- A write commits on the grant of each half. A read takes each half when it is granted.
- The two halves are separate accesses, so a read can tear. Writes by other clients granted between
  the low- and high-half reads can produce a mixed 32-bit value.
- The model's SRAM starts at zero. Initialize every hardware location before reading it; the
  PDK SRAM simulation model powers up unknown.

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
  `--slices 8`. The library keeps clocking the eTPU, fabric and shared memory after a trap (section 6).

Example, `examples/mem_rw.hex` (`45` hexadecimal is outside the CPU map):

```text
st 03 0000005A
st 45 000000C3
ld 03 0000005A
out 5A
ld 45 00000000
out 00
```

The CLI never loads an eFPGA configuration, so no eTPU starts from it. The library does that.

## 9. Comparison scope

The CLI loads instruction memory without spending model clocks on the external loader. The SRAM
starts at zero for reproducible tests, and the brick has no physical pin or timing model. Compare
programs that access data memory by their ordered events, not by absolute clock counts. Use
addresses within the shared SRAM map when comparing with an ideal-memory CPU.

## 10. Tests

- `crates/protocol_emulator/tests/brick.rs` covers the single-SRAM map and endianness, out-of-range
  behavior, CPU loads/stores, one eTPU job on its single client, and the eFPGA serial client sharing
  the same memory. Detailed LUT, sequencer and SRAM-arbiter behavior also has module unit tests.
- `crates/protocol_emulator/tests/brick_cli.rs` covers the command line: the trace against
  `--slices 8`, the events, the trap status and the argument errors.

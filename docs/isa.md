# Protocol emulator: ISA and microarchitecture

This document specifies the instruction set, pipeline and trace format of the protocol emulator. It does not depend on any implementation language or tool.

Every implementation must produce the same trace for the same program and slice count: the cycle trace of section 6 for programs without LD or ST, and the events of section 6.1 for programs with them (see section 8). The programs in `examples/` are the conformance vectors.

The datapath is inspired by the AMD Am2901 bit-slice ALU: 4-bit slices, R/S operand selection, a function field, a destination field, and carry rippling between slices. It is **not** compatible with the Am2901 instruction set or pinout. A five-stage MIPS-style pipeline is added for branch, I/O and timing behaviour.

## 1. Machine state

| Item | Size | Notes |
| --- | --- | --- |
| R0..R7 | W bits each | General registers. The B port is also the RAM write address. |
| Q | W bits | Shift and multiplier helper register. Reset to 0; the examples rely on it. |
| Z, C | 1 bit each | Z: result is zero. C: carry (set by arithmetic only). |
| PC | 6 bits | Fetch address. Reset to 0. |
| IMEM | 64 x 16 bits | The reference models start with every word NOP (`0xE000`). A hardware implementation must load all 64 words before it runs. |
| DMEM | 128 x 32 bits | Data memory for LD and ST (section 3.3). The reference models start with every word zero. The hardware is unspecified at power-up, so a program must write a word before it reads it. |
| pins_in | 8 bits | Read by IN, WAIT and pin conditions in EX. |
| pins_out | 8 bits | Written by OUT in MEM. Holds its value until the next OUT. |

`W = 4 * slices`, with 1 to 8 slices. The default is 2 slices (W = 8), the tiny CPU; 8 slices (W = 32) is the 32-bit CPU. The pins stay 8 bits at every width: OUT drives pins_out from bits 7:0 of Rn, and IN and LDI write their 8-bit value zero-extended to W bits (truncated when W = 4).

## 2. Bit-slicing

Slice `k` (for `k` in `0..slices`) holds bits `4k..4k+3` of every register and of Q, and has its own 4-bit ALU.

- The carry out of slice `k` is the carry in of slice `k+1`.
- The carry into slice 0 comes from the operation: 0 for ADD, C for ADC and SBC, 1 for SUB.
- Shifts cross slice boundaries. The bit leaving the LSB of slice `k` enters the MSB of slice `k-1`. The bit entering at the end of the word is 0.

## 3. Encoding

Each instruction is one 16-bit word. Bit 15 selects the class.

### 3.1 ALU words (bit 15 = 0)

```
 15 | 14 13 12 | 11 10 9 | 8 7 6 | 5 4 3 | 2 1 0
  0 |    fn    |   src   |  dst  |   A   |   B
```

`A` addresses the R operand. `B` addresses the S operand and is also the write address for `dst = Ram`, `RamShr` and `RamShl`.

| fn | Op | Result F | Carry in | Sets C |
| --- | --- | --- | --- | --- |
| 0 | ADD | R + S | 0 | yes |
| 1 | ADC | R + S + C | C | yes |
| 2 | SUB | R - S | 1 | yes (C = no borrow) |
| 3 | SBC | R - S - 1 + C | C | yes (C = no borrow) |
| 4 | AND | R & S | - | no |
| 5 | OR | R \| S | - | no |
| 6 | XOR | R ^ S | - | no |
| 7 | ANDN | R & ~S | - | no |

Subtraction is `R + ~S + carry_in`. Z is set from F for every ALU word, whatever the destination.

| src | R | S | Notes |
| --- | --- | --- | --- |
| 0 | A | Q | |
| 1 | A | B | |
| 2 | 0 | Q | |
| 3 | 0 | B | |
| 4 | 0 | A | |
| 5..7 | | | illegal |

| dst | Effect |
| --- | --- |
| 0 `Q` | Q <- F |
| 1 `Nop` | no write |
| 2 `Ram` | B <- F |
| 3 `RamShr` | B <- F >> 1, Q <- Q >> 1 |
| 4 `RamShl` | B <- F << 1, Q <- Q << 1 |
| 5..7 | illegal |

### 3.2 Control words (bit 15 = 1)

Bits 14:12 are the sub-opcode.

| sub | Mnemonic | Layout (bits 11..0) | Meaning |
| --- | --- | --- | --- |
| 0 | `JMP cond, pin, addr` | cond[11:9] pin[8:6] addr[5:0] | Jump to `addr` if `cond` holds |
| 1 | `OUT Rn` | reg[11:9] | Drive pins_out from Rn[7:0] |
| 2 | `IN Rn` | reg[11:9] | Rn <- pins_in |
| 3 | `WAIT level, pin` | level[11] pin[10:8] | Stall until pin == level |
| 4 | `LDI Rn, imm` | reg[11:9] imm[7:0] | Rn <- imm (zero-extended) |
| 5 | `DLY n` | n[11:0] | Occupy EX for n + 1 cycles |
| 6 | `NOP` | (ignored) | Encoded as `0xE000` |
| 7 | `LD Rn, addr`, `ST Rn, addr` | st[11] Rn[10:8] 0[7] addr[6:0] | Data memory access, section 3.3 |

JMP conditions (cond field):

| cond | Condition |
| --- | --- |
| 0 | always |
| 1 | Z = 1 |
| 2 | Z = 0 |
| 3 | C = 1 |
| 4 | C = 0 |
| 5 | pins_in[pin] = 1 |
| 6 | pins_in[pin] = 0 |
| 7 | illegal |

Unused bits are ignored by the decoder. Assemblers should write them as zero.

### 3.3 Memory words (sub-opcode 7)

```
 15 | 14 13 12 | 11 | 10 9 8 | 7 |   6 5 4 3 2 1 0
  1 |    111   | st |   Rn   | 0 |   word address
```

- `st` is 1 for ST and 0 for LD.
- Bit 7 must be 0. A word with bit 7 set is illegal and traps (section 5). It is the only unused bit that is checked.
- The instruction encodes a 7-bit word address (`0..127`). The [brick memory map](architecture.md#shared-sram-interface) implements CPU addresses `0..31` in the shared SRAM. Higher addresses read as zero and ignore writes on the brick.
- LD sets Rn to the low W bits of the word. ST writes Rn, zero-extended, to the word.
- LD and ST leave Z, C and Q unchanged.

For example, `ld r1, 5` is `0xF105`, `st r1, 5` is `0xF905`, `ld r0, 69` is `0xF045`, and `st r7, 127` is `0xFF7F`.

## 4. Pipeline

Five stages, one instruction per cycle when there are no stalls.

| Stage | Work | Visible effect for an instruction fetched in cycle t |
| --- | --- | --- |
| t: IF | Fetch `imem[pc]`, `pc <- pc + 1`. | |
| t+1: ID | Decode. An illegal word is recorded, not trapped. | |
| t+2: EX | Read operands (with forwarding), run the ALU, update Q, Z and C, sample pins for IN, WAIT and JMP, resolve JMP. LD and ST access data memory here. | Q, Z, C change at the end of the cycle. IN samples pins. LD writes Rn and ST writes the word. |
| t+3: MEM | OUT drives pins_out. The register write is passed to WB. | OUT changes pins_out at the end of the cycle. |
| t+4: WB | Write the register file. This happens first in each cycle. | Register written at the start of the cycle. |

### 4.1 Forwarding

EX reads operands from the instruction in MEM if it writes that register. Otherwise it reads the register file, which already contains this cycle's WB write.

Q, Z and C are updated in EX, so later instructions always see them. They are never forwarded.

LD writes Rn in EX, so its value is not forwarded: the next instruction reads it from the register file. If the instruction in MEM writes the same register, that write is dropped, so the younger LD value stands. ST reads Rn with forwarding, like any other operand.

### 4.2 Stalls and branches

Most instructions take one cycle. The exceptions are:

- WAIT: the instruction stays in EX and IF/ID hold. The condition is tested each cycle. When it holds, WAIT completes and the next instruction enters EX in the following cycle. A WAIT that holds at once takes one cycle, and each stalled cycle adds one.
- DLY n: the instruction stays in EX for `n + 1` cycles.
- LD and ST: the instruction stays in EX until memory responds. IF and ID hold, and MEM receives a bubble, as for WAIT. The Rust CPU model (`IdealMemory` in `crates/protocol_emulator/src/cpu.rs`) responds in the EX cycle, so each takes one cycle. An uncontended in-range access holds EX for five clocks in the [brick model](brick_model.md#7-loads-and-stores). The latency of real memory is not specified (section 8).
- Taken JMP (resolved in EX): the word in ID and the word in IF are squashed, and fetch restarts at `addr`. The jump takes three cycles in total: itself and the two squashed slots. A not-taken jump takes one.

## 5. Traps

An illegal word that reaches EX traps. The machine records the faulting PC and word, stops, and does not execute younger instructions. An older OUT already in MEM may update `pins_out` on the trapping edge. There is one internal retirement difference: the Rust model commits a register write pending in MEM, while the current SystemVerilog RTL discards that write. The register file is not externally readable after a trap, so this difference does not affect traces. Further model steps return the same trap; the run ends with an error, and the trace stops before the trapping cycle.

## 6. Trace format

After each cycle, print one line:

```
<cycle> <pc> <pins_out>
```

- `cycle`: decimal, counting completed cycles from 1.
- `pc`: two-digit uppercase hex. The address of the next instruction to fetch.
- `pins_out`: two-digit uppercase hex.

### 6.1 Events

Programs with LD or ST are compared by events instead of cycles. `--events` prints only the events, one per line, in program order. Hex digits are uppercase and each field has a fixed width:

```
out XX           OUT wrote pins_out = XX
ld AA VVVVVVVV   LD read word AA; VVVVVVVV is the 32-bit word
st AA VVVVVVVV   ST wrote VVVVVVVV, Rn zero-extended, to word AA
trap PP WWWW     illegal word WWWW at pc PP; ends the run
```

Within a cycle, an `out` from MEM comes before the `ld`, `st` or `trap` from EX. A word squashed by a taken jump never reaches EX, so it produces no event. The trap message and exit status of section 5 are unchanged.

## 7. Example

`examples/toggle.asm` drives pin 0 with a 15-cycle period. Its rising edges appear in the trace at cycles 5, 20, 35, and so on.

`examples/mem_rw.asm` tests memory accesses at addresses 3 and 69. On the brick, the first access pair produces `5A` and the out-of-range pair produces `00` on `pins_out`. Use [events](#61-events) to compare results.

## 8. Not modelled

- Fixed IMEM size (64 words). A larger program counter would change the JMP layout.
- No interrupts, no subroutine call.
- Pin direction and open-drain behaviour are not modelled. The physical pin mapping is outside this specification.
- Timing is counted in cycles of this specification. Physical timing is outside it.
- Memory latency. The cycle count of LD and ST depends on the memory system, which this specification does not define. Programs with LD or ST are compared by events (section 6.1), not cycles. Programs without them must give byte-identical cycle traces.

## 9. Assembly syntax

The assembler turns text into instruction words. The programs in `examples/` are written in this syntax. Edit the `.asm` source, never the `.hex` listing.

- One statement per line. `;` starts a comment.
- `name:` defines a label at the address of the next statement. A label may stand alone on its line.
- Mnemonics, registers, keywords and labels are case-insensitive. Operands are separated by commas.
- Numbers are decimal or `0x` hexadecimal. A program holds at most 64 words.

| Form | Encodes |
| --- | --- |
| `nop` | NOP |
| `ldi rN, imm` | LDI, imm 0..255 |
| `out rN` | OUT |
| `in rN` | IN |
| `ld rN, addr` | LD, addr 0..127 (decimal or hex) |
| `st rN, addr` | ST, addr 0..127 (decimal or hex) |
| `wait high\|low, pin` | WAIT, pin 0..7 |
| `dly n` | DLY, n 0..4095 (stalls n+1 cycles) |
| `jmp target` | JMP, always taken |
| `jz target`, `jnz target` | JMP if Z=1, if Z=0 |
| `jc target`, `jnc target` | JMP if C=1, if C=0 |
| `jph pin, target` | JMP if pins_in[pin] = 1 |
| `jpl pin, target` | JMP if pins_in[pin] = 0 |
| `op src, dst, rA, rB` | ALU word |
| `.word value` | Literal 16-bit word, for tests that need an illegal word |

`target` is a label or an address 0..63. For ALU words, `op` is one of `add adc sub sbc and or xor andn`, `src` one of `aq ab zq zb za`, and `dst` one of `q nop ram shr shl`. `rA` addresses the R operand. `rB` addresses the S operand and is the write address for `ram`, `shr` and `shl`. So `add ab, ram, r1, r2` computes R2 <- R1 + R2.

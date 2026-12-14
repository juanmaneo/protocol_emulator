; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; QDF/1 packet 1002, one shot: 18 exact bytes, 47 instructions, 32 SRAM bytes.
; DATA=output 0, SCK=1, CS=2; outputs 3..7 remain zero. No input/feeder.
;
; REQUIRED BEFORE RUN: preload CPU SRAM words 0..7 below, then start at PC 0.
; Each word holds up to three bit-reversed bytes, low byte first, and a one-bit
; sentinel at bit 8*n. Trailing zero words are empty queue entries, not bytes.
; The existing qdf_1002.mem is raw little-endian packet data, NOT this image.
; CPU word addresses (32-bit; physical SRAM has two 16-bit halves per word):
; 0:01000048 1:01C05780 2:01000000 3:01502E5D
; 4:0100F8D8 5:017A0D00 6:00000000 7:00000000
; SRAM is never written after start. Other SRAM words are unused. Disable other
; SRAM writers (leave eFPGA/eTPU reset configuration). Load all 64 IMEM words,
; padding this 47-word image with NOP E000. The current TT loader CANNOT preload
; data SRAM; this example requires simulator preload or an external preload path.
;
; Reproduce hex with the public assembler (repository root):
; cargo run -p protocol_emulator --example qdf_preloaded -- --assemble examples/qdf_1002.asm > examples/qdf_1002.hex
; Run / inspect the converted preload (no chunks are injected while running):
; cargo run -p protocol_emulator --example qdf_preloaded -- qdf_1002
; cargo run -p protocol_emulator --example qdf_preloaded -- --preload qdf_1002
; DLY 49 occupies 50 clocks. At 96 MHz all SCK/CS minima exceed 500 ns;
; dispatch/LD stretches SCK low. The timestamp is fixed; no one-second wait or
; automatic recurring heartbeat is implemented. Reset/reload to replay.
;
; R0 batch selector 2 -> 1; R1=1, R2=SCK, R3=CS.
; Q is the current stream; R4/R5/R7 queue the next three. R6 is pin scratch.

        ldi r0, 2
        ldi r1, 1
        ldi r2, 2
        ldi r3, 4
        out r3
        dly 49
        ldi r6, 0
        out r6
        dly 49
        jmp batch1
bit:    and aq, ram, r1, r6
        out r6
        dly 49
        or ab, ram, r2, r6
        out r6
        dly 49
        xor ab, ram, r2, r6
        out r6
        or zq, shr, r0, r6
        sub aq, nop, r1, r0
        jnz bit
        or za, q, r4, r0
        or za, ram, r5, r4
        or za, ram, r7, r5
        ldi r7, 0
        or zq, nop, r0, r6
        jnz bit
        sub ab, nop, r0, r1
        jz done
        or zb, shr, r0, r0
        jmp batch2
batch1: ld r4, 0
        or za, q, r4, r0
        ld r4, 1
        ld r5, 2
        ld r7, 3
        jmp bit
batch2: ld r4, 4
        or za, q, r4, r0
        ld r4, 5
        ld r5, 6
        ld r7, 7
        jmp bit
done:   dly 49
        out r3
        dly 49
halt:   jmp halt

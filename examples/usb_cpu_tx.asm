; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; CPU feeder for the OPTIONAL usb_cpu_tx peripheral, not USB pin bitbanging.
; GPIO output bit 7 = request, low 7 bits = token; input 7 = acknowledge.
; Input 6 = external producer request. Inputs 3:0 = peripheral status.
; CPU SRAM 0/1: staged words, four 7-bit tokens + high sentinel each.
; CPU SRAM 2: accepted chunk sequence. CPU SRAM 3: final peripheral outcome.
; Producer holds request high until sequence changes, then lowers it. It may
; replace words 0/1 only after acceptance. Terminal chunk is {1,1}.
; Any LD/ST latency is permitted: the peripheral either maintains its eight-
; clock bit grid or terminates with an explicit underflow; never stale replay.

        ldi r3, 1
        ldi r4, 127
        ldi r5, 128
        ldi r6, 1
        ldi r7, 0
        out r7
        ldi r2, 129
        out r2
        wait high, 7
        out r7
        wait low, 7
refill: wait high, 6
        ld r0, 0
        ld r1, 1
        st r6, 2
        add ab, ram, r3, r6
        wait low, 6
        or za, q, r0, r7
        sub aq, nop, r3, r7
        jz finish
send:   and aq, ram, r4, r2
        or ab, ram, r5, r2
        out r2
        wait high, 7
        out r7
        wait low, 7
        or zq, shr, r7, r2
        or zq, shr, r7, r2
        or zq, shr, r7, r2
        or zq, shr, r7, r2
        or zq, shr, r7, r2
        or zq, shr, r7, r2
        or zq, shr, r7, r2
        sub aq, nop, r3, r7
        jnz send
        or za, q, r1, r7
        ldi r1, 1
        sub aq, nop, r3, r7
        jnz send
        jmp refill
finish: ldi r2, 128
        out r2
        wait high, 7
        out r7
        wait low, 7
        wait high, 1
        in r0
        ldi r2, 15
        and ab, ram, r2, r0
        st r0, 3
hold:   jmp hold

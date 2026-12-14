; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; One shared 64x16 SRAM exposes CPU words 0..31, not four independent bridges.
; Words 32..127 read zero and ignore writes. Rejected writes must not alias the
; valid boundary words 0 and 31. Every mapped word is written before it is read.
; R1 = (A5 << 9) | 5A = 00014A5A exercises both SRAM halfwords; shifting the loaded
; value right by 16 exposes its high half. The rejected LD at 127 feeds ADD at once.
; Rejected loads replace an EE sentinel; nonzero outputs separate the zero reads
; so every expected OUT changes the pins.
; Expected outputs, in order: 5A, 3C, 00, 5A, 00, 3C, 05, 01.
        ldi r1, 0xA5
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        or zb, shl, r0, r1
        ldi r2, 0x5A
        or ab, ram, r2, r1
        st r1, 0
        ldi r2, 0x3C
        st r2, 31
        ldi r3, 0xEE
        st r3, 32
        st r3, 64
        st r3, 127
        ld r4, 0
        out r4                   ; 5A: rejected writes did not alias word 0
        ld r5, 31
        ldi r6, 0xEE
        out r5                   ; 3C: rejected writes did not alias word 31
        ld r6, 32
        out r6                   ; 00: first unmapped word
        ldi r6, 0xEE
        out r4                   ; 5A: makes the next zero observable
        ld r6, 64
        out r6                   ; 00: next legacy bridge boundary
        ldi r7, 0xEE
        out r5                   ; 3C: separates the rejected load-use result
        ldi r6, 0x05
        ld r7, 127
        add ab, ram, r7, r6      ; R6 <- 0 + 5, with no gap after LD
        out r6                   ; 05
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        or zb, shr, r0, r4
        out r4                   ; 01: the loaded high half survived
done:   jmp done

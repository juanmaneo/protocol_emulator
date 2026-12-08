; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Stores two bytes to data memory, one in bridge 0 (word 3) and one in bridge 2 (word 69 is
; bridge 2, word 5), then loads them back and outputs them. Every word is written before it is
; read. The values fit in 8 bits, so the output is the same at 2 to 8 slices.
; The LD of R3 follows an LDI of R3 that is still in MEM, and the LD must win.
        ldi r1, 0x5A
        st r1, 3                 ; bridge 0, word 3
        ldi r2, 0xC3
        st r2, 69                ; bridge 2, word 5
        ldi r3, 0x11
        ld r3, 3                 ; R3 <- 0x5A, not 0x11
        out r3                   ; 5A
        ld r4, 69
        out r4                   ; C3
done:   jmp done

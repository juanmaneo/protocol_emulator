; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Stores one byte in the first word of each bridge (CPU words 0, 32, 64 and 127), overwrites the
; word at 32, then loads four words back in another order and outputs them. The last load feeds an
; add at once, so the add reads the register that the LD wrote. Every word is written before it is
; read, as docs/brick_model.md section 9 item 4 requires.
; Expected outputs, in order: 44, 33, 11, 5A.
        ldi r1, 0x11
        st r1, 0                 ; bridge 0
        ldi r1, 0x22
        st r1, 32                ; bridge 1
        ldi r1, 0x33
        st r1, 64                ; bridge 2
        ldi r1, 0x44
        st r1, 127               ; bridge 3, word 31
        ldi r1, 0x55
        st r1, 32                ; overwrites 22
        ld r2, 127
        out r2                   ; 44
        ld r3, 64
        out r3                   ; 33
        ld r4, 0
        out r4                   ; 11
        ld r7, 32                ; 55, the store above wins
        ldi r6, 0x05
        add ab, ram, r7, r6      ; r6 <- 55 + 05
        out r6                   ; 5A
done:   jmp done

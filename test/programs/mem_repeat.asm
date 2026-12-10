; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Stores and loads one word several times, with each load right after a store to the same word, so
; each load must see the newest value. The loads hit and miss the caches in the RTL, and their
; values must not depend on that. The program ends in an illegal word, so the trap comes after the
; memory accesses. Every word is written before it is read.
; Expected outputs, in order: 01, 02, 03, then a trap.
        ldi r1, 0x01
        st r1, 5
        ld r2, 5
        out r2                   ; 01
        ldi r1, 0x02
        st r1, 5                 ; newer value in the same word
        ld r2, 5
        out r2                   ; 02
        ldi r1, 0x03
        st r1, 5
        ld r3, 5
        out r3                   ; 03
        .word 0x8E00

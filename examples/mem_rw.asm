; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Stores 5A at valid CPU word address 3 and C3 at address 69, then loads both back.
; On the brick, only addresses 0..31 map to the shared SRAM, so address 69 reads as zero
; and its write is discarded. A bare CPU model with ideal memory can access both addresses.
; The LD of R3 follows an LDI of R3 that is still in MEM, and the LD must win.
        ldi r1, 0x5A
        st r1, 3                 ; valid CPU word in shared SRAM
        ldi r2, 0xC3
        st r2, 69                ; out of the brick CPU's 0..31 map
        ldi r3, 0x11
        ld r3, 3                 ; R3 <- 0x5A, not 0x11
        out r3                   ; 5A
        ld r4, 69
        out r4                   ; C3
done:   jmp done

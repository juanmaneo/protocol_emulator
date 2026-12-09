; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; 64-bit shifts across the brick edge, for two pe_cpu32 bricks (tb/tb_pe_link.sv). Both bricks
; run this program. R1 starts at 1 in each brick, so the 64-bit value is 1. Each SHL moves bits
; up one place. The bit that leaves the low brick at bit 31 enters bit 0 of the high brick, so
; 32 shifts give R1 = 2^32, whose low word is zero. Z must still be clear, because the zero
; flag covers all 64 bits. One SHR then gives R1 = 2^31, moving the high brick's bit 0 into bit 31
; of the low brick. Z is clear again. JZ is never taken, so OUT shows 0x11.
       ldi r1, 0x01
       add za, shl, r1, r1      ; R1 <- R1 << 1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1
       add za, shl, r1, r1      ; R1 = 2^32 after 32 shifts
       add ab, nop, r1, r0      ; R1 + 0: the low word is zero, so Z must be clear
       jz zero_seen
       add za, shr, r1, r1      ; R1 <- R1 >> 1 = 2^31
       add ab, nop, r1, r0      ; R1 + 0: the high word is zero, so Z must be clear
       jz zero_seen
       ldi r3, 0x11
       out r3
       jmp done
zero_seen: ldi r3, 0x22
       out r3
done:  jmp done

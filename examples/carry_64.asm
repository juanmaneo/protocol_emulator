; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; 64-bit add across the brick edge, for two pe_cpu32 bricks (tb/tb_pe_link.sv). Both bricks run
; this program, each holding its own 32 bits. R2 <- 0 - 1 gives 2^64 - 1, all 64 bits set. R1 = 2
; then R1 <- R1 + R2 = 1 mod 2^64. The carry out of the low brick enters the high brick, which
; gives a zero high word with a carry out. C is set and Z is clear, so JZ falls through, JC is
; taken and OUT shows 0x33.
       ldi r2, 0x01
       sub zb, ram, r0, r2      ; R2 <- 0 - R2
       ldi r1, 0x02
       add ab, ram, r2, r1      ; R1 <- R1 + R2, sets C and Z
       jz zero_seen
       jc carry_seen
       ldi r3, 0x11
       out r3
       jmp done
carry_seen: ldi r3, 0x33
       out r3
       jmp done
zero_seen: ldi r3, 0x22
       out r3
done:  jmp done

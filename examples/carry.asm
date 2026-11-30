; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; 16-bit add: 0x01FF + 0x0001 = 0x0200. The low byte is in R1 and R3, the high byte is
; in R2 and R4. ADC passes the carry from the low byte to the high byte.
       ldi r1, 0xFF
       ldi r2, 0x01
       ldi r3, 0x01
       ldi r4, 0x00
       add ab, ram, r3, r1      ; R1 <- R1 + R3, sets C
       out r1                   ; reads R1 forwarded from the add
       adc ab, ram, r4, r2      ; R2 <- R2 + R4 + C
       out r2
       jmp 0

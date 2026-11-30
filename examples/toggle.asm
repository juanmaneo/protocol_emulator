; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Drive pin 0 with a 15-cycle period: high for 4 cycles, low for 4 cycles, and
; the jump back costs 3 cycles.
start: ldi r1, 1    ; pin 0 high
       out r1
       dly 3
       ldi r1, 0    ; pin 0 low
       out r1
       dly 3
       jmp start

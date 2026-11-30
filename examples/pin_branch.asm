; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Mirror pin 1 onto bit 0 of the output: outputs 01 while pin 1 is high, else 00.
start:    jph 1, high_out        ; pin 1 high: drive 01
          ldi r2, 0
          out r2
          jmp start
high_out: ldi r2, 1
          out r2
          jmp start

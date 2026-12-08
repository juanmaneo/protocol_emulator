; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Outputs 5, then reaches an illegal word at address 4 (JMP with condition 7). The trap fires in
; EX on cycle 7, so the trace shows cycles 1..6 and the program exits with status 1.
        ldi r3, 5
        out r3
        nop
        nop
        .word 0x8E00

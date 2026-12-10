; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB 1.1 full-speed ACK handshake: idle J, SYNC, the PID byte 0xD2 (ACK), then EOP.
; D+ is pins_out bit 0 and D- is bit 1, as in usb_ls.asm. Full-speed J = 01 (D+ high),
; K = 10 (D- high), SE0 = 00. Low-speed uses the opposite J and K levels (J = 10).
;
; A bit lasts 8 cycles: 83.3 ns at the 96 MHz target clock, exactly one 12 Mb/s bit time.
; The line is NRZI-encoded: a 0 toggles it and a 1 keeps it. The pins start at 0, so the first
; slot is an idle J.
;
; An OUT changes the pins at the end of its MEM cycle, three cycles after it is fetched. DLY n
; stalls n+1 cycles, so OUT, DLY n and the next OUT change the pins n+2 cycles apart
; (docs/isa.md section 4). A bit that changes the line is OUT then DLY 6. A bit that holds the
; line adds 8 cycles to the DLY after the change, as in usb_fs_token.asm.
;
; r1 = J, r2 = K, r3 = SE0. The program is 32 words and fits the 64-word memory.
       ldi r1, 1                ; J
       ldi r2, 2                ; K
       ldi r3, 0                ; SE0
       out r1                   ; idle J, one bit before SYNC
       dly 6
       out r2                   ; SYNC 0 (0): K
       dly 6
       out r1                   ; SYNC 1 (0): J
       dly 6
       out r2                   ; SYNC 2 (0): K
       dly 6
       out r1                   ; SYNC 3 (0): J
       dly 6
       out r2                   ; SYNC 4 (0): K
       dly 6
       out r1                   ; SYNC 5 (0): J
       dly 6
       out r2                   ; SYNC 6 (0): K; SYNC 7 (1) holds K
       dly 14
       out r1                   ; PID 0 (0): J; PID 1 (1) holds J
       dly 14
       out r2                   ; PID 2 (0): K
       dly 6
       out r1                   ; PID 3 (0): J; PID 4 (1) holds J
       dly 14
       out r2                   ; PID 5 (0): K; PID 6 and 7 (1 1) hold K
       dly 22
       out r3                   ; EOP: SE0
       dly 14                   ; EOP: SE0 for the second bit time
       out r1                   ; EOP: J
       dly 6
hold:  jmp hold                 ; idle J for the rest of the run

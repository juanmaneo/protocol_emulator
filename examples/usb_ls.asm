; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB 1.1 low-speed ACK handshake: idle J, SYNC, the PID byte 0xD2 (ACK), then EOP.
; D+ is pins_out bit 0 and D- is bit 1. Low-speed J = 10, K = 01, SE0 = 00.
;
; A bit lasts 64 cycles. At the 96 MHz target clock that is 666.7 ns, exactly the 1.5 Mb/s
; low-speed bit time; the clock must be within the +-1.5% low-speed tolerance. The line is
; NRZI-encoded: a 0 toggles it and a 1 keeps it. The pins start at 0, so the first slot is an
; idle J.
;
; A slot is out plus dly 62 (64 cycles) when the line changes, and dly 63 (64 cycles) when
; it stays. After EOP (SE0 SE0 J) the line rests at J, which is the bus idle state.
;
; r1 = J, r2 = K, r3 = SE0. The program is 38 words and fits the 64-word memory.
       ldi r1, 2
       ldi r2, 1
       ldi r3, 0
       out r1                   ; idle J, one bit before SYNC
       dly 62
       out r2                   ; SYNC: K J K J K J K K
       dly 62
       out r1
       dly 62
       out r2
       dly 62
       out r1
       dly 62
       out r2
       dly 62
       out r1
       dly 62
       out r2
       dly 62
       dly 63                   ; K again, no change
       out r1                   ; PID 0xD2, LSB first: 0 1 0 0 1 0 1 1
       dly 62                   ; J
       dly 63                   ; J
       out r2                   ; K
       dly 62
       out r1                   ; J
       dly 62
       dly 63                   ; J
       out r2                   ; K
       dly 62
       dly 63                   ; K
       dly 63                   ; K
       out r3                   ; EOP: SE0
       dly 62
       dly 63                   ; SE0
       out r1                   ; J
       dly 62
hold:  jmp hold                 ; idle J for the rest of the run

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB 2.0 full-speed DATA0 with two fixed payload bytes, 0xFF 0xFF. CRC16 is generated for the
; complete payload and sent low byte first. The D+ and D- pin mapping and bit timing match the
; one-byte examples; runs are emitted on the eight-cycle full-speed bit grid.
; r1 = J, r2 = K, r3 = SE0. This packet is 57 line slots and the program is 42 words.
       ldi r1, 1                ; J
       ldi r2, 2                ; K
       ldi r3, 0                ; SE0
       out r1                   ; slot 0: idle J
       dly 6
       out r2                   ; slot 1
       dly 6
       out r1                   ; slot 2
       dly 6
       out r2                   ; slot 3
       dly 6
       out r1                   ; slot 4
       dly 6
       out r2                   ; slot 5
       dly 6
       out r1                   ; slot 6
       dly 6
       out r2                   ; slots 7-10
       dly 30
       out r1                   ; slot 11
       dly 6
       out r2                   ; slot 12
       dly 6
       out r1                   ; slot 13
       dly 6
       out r2                   ; slots 14-20
       dly 54
       out r1                   ; slots 21-27
       dly 54
       out r2                   ; slots 28-34
       dly 54
       out r1                   ; slots 35-41
       dly 54
       out r2                   ; slots 42-48
       dly 54
       out r1                   ; slots 49-53
       dly 38
       out r3                   ; slots 54-55: EOP SE0
       dly 14
       out r1                   ; slot 56: EOP J
       dly 6
hold:  jmp hold                 ; idle J for the rest of the run

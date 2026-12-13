; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB 2.0 full-speed DATA1 packet with one fixed payload byte 0xFF: idle J, SYNC, PID, payload,
; CRC16 0xFF00 (low byte first), then EOP. The wire bytes are 4B FF 00 FF.
; D+ is pins_out bit 0 and D- is bit 1. Full-speed J = 01, K = 10, SE0 = 00.
; A bit lasts 8 cycles at 96 MHz (12 Mb/s). NRZI uses 0=toggle and 1=hold; bit stuffing
; inserts a zero after six consecutive ones. Each run of n equal line slots is one OUT, then
; DLY 8(n-1)+6 (docs/isa.md section 4). This fixed packet is generated for this payload.
; r1 = J, r2 = K, r3 = SE0. The program is 52 words and fits the 64-word memory.
       ldi r1, 1                ; J
       ldi r2, 2                ; K
       ldi r3, 0                ; SE0
       out r1                   ; idle J
       dly 6
       out r2                   ; slots 1-1
       dly 6
       out r1                   ; slots 2-2
       dly 6
       out r2                   ; slots 3-3
       dly 6
       out r1                   ; slots 4-4
       dly 6
       out r2                   ; slots 5-5
       dly 6
       out r1                   ; slots 6-6
       dly 6
       out r2                   ; slots 7-10
       dly 30
       out r1                   ; slots 11-12
       dly 14
       out r2                   ; slots 13-13
       dly 6
       out r1                   ; slots 14-15
       dly 14
       out r2                   ; slots 16-22
       dly 54
       out r1                   ; slots 23-25
       dly 22
       out r2                   ; slots 26-26
       dly 6
       out r1                   ; slots 27-27
       dly 6
       out r2                   ; slots 28-28
       dly 6
       out r1                   ; slots 29-29
       dly 6
       out r2                   ; slots 30-30
       dly 6
       out r1                   ; slots 31-31
       dly 6
       out r2                   ; slots 32-32
       dly 6
       out r1                   ; slots 33-39
       dly 54
       out r2                   ; slots 40-42
       dly 22
       out r3                   ; slots 43-44
       dly 14
       out r1                   ; slots 45-45
       dly 6
hold:  jmp hold                 ; idle J for the rest of the run

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB 1.1 full-speed IN token to address 7, endpoint 0: idle J, SYNC, the PID byte 0x69 (IN),
; the address and endpoint, the CRC5 0x16, then EOP. The address and endpoint are sent LSB
; first. The CRC5 is sent MSB first, as in usb_fs_token.asm.
; D+ is pins_out bit 0 and D- is bit 1. Full-speed J = 01 (D+ high), K = 10 (D- high),
; SE0 = 00.
;
; A bit lasts 8 cycles, one 12 Mb/s bit time at the 96 MHz target clock. The line is
; NRZI-encoded: a 0 toggles it and a 1 keeps it. The token has no run of six ones, so it needs
; no bit stuffing. The pins start at 0, so the first slot is an idle J.
;
; Each run of n equal slots is one OUT, then DLY 8(n-1)+6. The OUT changes the pins three cycles
; after it is fetched, and the DLY that follows covers the rest of the run (docs/isa.md section 4).
;
; r1 = J, r2 = K, r3 = SE0. The program is 51 words and fits the 64-word memory.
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
       out r2                   ; slots 7-9
       dly 22
       out r1                   ; slots 10-10
       dly 6
       out r2                   ; slots 11-12
       dly 14
       out r1                   ; slots 13-15
       dly 22
       out r2                   ; slots 16-19
       dly 30
       out r1                   ; slots 20-20
       dly 6
       out r2                   ; slots 21-21
       dly 6
       out r1                   ; slots 22-22
       dly 6
       out r2                   ; slots 23-23
       dly 6
       out r1                   ; slots 24-24
       dly 6
       out r2                   ; slots 25-25
       dly 6
       out r1                   ; slots 26-26
       dly 6
       out r2                   ; slots 27-28
       dly 14
       out r1                   ; slots 29-31
       dly 22
       out r2                   ; slots 32-32
       dly 6
       out r3                   ; slots 33-34
       dly 14
       out r1                   ; slots 35-35
       dly 6
hold:  jmp hold                 ; idle J for the rest of the run

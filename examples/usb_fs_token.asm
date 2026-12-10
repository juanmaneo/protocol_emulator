; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB 1.1 full-speed OUT token to address 7, endpoint 0: idle J, SYNC, the PID byte 0xE1 (OUT),
; the address and endpoint, the CRC5 0x16, then EOP. The address and endpoint are sent LSB
; first. The CRC5 is sent MSB first, the order for which the receiver's CRC5 residual is 0x0C.
; D+ is pins_out bit 0 and D- is bit 1, as in usb_ls.asm. Full-speed J = 01 (D+ high),
; K = 10 (D- high), SE0 = 00. Low-speed uses the opposite J and K levels (J = 10).
;
; A bit lasts 8 cycles: 83.3 ns at the 96 MHz target clock, exactly one 12 Mb/s bit time.
; The line is NRZI-encoded: a 0 toggles it and a 1 keeps it. Bit stuffing inserts a 0 after six
; 1s. The PID ends in three 1s and the address starts with three, so a 0 is stuffed after
; address bit 2. The pins start at 0, so the first slot is an idle J.
;
; An OUT changes the pins at the end of its MEM cycle, three cycles after it is fetched. DLY n
; stalls n+1 cycles, so OUT, DLY n and the next OUT change the pins n+2 cycles apart
; (docs/isa.md section 4). A bit that changes the line is OUT then DLY 6. A bit that holds the
; line adds 8 cycles to the DLY after the change, so OUT then DLY 8h+6 covers the change and h
; held bits. This keeps the 37-slot packet within the 64-word memory.
;
; r1 = J, r2 = K, r3 = SE0. The program is 54 words and fits the 64-word memory.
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
       out r2                   ; SYNC 6 (0): K; SYNC 7 (1) and PID 0 (1) hold K
       dly 22
       out r1                   ; PID 1 (0): J
       dly 6
       out r2                   ; PID 2 (0): K
       dly 6
       out r1                   ; PID 3 (0): J
       dly 6
       out r2                   ; PID 4 (0): K; PID 5-7 (1 1 1) and ADDR 0-2 (1 1 1) hold K
       dly 54
       out r1                   ; stuffed 0 after six 1s: J
       dly 6
       out r2                   ; ADDR 3 (0): K
       dly 6
       out r1                   ; ADDR 4 (0): J
       dly 6
       out r2                   ; ADDR 5 (0): K
       dly 6
       out r1                   ; ADDR 6 (0): J
       dly 6
       out r2                   ; ENDP 0 (0): K
       dly 6
       out r1                   ; ENDP 1 (0): J
       dly 6
       out r2                   ; ENDP 2 (0): K
       dly 6
       out r1                   ; ENDP 3 (0): J; CRC 0 (1) holds J
       dly 14
       out r2                   ; CRC 1 (0): K; CRC 2 and 3 (1 1) hold K
       dly 22
       out r1                   ; CRC 4 (0): J
       dly 6
       out r3                   ; EOP: SE0
       dly 14                   ; EOP: SE0 for the second bit time
       out r1                   ; EOP: J
       dly 6
hold:  jmp hold                 ; idle J for the rest of the run

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; 8N1 UART transmitter: sends "Hi" (0x48, 0x69) forever on TXD, which is pins_out
; bit 0. The other pins stay 0.
;
; A frame is a start bit (0), eight data bits LSB first and a stop bit (1). Each bit
; lasts B = 16 cycles. Frames follow each other with no idle time, so the stop bit
; of one frame is directly followed by the start bit of the next.
;
; r1 = 0 (low), r2 = 1 (high). A bit is out followed by dly 14: one cycle plus 15,
; so 16 cycles. The last bit of the loop uses dly 11, so that out, dly 11 and the
; taken jmp (3 cycles) also add up to 16. The loop repeats every 320 cycles.
       ldi r1, 0
       ldi r2, 1
       out r2                   ; idle high for one bit before the first start bit
       dly 14
start: out r1                   ; start bit
       dly 14
       out r1                   ; 'H' bit 0
       dly 14
       out r1                   ; 'H' bit 1
       dly 14
       out r1                   ; 'H' bit 2
       dly 14
       out r2                   ; 'H' bit 3
       dly 14
       out r1                   ; 'H' bit 4
       dly 14
       out r1                   ; 'H' bit 5
       dly 14
       out r2                   ; 'H' bit 6
       dly 14
       out r1                   ; 'H' bit 7
       dly 14
       out r2                   ; 'H' stop bit
       dly 14
       out r1                   ; start bit
       dly 14
       out r2                   ; 'i' bit 0
       dly 14
       out r1                   ; 'i' bit 1
       dly 14
       out r1                   ; 'i' bit 2
       dly 14
       out r2                   ; 'i' bit 3
       dly 14
       out r1                   ; 'i' bit 4
       dly 14
       out r2                   ; 'i' bit 5
       dly 14
       out r2                   ; 'i' bit 6
       dly 14
       out r1                   ; 'i' bit 7
       dly 14
       out r2                   ; 'i' stop bit
       dly 11                   ; out, dly 11 and the jmp take 16 cycles
       jmp start

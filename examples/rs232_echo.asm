; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; RS-232 echo, 8N1, logic levels only. RXD is pin 0 (pins_in bit 0) and TXD is
; pin 0 (pins_out bit 0); all other output pins stay 0. Bit period B = 16 cycles.
;
; r0 = 0, r1 = 1, r2 = byte, r3 = bit, r4 = bit marker.
;
; Received bits are shifted in at bit 0, so after eight samples r2 holds the byte
; bit-reversed. Each transmitted bit is bit 7 of r2, so the bits leave in the order
; they arrived: LSB first. On the brick, shifts leave bits above 7 in r2, so the
; receiver clears r2 and the echo masks bit 7 rather than reading the carry.
;
; Timing, with s the cycle of the received start edge: data bit i is sampled at
; s+24+16i, its centre. The echo start bit begins at s+160, just after the received
; stop bit (not sampled). The echo stop bit begins at s+304. The receiver is deaf
; until s+322, so the next start edge must come after that.
       ldi r0, 0
       ldi r1, 1
       out r1                 ; TXD idle high
start: wait low, 0            ; start bit
       ldi r2, 0              ; clear the byte before the eight samples
       ldi r4, 0x40           ; marker: zero after eight shifts
       dly 12                 ; data bit 0 starts at s+16
rx:    dly 7
       in r3                  ; sample RXD at the centre of the bit
       add ab, ram, r2, r2    ; make room at bit 0
       and ab, ram, r1, r3    ; keep only the sampled bit
       or ab, ram, r3, r2
       add zb, shr, r0, r4    ; marker >>= 1; Z tests the old value, so the loop ends after 8 bits
       jnz rx                 ; 16 cycles per data bit
       ldi r4, 0x40           ; marker for the echo
       dly 15
       out r0                 ; echo start bit at s+160
       dly 10
tx:    ldi r3, 0x80
       and ab, ram, r2, r3    ; r3 = bit 7 of r2, as 0 or 0x80
       sub ab, nop, r3, r1    ; C = 1 unless r3 = 0, that is, bit 7 is set
       adc za, ram, r0, r3    ; r3 = C, so TXD gets 0 or 1
       out r3
       add ab, ram, r2, r2    ; move the next bit up to bit 7
       dly 5
       add zb, shr, r0, r4
       jnz tx                 ; 16 cycles per data bit
       dly 5
       out r1                 ; echo stop bit at s+304
       dly 14
       jmp start

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; RS-232 echo, 8N1, logic levels only. RXD is pin 0 (pins_in bit 0) and TXD is
; pin 0 (pins_out bit 0); all other output pins stay 0. Bit period B = 16 cycles.
;
; r0 = 0, r1 = 1, r2 = byte, r3 = bit, r4 = bit counter.
;
; Received bits are shifted in at bit 0, so after eight samples r2 holds the byte
; bit-reversed. Each transmitted bit is bit 7 of r2, so the bits leave in the order
; they arrived: LSB first.
;
; Timing, with s the cycle of the received start edge: data bit i is sampled at
; s+24+16i, its centre. The echo start bit begins at s+160, just after the received
; stop bit (not sampled). The echo stop bit begins at s+304. The receiver is deaf
; until s+322, so the next start edge must come after that.
       ldi r0, 0
       ldi r1, 1
       out r1                 ; TXD idle high
start: wait low, 0            ; start bit
       ldi r4, 0xF8           ; eight data bits: the counter ends at 0
       dly 13                 ; data bit 0 starts at s+16
rx:    dly 7
       in r3                  ; sample RXD at the centre of the bit
       add ab, ram, r2, r2    ; make room at bit 0
       and ab, ram, r1, r3    ; keep only the sampled bit
       or ab, ram, r3, r2
       add ab, ram, r1, r4
       jnz rx                 ; 16 cycles per data bit
       ldi r4, 0xF8
       dly 15
       out r0                 ; echo start bit at s+160
       dly 12
tx:    add ab, ram, r2, r2    ; C = bit 7 of r2, the next bit to send
       adc za, ram, r0, r3    ; r3 = C
       out r3
       dly 8
       add ab, ram, r1, r4
       jnz tx                 ; 16 cycles per data bit
       dly 3
       out r1                 ; echo stop bit at s+304
       dly 14
       jmp start

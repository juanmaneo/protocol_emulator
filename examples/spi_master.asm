; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; SPI master, mode 0 (CPOL = 0, CPHA = 0), 8-bit frames, MSB first.
;
; pins_out bit 0 = MOSI, bit 1 = SCK (idle low), bit 2 = CS# (active low, idle high).
; pins_in bit 7 = MISO, sampled while SCK is high.
;
; Each frame sends the byte received in the previous frame (0x00 for the first frame),
; so every MISO byte appears on MOSI one frame later.
;
; No bit is read from the carry: the carry is bit 7 on the 8-bit CPU but bit 31 on the
; brick. The shifts go right, so each bit is taken from bit 0. r2 therefore holds the
; received byte bit-reversed, and r1 sends bit 0 first, which is the MSB of the byte.
;
; r0 = 0 (never written), r1 = TX shift register, r2 = RX byte, r3 = bit marker,
; r4 = 2 (SCK mask), r5 = MISO sample, r6 = 0x80 (MISO mask), r7 = value on pins_out.
;
; A bit takes 23 cycles. SCK is high for 10 of them.
       ldi r4, 2
       ldi r6, 0x80         ; MISO mask
       ldi r7, 4            ; idle: CS# high, SCK low, MOSI low
       out r7
       dly 7                ; idle before the first frame

frame: add za, ram, r2, r1  ; TX <- RX byte of the previous frame
       ldi r3, 0x40         ; marker: zero after eight shifts
       ldi r7, 0            ; CS# low
       out r7
       dly 3

bit:   ldi r7, 1            ; `and` writes its S operand, so r7 holds the mask 1
       and ab, ram, r1, r7  ; r7 <- TX bit 0 (MOSI)
       out r7
       add zb, shr, r0, r1  ; TX >>= 1
       add zb, shr, r0, r2  ; RX >>= 1, so the bit received now enters at bit 7
       dly 1
       xor ab, ram, r4, r7  ; SCK rises
       out r7
       dly 1
       in r5                ; sample MISO while SCK is high
       and ab, ram, r6, r5  ; keep MISO only, since the other pins may be high
       or ab, ram, r5, r2   ; RX |= MISO << 7
       dly 2
       xor ab, ram, r4, r7  ; SCK falls
       out r7
       add zb, shr, r0, r3  ; marker >>= 1; Z tests the old value, so the loop ends after 8 bits
       jnz bit

       ldi r7, 4            ; CS# high
       out r7
       dly 11               ; idle between frames
       jmp frame

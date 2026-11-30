; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; SPI master, mode 0 (CPOL = 0, CPHA = 0), 8-bit frames, MSB first.
;
; pins_out bit 0 = MOSI, bit 1 = SCK (idle low), bit 2 = CS# (active low, idle high).
; pins_in bit 7 = MISO, sampled while SCK is high. The top input bit is used because
; `add ab, ram, r5, r5` leaves that bit in C, and `adc` then shifts it into the RX byte.
;
; Each frame sends the byte received in the previous frame (0x00 for the first frame),
; so every MISO byte appears on MOSI one frame later.
;
; r0 = 0 (never written), r1 = TX shift register, r2 = RX byte, r3 = bit counter,
; r4 = 2 (SCK mask), r5 = MISO sample, r6 = 255 (-1), r7 = value on pins_out.
;
; A bit takes 23 cycles. SCK is high for 10 of them.
       ldi r4, 2
       ldi r6, 255
       ldi r7, 4            ; idle: CS# high, SCK low, MOSI low
       out r7
       dly 7                ; idle before the first frame

frame: add za, ram, r2, r1  ; TX shift <- RX byte of the previous frame
       ldi r3, 8
       ldi r7, 0            ; CS# low
       out r7
       dly 3

bit:   add ab, ram, r1, r1  ; C <- next MOSI bit (TX MSB), TX shifted left
       adc za, ram, r0, r7  ; r7 <- C: MOSI on bit 0, SCK low
       out r7
       dly 3
       xor ab, ram, r4, r7  ; SCK rises
       out r7
       dly 1
       in r5                ; sample MISO while SCK is high
       add ab, ram, r5, r5  ; C <- MISO (pins_in bit 7)
       adc ab, ram, r2, r2  ; RX <- 2 * RX + MISO
       dly 2
       xor ab, ram, r4, r7  ; SCK falls
       out r7
       add ab, ram, r6, r3  ; bit count -= 1
       jnz bit

       ldi r7, 4            ; CS# high
       out r7
       dly 11               ; idle between frames
       jmp frame

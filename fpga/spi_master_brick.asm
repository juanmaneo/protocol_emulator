; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; SPI master, mode 0 (CPOL = 0, CPHA = 0), 8-bit frames, MSB first, for one 32-bit brick on the
; Arty A7 (fpga/arty_a7_top.sv). It runs the same protocol as examples/spi_master.asm, with the
; same ISA, and changes four things that depend on the 8-bit datapath of that listing:
;   - IN zero-extends to 32 bits, so `add r5, r5` carries out of bit 31, which is always 0, not
;     out of bit 7. MISO is taken from `sub` instead: C = (pins_in >= 0x80), which is pins_in
;     bit 7 at any width.
;   - The MSB of the TX byte must reach bit 31 for `add` to carry it out. The byte is shifted up
;     24 times after each frame, in the idle time, so the next frame starts with it there.
;   - The bit count steps by -1 held in Q. The 8-bit listing used 255, which is not -1 on 32 bits.
;   - RX is copied to TX and cleared after each frame, so it holds only the frame's byte.
;
; pins_out bit 0 = MOSI, bit 1 = SCK (idle low), bit 2 = CS# (active low, idle high).
; pins_in bit 7 = MISO, sampled while SCK is high. The other pins_in bits are not read.
;
; Each frame sends the byte received in the previous frame (0x00 for the first frame), so every
; MISO byte appears on MOSI one frame later.
;
; r0 = 0 (never written), r1 = TX shift register (byte in bits 31..24), r2 = RX byte, r3 = bit
; counter, r4 = 2 (SCK mask), r5 = pins_in sample, r6 = 0x80 (MISO threshold), r7 = value on
; pins_out, Q = -1 (bit counter step). Registers start at zero, so the first frame sends 0x00.
;
; A bit takes 23 cycles. SCK is high for 10 of them.
       ldi r4, 2
       ldi r6, 128          ; MISO threshold, 0x80
       ldi r3, 1
       sub za, q, r3, r0    ; Q = 0 - 1 = -1
       ldi r7, 4            ; idle: CS# high, SCK low, MOSI low
       out r7
       dly 7                ; idle before the first frame

frame: ldi r3, 8
       ldi r7, 0            ; CS# low
       out r7
       dly 3

bit:   add ab, ram, r1, r1  ; C <- TX bit 31 (next MOSI bit), TX shifted left
       adc za, ram, r0, r7  ; r7 <- C: MOSI on bit 0, SCK low
       out r7
       dly 3
       xor ab, ram, r4, r7  ; SCK rises
       out r7
       dly 1
       in r5                ; sample MISO while SCK is high
       sub ab, nop, r5, r6  ; C <- MISO = pins_in bit 7
       adc ab, ram, r2, r2  ; RX <- 2 * RX + MISO
       dly 2
       xor ab, ram, r4, r7  ; SCK falls
       out r7
       add aq, ram, r3, r3  ; bit count -= 1
       jnz bit

       ldi r7, 4            ; CS# high
       out r7
       add za, ram, r2, r1  ; TX <- RX byte of this frame
       ldi r2, 0            ; RX gathers the next frame from zero
       ldi r3, 24
align: add ab, ram, r1, r1  ; TX <<= 1, 24 times: the byte moves up to bits 31..24
       add aq, ram, r3, r3  ; count -= 1
       jnz align
       dly 11               ; idle between frames
       jmp frame

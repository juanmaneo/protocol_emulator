; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Fills the SSD1331's 96x64 RGB565 display with white. The Arty top-level OLED sequencer performs
; the panel reset and complete initialization before releasing this program to stream pixel data.
;
; pins_out bit 0 = MOSI, bit 1 = SCK, bit 2 = CS# (active low), bit 3 = D/C# (high = data),
; bit 4 = RES# (active low), bit 5 = VCCEN. Bit 6 (PMODEN) is held high by the top level.
; SPI mode 3 keeps SCK high while idle, changes MOSI on falling edges, and samples on rising edges.
;
; The reset colour mode is 65k, so each pixel is two bytes and white is 0xFFFF.
; Q = 1 is the decrement constant; ldi cannot write Q, so it is set through the ALU.
; r2 counts 128 bytes per row and r6 counts 96 rows, covering all 12,288 screen bytes.

        ldi r4, 2
        ldi r6, 1
        add za, q, r6, r0    ; Q = 1
        ldi r5, 58           ; VCC on, RES# high, D/C# data, CS# low, SCK high
        out r5               ; tells the top-level mux that the CPU now owns the OLED pins
        ldi r5, 56           ; MOSI base value with SCK low for mode-3 falling edges
        ldi r2, 128
        ldi r6, 96

pixel:  ldi r1, 0xFF         ; white: both bytes of each 0xFFFF pixel
send:   ldi r3, 1            ; eight passes through the loop make one byte
bit:    add ab, ram, r1, r1  ; C <- MSB of the byte, then the byte shifts left
        adc za, ram, r5, r7  ; MOSI = C in bit 0, SCK low
        out r7
        dly 6                ; SCK low for 9 cycles (90 ns), above the 75 ns minimum
        xor ab, ram, r4, r7  ; SCK rises
        out r7
        dly 1                ; SCK high for 9 cycles, the same margin as the low phase
        add ab, ram, r3, r3
        jnz bit

        sub aq, ram, r2, r2  ; one pixel byte is done
        jnz pixel
        ldi r2, 128          ; start the next row
        sub aq, ram, r6, r6   ; one row is done
        jnz pixel

done:   ldi r5, 62           ; CS# and SCK idle high; VCC and RES# stay enabled
        out r5
; Nothing follows this word. Running on would wrap to address 0 and start the program again.
halt:   jmp halt

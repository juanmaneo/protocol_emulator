; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Camera Link base configuration serializer: one 28-bit word per pixel clock.
;
; Pins: X0..X3 are data lanes 0..3 (pins_out bits 0..3), CLK is the clock lane
; (bit 4). Bits 5..7 stay 0.
;
; Each pixel clock has 7 slots of B = 6 cycles. In slot s the data lanes carry bit s
; of their 7-bit lanes, LSB first, and CLK is 1111000 over slots 0..6.
; The word is 0x96CD555. Lane L is bits 7L..7L+6, so X0..X3 carry 0x55, 0x2A, 0x33
; and 0x4B. The bit order and the clock pattern follow the Channel Link serializer
; convention from memory. They are not verified against the Camera Link spec.
;
; Timing: a slot is out (1) + dly 3 (4) + ldi of the next slot (1) = 6 cycles. The
; leading nop puts the first slot on cycle 6, so every boundary is a multiple of 6.
; The jmp back takes 3 cycles, so the last slot uses dly 0 to stay 6 cycles.
       nop             ; slot 0 starts on cycle 6
start: ldi r1, 0x1D    ; slot 0: CLK 1, X3..X0 1101
       out r1
       dly 3
       ldi r1, 0x1E    ; slot 1: CLK 1, X3..X0 1110
       out r1
       dly 3
       ldi r1, 0x11    ; slot 2: CLK 1, X3..X0 0001
       out r1
       dly 3
       ldi r1, 0x1A    ; slot 3: CLK 1, X3..X0 1010
       out r1
       dly 3
       ldi r1, 0x05    ; slot 4: CLK 0, X3..X0 0101
       out r1
       dly 3
       ldi r1, 0x06    ; slot 5: CLK 0, X3..X0 0110
       out r1
       dly 3
       ldi r1, 0x09    ; slot 6: CLK 0, X3..X0 1001
       out r1
       dly 0           ; out, dly, jmp (3) and the next ldi make 6
       jmp start

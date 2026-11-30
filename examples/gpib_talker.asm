; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; IEEE-488 (GPIB) source handshake for a talker with 7-bit data. The talker sends
; the counter 0, 1, ..., 0x7F, 0, ... forever.
;
; Positive logic inside the chip: 1 = asserted (true). An external transceiver
; converts to the bus's negative, open-collector logic.
;
; Pins: DIO1..DIO7 are pins_out bits 0..6 (DIOk = bit k-1). DAV is pins_out bit 7
; (1 = data valid). NRFD is pins_in bit 0 (1 = a listener is not ready). NDAC is
; pins_in bit 1 (1 = data not yet accepted). DIO8 is not available, so the data is
; 7 bits and DIO8 is not driven.
;
; Each byte runs the handshake in order: wait for NRFD low; put the data and DAV
; on the lines in one out; wait for NDAC low; release DAV with the data still on
; the lines; wait for NDAC high. With a prompt listener a byte takes 15 cycles.
;
; r1 data, r2 = 1, r3 = data | DAV (scratch), r4 = 0x7F.
       ldi r1, 0                ; first byte
       ldi r2, 1                ; increment
       ldi r4, 0x7F             ; wrap mask
send:  wait low, 0              ; step 1: all listeners ready
       ldi r3, 0x80             ; reload DAV each byte: the or below writes into r3
       or ab, ram, r1, r3       ; r3 <- data | DAV
       out r3                   ; step 2: data and DAV on the bus
       wait low, 1              ; step 3: all listeners accepted
       out r1                   ; step 4: DAV released, data held
       wait high, 1             ; step 5: listeners reset
       add ab, ram, r2, r1      ; r1 <- r1 + 1
       and ab, ram, r4, r1      ; r1 <- r1 & 0x7F
       jmp send                 ; taken jump, 3 cycles

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB4-sideband-style asynchronous serial receiver, logic levels only.
;
; Framing is a logic-level ASSUMPTION, not verified against the USB4 specification:
; idle high, one start bit 0, eight data bits LSB first, and one stop bit 1. The
; nominal rate is 1 Mb/s (96 cycles/bit at 96 MHz). RXD is pins_in bit 0.
; pins_out is zero while waiting and sampling, so its reset-low level is idle.
; Each valid frame emits 0x01 for one cycle as a valid marker, then the received
; byte on pins_out[7:0] for one cycle, then returns to zero. The marker makes even
; a zero byte observable as a pin pulse; sample data in the cycle after the marker.
; This program uses 28 IMEM words and exactly 96 cycles per received bit.
;
; r0 = 0, r1 = 1, r2 = received byte, r3 = sample/masked bit, r4 = bit marker,
; r5 = moving data-bit mask. The marker starts at 0x40 and the mask at 0x01.
; Each sample is isolated to bit 0, replicated with 0 - sample, ANDed with the
; moving mask and ORed into r2, so assembly is LSB first at every datapath width.
;
; Let s be the EX cycle in which WAIT first sees the start bit low. Data bit i is
; sampled at s+144+96i, its centre (the start bit occupies s..s+95). The first
; sample uses WAIT + three setup instructions + DLY 53 + DLY 85 + IN. Subsequent
; samples are 96 cycles apart: IN + six ALU instructions + taken JNZ + DLY 85.
; The stop bit is sampled at s+912, its centre, after DLY 87 on the last-bit path.
; A low stop bit waits for idle high before rearming, without a result pulse. A
; valid marker, byte and clear take three cycles; the receiver returns to WAIT
; before the next back-to-back start edge. The initial WAIT high prevents a
; transmitter's reset-low output prefix from being mistaken for a start bit.
       ldi r0, 0
       ldi r1, 1
       out r0                   ; reset and idle are both low
       wait high, 0             ; arm only after a real idle-high level
start: wait low, 0              ; start bit
       ldi r2, 0
       ldi r4, 0x40
       ldi r5, 1
       dly 53
data:  dly 85
       in r3                    ; sample RXD at the bit centre
       and ab, ram, r1, r3      ; keep only RXD, as 0 or 1
       sub za, ram, r3, r3      ; replicate the sample: 0 - 1 is all ones
       and ab, ram, r5, r3      ; move the replicated sample to its data bit
       or ab, ram, r3, r2       ; assemble the byte LSB first
       add ab, ram, r5, r5      ; next data-bit mask
       add zb, shr, r0, r4      ; marker >>= 1; Z tests the old value
       jnz data
       dly 87
       in r3                    ; sample the stop bit at its centre
       and ab, ram, r1, r3
       jz reject                ; a bad stop bit must not retrigger WAIT low
       out r1                   ; valid marker; also makes a zero byte visible
       out r2                   ; one-cycle parallel result pulse
       out r0                   ; return all outputs low before the next frame
       jmp start
reject: wait high, 0            ; do not accept another start until idle high
       jmp start

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; USB4 sideband symbol transmitter, logic levels only.
;
; Framing verified against USB4 Specification v2.0 (November 2025), Section
; 4.1.1.1 and Figure 4-2: one start bit (logical 0), eight payload bits sent bit 0
; through bit 7, and one stop bit (logical 1). Section 3.3 specifies 1 Mb/s.
; See docs/usb4_sideband.md for the authoritative citation and scope.
; This demo drives high before and between symbols and repeats fixed payload 0xA5
; with no gap beyond the high stop bit. TXD is pins_out bit 0; all other output
; pins stay 0. The initial/high-gap stimulus, payload, reset prefix, and emulator
; pin mapping are local choices, not a complete USB4 transaction or a specification
; pin assignment. pins_out is reset low until the first OUT; a connected receiver
; must wait for idle high before arming so this reset prefix is not mistaken for a
; start bit. This program uses 20 IMEM words.
;
; One bit is exactly 96 cycles, including the taken loop-back edge. At 96 MHz this
; is 1 Mb/s; at the 96.15 MHz Tiny Tapeout clock it is 1.0016 Mb/s.
;
; r0 = 0, r1 = 1, r2 = TX shift register, r3 = output bit, r4 = bit marker,
; r5 = fixed payload. The marker starts at 0x40: Z tests its old value, so the
; data loop executes eight times. OUT changes pins in MEM; DLY n occupies n+1
; cycles and a taken JMP costs 3 cycles. Thus OUT+DLY 92+copy+AND is 96 cycles
; from start to data bit 0. In the data loop, OUT+two shifts+DLY 87+taken JNZ+
; copy+AND is 96 cycles. The last data bit uses DLY 3 instead of the taken branch
; and copy/AND path, also totaling 96 cycles to the stop OUT. STOP+DLY 89+JMP+
; reload+marker setup is 96 cycles back to the next start OUT.
       ldi r0, 0
       ldi r1, 1
       ldi r5, 0xA5
       out r1                   ; idle high for one bit before the first frame
       dly 92
frame: add za, ram, r5, r2      ; reload the fixed payload
       ldi r4, 0x40
start: out r0                   ; start bit
       dly 92
data:  add za, ram, r2, r3      ; copy the next LSB into the output temporary
       and ab, ram, r1, r3      ; keep only that bit
       out r3
       add zb, shr, r0, r2      ; next data bit
       add zb, shr, r0, r4      ; marker >>= 1; Z tests the old value
       dly 87
       jnz data
       dly 3                    ; equalize the not-taken last-bit path
       out r1                   ; stop bit
       dly 89
       jmp frame                ; includes the loop-back edge in the 96-cycle stop bit

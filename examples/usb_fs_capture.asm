; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; One-shot Full-Speed pin capture for the 32-bit Brick, not a USB decoder.
; Initialize CPU SRAM word 6 to 0; reserve CPU words 0..6 exclusively.
; Disable the external D+/D- output driver: the CPU does not own the bus.
; Input 0 = D+, input 1 = D-. Output 7 announces that capture is armed.
; After output 7 rises, hold idle J for at least eight clocks before SYNC.
; The first D- high starts capture; it then samples 90 slots regardless of EOP.
;
; R2..R7 collect 15 two-bit samples each. The first sample occupies bits 30:29,
; the last bits 2:1; bits 31 and 0 are zero. Stores happen only after sampling.
; Word 6 becomes 3 only after all six sample words are stored. Packet framing,
; EOP, PID, CRC, stuffing and capture-window overflow are checked by the host.
; This is one-shot: reset the CPU/Brick and reload before another packet. There is no clock recovery,
; timeout, receive-to-transmit turnaround guarantee or autonomous device logic.
;
; Fifteen iterations need 30 Q shifts. Q=-4 reaches zero after the thirtieth;
; logical instructions preserve C=0, so SBC recreates -4 at each chunk boundary.
; A taken JNZ costs three clocks; on fall-through, LDI + SBC use those same two
; extra clocks. Each IN is therefore eight clocks after the previous one, even
; at a register boundary. DLY 2 centers the first IN four clocks after start.
; These are digital 96 MHz/12 Mb/s timings, not physical timing-closure claims.
;
; Regenerate only this listing: cargo xtask examples usb_fs_capture

        ldi r0, 3
        sub za, nop, r0, r0
        sbc za, q, r0, r0
        ldi r2, 0
        ldi r1, 0x80
        out r1
        wait high, 0
        wait high, 1
        dly 2
chunk0: in r1
        and ab, ram, r0, r1
        or za, shl, r2, r2
        or ab, shl, r1, r2
        or zq, nop, r0, r0
        jnz chunk0
        ldi r3, 0
        sbc za, q, r0, r0
chunk1: in r1
        and ab, ram, r0, r1
        or za, shl, r3, r3
        or ab, shl, r1, r3
        or zq, nop, r0, r0
        jnz chunk1
        ldi r4, 0
        sbc za, q, r0, r0
chunk2: in r1
        and ab, ram, r0, r1
        or za, shl, r4, r4
        or ab, shl, r1, r4
        or zq, nop, r0, r0
        jnz chunk2
        ldi r5, 0
        sbc za, q, r0, r0
chunk3: in r1
        and ab, ram, r0, r1
        or za, shl, r5, r5
        or ab, shl, r1, r5
        or zq, nop, r0, r0
        jnz chunk3
        ldi r6, 0
        sbc za, q, r0, r0
chunk4: in r1
        and ab, ram, r0, r1
        or za, shl, r6, r6
        or ab, shl, r1, r6
        or zq, nop, r0, r0
        jnz chunk4
        ldi r7, 0
        sbc za, q, r0, r0
chunk5: in r1
        and ab, ram, r0, r1
        or za, shl, r7, r7
        or ab, shl, r1, r7
        or zq, nop, r0, r0
        jnz chunk5
        st r2, 0
        st r3, 1
        st r4, 2
        st r5, 3
        st r6, 4
        st r7, 5
        st r0, 6
hold:   jmp hold

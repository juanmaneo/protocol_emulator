; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; One-shot live-refill Full-Speed TX on the uncached 32-bit Rust Brick.
; See usb_fs_stream_tx.md. NOT safe with cached or contended CPU memory.
; CPU word 0 = first eight slots; word 1 = next eight slots (live mailbox).
; Each slot is a two-bit D+/D- pair, earliest in bits 1:0. Upper half = 0.
; Zero word terminates; EOP and trailing J are in the supplied waveform.
; Word 2 = consumed-mailbox sequence (1,2,...) then 0xffff at completion.
; Preload words 0/1 and clear word 2 with input 7 low, then raise input 7.
; After sequence n appears, replace word 1 before the next iteration's LD.
; Outputs 2..7 are LOOKAHEAD DATA, not GPIO/enable/status. Connect only 0/1.
; Every in-packet LD/ST MUST occupy exactly five EX clocks.

        ldi r2, 1
        ldi r3, 1
        out r3
        wait high, 7
        ld r0, 0
slot0:  out r0
        ld r1, 1
        or za, shr, r0, r0
        or za, shr, r0, r0
slot1:  out r0
        st r2, 2
        or za, shr, r0, r0
        or za, shr, r0, r0
slot2:  out r0
        or za, shr, r0, r0
        or za, shr, r0, r0
        dly 4
slot3:  out r0
        or za, shr, r0, r0
        or za, shr, r0, r0
        dly 4
slot4:  out r0
        or za, shr, r0, r0
        or za, shr, r0, r0
        dly 4
slot5:  out r0
        or za, shr, r0, r0
        or za, shr, r0, r0
        dly 4
slot6:  out r0
        or za, shr, r0, r0
        or za, shr, r0, r0
        dly 4
slot7:  out r0
        add ab, ram, r3, r2
        or za, ram, r1, r0
        dly 1
        jnz slot0
        dly 4
        ldi r0, 255
        ldi r3, 255
        or za, shl, r3, r3
        or za, shl, r3, r3
        or za, shl, r3, r3
        or za, shl, r3, r3
        or za, shl, r3, r3
        or za, shl, r3, r3
        or za, shl, r3, r3
        or za, shl, r3, r3
        or ab, ram, r0, r3
        st r3, 2
hold:   jmp hold

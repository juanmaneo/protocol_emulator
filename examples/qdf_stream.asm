; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; QDF/1 on the existing 32-bit Brick: DATA=0, SCK=1, CS=2; outputs 3..7=0.
; 43 instructions. Requires an EXTERNAL FEEDER, not preload-only firmware.
;
; CPU SRAM words 0..2: up to three bytes per word, each byte bit-reversed,
; packed least-significant byte first, followed by a sentinel at bit 8*n.
; Unused words are zero. Word 3: 1 ends this packet, 0 continues under CS low.
; Word 4: status 0=BUSY, 1=READY, 2=ACCEPTED. Other SRAM is untouched.
; Initialize word 4 to BUSY (0) before starting (Brick resets it to zero).
; Begin with input 7 low. Wait READY, fill words 0..3, raise input 7, hold
; the mailbox unchanged until ACCEPTED, then lower input 7 and wait READY.
; Repeat with another chunk (up to 9 bytes). Only the final chunk raises CS.
; This feeder handshake is NOT a QDF receiver handshake: QDF pins are output-only.
;
; All explicit delays are >=50 clocks (520 ns even at 10.4 ns/clock).
; SRAM loads and arbitrary feeder delays only stretch SCK low. No maximum
; low phase or nominal 1 MHz guarantee; this is a minimum-timing transmitter.
; CRC/framing and byte reversal are prepared by the host, not on the CPU.
;
; Reproduce hex (run at repository root):
; cargo run -p protocol_emulator --example qdf_runner -- --assemble > examples/qdf_stream.hex
; Run the real Brick with explicit feeder and print cycle/PC/pins trace:
; cargo run -p protocol_emulator --example qdf_runner -- examples/qdf_1001.mem examples/qdf_1002.mem examples/qdf_1003.mem
; .mem sidecars are raw packet bytes packed into little-endian u32 words;
; the last word is zero padded. The runner validates PacketLen/CRC and
; converts them to mailbox chunks. They are NOT direct mailbox SRAM images.

        ldi r0, 0
        ldi r1, 1
        ldi r2, 2
        ldi r3, 4
        out r3
        dly 49
ready:  wait low, 7
        st r1, 4
        wait high, 7
        st r0, 4
        ld r7, 3
        ld r4, 0
        ldi r5, 2
        out r0
        dly 49
word:   or za, q, r4, r0
        jz accepted_chunk
bit:    and aq, ram, r1, r6
        out r6
        dly 49
        or ab, ram, r2, r6
        out r6
        dly 49
        xor ab, ram, r2, r6
        out r6
        or zq, shr, r0, r6
        sub aq, nop, r1, r0
        jnz bit
        or zb, shr, r0, r5
        jz accepted_chunk
        and ab, nop, r1, r5
        jz third
        ld r4, 1
        jmp word
third:  ld r4, 2
        jmp word
accepted_chunk:
        dly 49
        or za, nop, r7, r0
        jz publish
        out r3
        dly 49
publish:
        st r2, 4
        jmp ready

; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; I3C master, SDR private write to the device with dynamic address 0x2A. The header is
; 0x54 (address << 1 | write), acknowledged like an I2C address. Two data bytes follow,
; 0x3C and 0x07. Each has a 9th bit T, the odd parity of the byte: T = 1 for 0x3C (four
; ones) and T = 0 for 0x07 (three ones). The device does not acknowledge data bytes.
; A NACK on the header sends STOP and starts again, as in i2c_write.asm.
;
; pins_out bit 0 = SDA, bit 1 = SCL. Both lines are open drain: 0 pulls the line low,
; 1 releases it. pins_in shows the bus levels in the same bits.
;
; r0 = 0x7F, r1 = complement of the byte being sent, r2 = bit counter (-8 counts up to 0),
; r3 = 1, r4 = 2 (SCL mask), r5 = value of the 9th bit (release for the header ACK, T for
; data) and then the pins_in sample, r6 = byte index (0 header, 1 and 2 data, 3 done),
; r7 = value on pins_out. Q stays 0 (its reset value, only shifted), so ADC with Q gives C.
init:   ldi r0, 0x7F
        ldi r3, 1
        ldi r4, 2
        ldi r7, 3              ; idle: SDA and SCL released
        out r7
start:  ldi r7, 2              ; START: SDA falls while SCL is high
        out r7
        dly 3
        ldi r7, 0              ; SCL low
        out r7
        dly 3
next:   ldi r5, 1              ; 9th bit is 1 unless the byte is 0x07 (T = 0)
        add za, nop, r6, r6    ; index 0: header
        jnz s1
        ldi r1, 0xAB           ; complement of 0x54
        jmp send
s1:     xor ab, nop, r3, r6    ; index 1: data 0x3C, T = 1
        jnz s2
        ldi r1, 0xC3           ; complement of 0x3C
        jmp send
s2:     xor ab, nop, r4, r6    ; index 2: data 0x07, T = 0
        jnz stop
        ldi r1, 0xF8           ; complement of 0x07
        ldi r5, 0
send:   ldi r2, 8
        sub zb, ram, r0, r2    ; r2 <- -8: 0xF8 would not wrap to 0 on the brick
bit:    sub ab, nop, r0, r1    ; C <- MSB: 0x7F - r1 has no borrow exactly when bit 7 is set
        adc zq, ram, r0, r7    ; SDA <- C, SCL low
        out r7
        and ab, shl, r0, r1    ; mask bit 7 before the shift, so r1 stays below 256 for the compare
        dly 2                  ; and + dly 2 is 4 cycles, the same SCL timing as a dly 3
        xor ab, ram, r4, r7    ; SCL high
        out r7
        dly 3
        xor ab, ram, r4, r7    ; SCL low
        out r7
        add ab, ram, r3, r2    ; one bit done
        jnz bit
        add za, ram, r5, r7    ; 9th bit: SDA <- r5, SCL low
        out r7
        dly 3
        xor ab, ram, r4, r7    ; SCL high
        out r7
        dly 1
        in r5                  ; sample SDA
        xor ab, ram, r4, r7    ; SCL low
        out r7
        add za, nop, r6, r6    ; Z set for the header
        jnz next_byte          ; data: no acknowledge
        and ab, nop, r3, r5    ; header: Z set if SDA is low (ACK)
        jnz stop               ; NACK: STOP and start over
next_byte:
        add ab, ram, r3, r6
        jmp next
stop:   ldi r6, 0
        ldi r7, 0              ; SDA low, SCL low
        out r7
        dly 3
        ldi r7, 2              ; SCL high
        out r7
        dly 3
        ldi r7, 3              ; SDA high while SCL is high: STOP
        out r7
        dly 7
        jmp start

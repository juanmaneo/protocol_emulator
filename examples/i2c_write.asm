; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; I2C master: writes 0xAB to register 0x10 of the device at 7-bit address 0x50 (an
; EEPROM), then sends STOP and starts again. A NACK on any byte, for example while the
; device is busy, sends STOP and restarts the transaction.
;
; pins_out bit 0 = SDA, bit 1 = SCL. Both lines are open drain: 0 pulls the line low,
; 1 releases it. pins_in shows the bus levels in the same bits, for the ACK check.
;
; r0 = 0, r1 = byte being sent, r2 = bit counter (starts at 0xF8 and counts up to 0 in
; eight steps), r3 = 1, r4 = 2 (SCL mask), r5 = pins_in sample, r6 = byte index
; (0 address, 1 register, 2 data, 3 done), r7 = value on pins_out.
init:   ldi r3, 1
        ldi r4, 2
        ldi r7, 3              ; idle: SDA and SCL released
        out r7
        dly 7
start:  ldi r7, 2              ; START: SDA falls while SCL is high
        out r7
        dly 3
        ldi r7, 0              ; SCL low
        out r7
        dly 3
next:   add za, nop, r6, r6    ; index 0: address byte, 0x50 << 1 | write
        jnz s1
        ldi r1, 0xA0
        jmp send
s1:     xor ab, nop, r3, r6    ; index 1: register address
        jnz s2
        ldi r1, 0x10
        jmp send
s2:     xor ab, nop, r4, r6    ; index 2: data
        jnz stop
        ldi r1, 0xAB
        jmp send
send:   ldi r2, 0xF8
bit:    add ab, ram, r1, r1    ; C <- next bit (MSB of r1), r1 shifted left
        adc za, ram, r0, r7    ; SDA <- C, SCL low
        out r7
        dly 3
        xor ab, ram, r4, r7    ; SCL high
        out r7
        dly 3
        xor ab, ram, r4, r7    ; SCL low
        out r7
        add ab, ram, r3, r2    ; one bit done
        jnz bit
        ldi r7, 1              ; ACK slot: release SDA, SCL low
        out r7
        dly 3
        xor ab, ram, r4, r7    ; SCL high
        out r7
        dly 1
        in r5                  ; SDA is low if the device acknowledged
        xor ab, ram, r4, r7    ; SCL low
        out r7
        and ab, nop, r3, r5    ; Z set if SDA is low (ACK)
        jnz stop               ; NACK: STOP and start over
        add ab, ram, r3, r6    ; next byte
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

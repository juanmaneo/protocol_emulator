; SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
; SPDX-License-Identifier: Apache-2.0
; Wait for pin 0 to go high, then echo the input pins to the output pins forever.
start: wait high, 0
       in r1
       out r1
       jmp start

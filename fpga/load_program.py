#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Loads a program into the Matriochki brick on the Arty A7 over the USB-UART (docs/arty_a7.md).

The stream is the command protocol of fpga/arty_a7_brick_loader.sv, one byte per UART frame:
  0x20 | s          out_sel = s (--view), which selects the JB view
  0x10 | b, 22 bytes eFPGA configuration of bridge b (--efpga b=FILE), bit 7 of byte 0 first
  0x00, 128 bytes    IMEM image: the high and low byte of words 0 to 63

Set SW3 up before running this script: the brick is held in reset while the stream loads. Then set
SW3 down, and the brick runs the program. BTN0 restarts it.
"""

import argparse
import os
import sys
import termios
import tty

IMEM_WORDS = 64
NOP = 0xE000
CFG_BYTES = 22
CMD_IMEM = 0x00
CMD_EFPGA = 0x10
CMD_VIEW = 0x20
DEFAULT_PORT = "/dev/ttyUSB1"
BAUD = termios.B115200


def read_words(path):
    """Returns the 64 IMEM words of a listing: one hex word per line, # starts a comment."""
    words = []
    with open(path, encoding="utf-8") as listing:
        for number, line in enumerate(listing, 1):
            text = line.split("#", 1)[0].strip()
            if not text:
                continue
            try:
                word = int(text, 16)
            except ValueError:
                raise SystemExit(f"{path}:{number}: not a hex word: {text!r}") from None
            if not 0 <= word <= 0xFFFF:
                raise SystemExit(f"{path}:{number}: {text} does not fit in 16 bits")
            words.append(word)
    if len(words) > IMEM_WORDS:
        raise SystemExit(f"{path}: {len(words)} words, but the IMEM holds {IMEM_WORDS}")
    # Every IMEM word is written, because docs/isa.md requires all 64 words before the brick runs.
    return words + [NOP] * (IMEM_WORDS - len(words))


def read_efpga(path):
    """Returns the 22 configuration bytes of an eFPGA chain: hex bytes, # starts a comment."""
    values = []
    with open(path, encoding="utf-8") as config:
        for number, line in enumerate(config, 1):
            for token in line.split("#", 1)[0].split():
                try:
                    value = int(token, 16)
                except ValueError:
                    raise SystemExit(f"{path}:{number}: not a hex byte: {token!r}") from None
                if not 0 <= value <= 0xFF:
                    raise SystemExit(f"{path}:{number}: {token} does not fit in 8 bits")
                values.append(value)
    if len(values) != CFG_BYTES:
        raise SystemExit(f"{path}: {len(values)} bytes, but an eFPGA chain takes {CFG_BYTES}")
    return values


def build_stream(words, efpga, view):
    """Returns the command stream: the view, the eFPGA chains, then the IMEM image."""
    stream = bytearray()
    if view is not None:
        stream.append(CMD_VIEW | view)
    for bridge, values in sorted(efpga.items()):
        stream.append(CMD_EFPGA | bridge)
        stream.extend(values)
    stream.append(CMD_IMEM)
    for word in words:
        stream.extend((word >> 8, word & 0xFF))
    return bytes(stream)


def send(port, data):
    """Writes data to the serial port at 115200 8N1 with no flow control, and waits for it to drain."""
    fd = os.open(port, os.O_RDWR | os.O_NOCTTY)
    try:
        tty.setraw(fd)
        attrs = termios.tcgetattr(fd)
        attrs[2] &= ~(termios.CSIZE | termios.PARENB | termios.CSTOPB | termios.CRTSCTS)
        attrs[2] |= termios.CS8 | termios.CREAD | termios.CLOCAL
        attrs[4] = attrs[5] = BAUD
        termios.tcsetattr(fd, termios.TCSANOW, attrs)
        pending = memoryview(data)
        while pending:
            pending = pending[os.write(fd, pending) :]
        termios.tcdrain(fd)
    finally:
        os.close(fd)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("program", help="listing with one hex IMEM word per line")
    parser.add_argument(
        "--port",
        default=DEFAULT_PORT,
        help="USB-UART serial port of the Arty (default %(default)s)",
    )
    parser.add_argument(
        "--efpga",
        action="append",
        default=[],
        metavar="BRIDGE=FILE",
        help="eFPGA configuration of bridge 0 to 3: 22 hex bytes in FILE",
    )
    parser.add_argument(
        "--view",
        type=int,
        metavar="N",
        help="JB view, 0 to 15 (6 shows trap_pc after a trap); sent before the program",
    )
    parser.add_argument(
        "--dump",
        metavar="FILE",
        help="write the byte stream to FILE instead of sending it to the port",
    )
    args = parser.parse_args(argv)

    efpga = {}
    for item in args.efpga:
        bridge_text, _, path = item.partition("=")
        if bridge_text not in {"0", "1", "2", "3"} or not path:
            parser.error(f"--efpga takes BRIDGE=FILE with BRIDGE 0 to 3, not {item!r}")
        efpga[int(bridge_text)] = read_efpga(path)
    if args.view is not None and not 0 <= args.view <= 15:
        parser.error("--view takes 0 to 15")

    data = build_stream(read_words(args.program), efpga, args.view)
    if args.dump:
        with open(args.dump, "wb") as out:
            out.write(data)
        print(f"wrote {len(data)} bytes to {args.dump}")
        return 0

    print(f"SW3 must be up: sending {len(data)} bytes to {args.port} at 115200 8N1")
    send(args.port, data)
    print("done: set SW3 down to run the brick (BTN0 restarts it and clears eFPGA configs)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

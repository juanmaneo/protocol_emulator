# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Tests for fpga/load_program.py: the parsers, the byte stream and the serial path.

The serial path runs through a pseudo-terminal, so no board is needed. Scratch files live under
target/tmp, as the rest of the project's scripts do. Run from the project root with
`python3 -m unittest discover -s fpga -p 'test_*.py'`, as scripts/fpga_test.sh does.
"""

import contextlib
import io
import os
import pathlib
import pty
import select
import tempfile
import threading
import time
import unittest

import load_program

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCRATCH = ROOT / "target" / "tmp"


class Scratch(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        scratch = tempfile.TemporaryDirectory(dir=SCRATCH, prefix="load_program.")
        self.addCleanup(scratch.cleanup)
        self.dir = pathlib.Path(scratch.name)

    def write(self, name, text):
        path = self.dir / name
        path.write_text(text, encoding="utf-8")
        return str(path)


class ReadWordsTest(Scratch):
    def test_pads_with_nops_and_skips_comments(self):
        path = self.write("p.hex", "# header\nC802  # ldi r4, 2\n\n0xCC80\n")
        words = load_program.read_words(path)
        self.assertEqual(words[:2], [0xC802, 0xCC80])
        self.assertEqual(words[2:], [0xE000] * 62)
        self.assertEqual(len(words), load_program.IMEM_WORDS)

    def test_rejects_more_than_64_words(self):
        path = self.write("long.hex", "E000\n" * 65)
        with self.assertRaises(SystemExit):
            load_program.read_words(path)

    def test_rejects_text_and_wide_words(self):
        for text in ("XYZ\n", "1FFFF\n"):
            with self.subTest(text=text):
                with self.assertRaises(SystemExit):
                    load_program.read_words(self.write("bad.hex", text))


class ReadEfpgaTest(Scratch):
    def test_reads_22_bytes_with_comments(self):
        text = "# eFPGA of bridge 2\n" + " ".join(f"{i:02X}" for i in range(22)) + "  # end\n"
        values = load_program.read_efpga(self.write("cfg.hex", text))
        self.assertEqual(values, list(range(22)))

    def test_rejects_wrong_length(self):
        with self.assertRaises(SystemExit):
            load_program.read_efpga(self.write("short.hex", "00 " * 21))


class StreamTest(unittest.TestCase):
    def test_imem_stream_is_header_then_high_low_bytes(self):
        words = [0xC802, 0xCC80] + [0xE000] * 62
        stream = load_program.build_stream(words, {}, None)
        self.assertEqual(len(stream), 1 + 2 * load_program.IMEM_WORDS)
        self.assertEqual(stream[0], 0x00)
        self.assertEqual(stream[1:5], bytes([0xC8, 0x02, 0xCC, 0x80]))
        self.assertEqual(stream[-2:], bytes([0xE0, 0x00]))

    def test_view_then_efpga_then_imem(self):
        words = [0xE000] * load_program.IMEM_WORDS
        cfg = list(range(22))
        stream = load_program.build_stream(words, {2: cfg}, 6)
        self.assertEqual(stream[0], 0x26)
        self.assertEqual(stream[1], 0x12)
        self.assertEqual(list(stream[2:24]), cfg)
        self.assertEqual(stream[24], 0x00)


class SerialTest(Scratch):
    def test_bytes_reach_the_port_unchanged(self):
        data = bytes(range(256))
        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        sender = threading.Thread(target=load_program.send, args=(os.ttyname(slave), data))
        sender.start()
        received = self.read_until(master, len(data))
        sender.join(10)
        self.assertFalse(sender.is_alive())
        self.assertEqual(received, data)

    def test_main_sends_the_stream_to_the_port(self):
        program = self.write("p.hex", "C802\n")
        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        expected = bytes([0x00, 0xC8, 0x02]) + bytes([0xE0, 0x00]) * 63
        sender = threading.Thread(
            target=self.run_main, args=(["--port", os.ttyname(slave), program],)
        )
        sender.start()
        received = self.read_until(master, len(expected))
        sender.join(10)
        self.assertFalse(sender.is_alive())
        self.assertEqual(received, expected)

    @staticmethod
    def run_main(argv):
        with contextlib.redirect_stdout(io.StringIO()):
            load_program.main(argv)

    @staticmethod
    def read_until(master, length):
        received = bytearray()
        deadline = time.monotonic() + 10
        while len(received) < length and time.monotonic() < deadline:
            ready, _, _ = select.select([master], [], [], 0.1)
            if ready:
                received += os.read(master, 4096)
        return bytes(received)


class DumpTest(Scratch):
    def test_dump_writes_the_stream_without_a_port(self):
        program = self.write("p.hex", "C802\n")
        dump = str(self.dir / "stream.bin")
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(load_program.main(["--dump", dump, program]), 0)
        self.assertEqual(
            pathlib.Path(dump).read_bytes(),
            bytes([0x00, 0xC8, 0x02]) + bytes([0xE0, 0x00]) * 63,
        )


if __name__ == "__main__":
    unittest.main()

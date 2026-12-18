# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0

import re
import unittest
from pathlib import Path

INFO = Path(__file__).resolve().parent.parent / "docs/info.md"


class DatasheetTests(unittest.TestCase):
    def test_info_has_no_in_page_anchor_links(self) -> None:
        # The Tiny Tapeout action converts info.md to Typst with
        # pandoc. Its headings get no labels, so a link to #anchor
        # fails the compile.
        text = INFO.read_text(encoding="utf-8")
        links = re.findall(r"\]\(#[^)]*\)", text)
        self.assertEqual(links, [], "the datasheet cannot resolve these")


if __name__ == "__main__":
    unittest.main()

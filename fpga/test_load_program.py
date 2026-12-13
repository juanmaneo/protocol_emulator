"""Tests for the FPGA loader compatibility launcher."""

import unittest
from unittest.mock import patch

from fpga import load_program


class LoadProgramTests(unittest.TestCase):
    """Exercise the launcher through its public entry point."""

    def test_main_runs_cargo_with_forwarded_arguments(self) -> None:
        """Forward arguments and use a resolved executable path."""
        with (
            patch.object(
                load_program.shutil, "which", return_value="/bin/cargo"
            ),
            patch.object(load_program.subprocess, "run") as run,
            patch.object(
                load_program.sys,
                "argv",
                ["load_program.py", "--port", "COM3"],
            ),
        ):
            exit_code = load_program.main()

        self.assertEqual(
            exit_code, 0, "successful Cargo run should return zero"
        )
        run.assert_called_once_with(
            ["/bin/cargo", "xtask", "fpga-load", "--port", "COM3"],
            cwd=load_program.ROOT,
            check=True,
        )

    def test_main_returns_cargo_failure_status(self) -> None:
        """Preserve Cargo's nonzero exit status."""
        failure = load_program.subprocess.CalledProcessError(7, ["cargo"])
        with (
            patch.object(
                load_program.shutil, "which", return_value="/bin/cargo"
            ),
            patch.object(load_program.subprocess, "run", side_effect=failure),
        ):
            exit_code = load_program.main()

        self.assertEqual(
            exit_code, 7, "Cargo failure status should be preserved"
        )

    def test_main_fails_when_cargo_is_missing(self) -> None:
        """Fail clearly when Cargo cannot be resolved."""
        with (
            patch.object(load_program.shutil, "which", return_value=None),
            self.assertRaisesRegex(FileNotFoundError, "cargo"),
        ):
            load_program.main()


if __name__ == "__main__":
    unittest.main()

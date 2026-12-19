# SPDX-License-Identifier: Apache-2.0


"""Test public Spade runners with fake underlying tools."""

import os
import subprocess  # ruff: ignore[suspicious-subprocess-import] -- fixed argv.
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FAKE_TOOL = """#!/bin/sh
set -eu
{
    printf '%s' "$PWD"
    printf '|%s' "$@"
    printf '\\n'
} >> "$CALL_LOG"
"""


class WrapperTests(unittest.TestCase):
    """Check caller-relative tools at the public shell entry points."""

    def run_wrapper(
        self, script: str, *arguments: str
    ) -> tuple[str, list[str]]:
        """Return the invocation cwd and fake-tool calls."""
        with tempfile.TemporaryDirectory() as directory:
            invocation = Path(directory).resolve()
            binary = invocation / "bin"
            binary.mkdir()
            log = invocation / "calls.log"
            for name in ("dune", "python3"):
                executable = binary / name
                executable.write_text(FAKE_TOOL, encoding="utf-8")
                executable.chmod(0o755)
            environment = dict(os.environ)
            environment.update(
                PATH=f"{binary}:{environment['PATH']}",
                CALL_LOG=str(log),
            )
            result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
                [str(ROOT / "scripts" / script), *arguments],
                cwd=invocation,
                env=environment,
                capture_output=True,
                text=True,
                check=False,
                timeout=15,
            )
            self.assertEqual(
                result.returncode,
                0,
                msg=f"{script} should accept fake tools:\n"
                f"{result.stdout}{result.stderr}",
            )
            calls = log.read_text(encoding="utf-8").splitlines()
            return str(invocation), calls

    def test_topology_preserves_forwarded_relative_tools(self) -> None:
        """Resolve forwarded topology tools from the caller's cwd."""
        invocation, calls = self.run_wrapper(
            "check_spade_topology.sh",
            "--spade",
            "bin/spade",
            "--transpiler",
            "custom-transpiler",
            "--bricks",
            "1",
        )
        self.assertTrue(
            calls[-1].startswith(f"{invocation}|"),
            msg="the topology CLI should inherit the invocation cwd",
        )
        self.assertTrue(
            calls[-1].endswith(
                "|--spade|bin/spade|--transpiler|custom-transpiler|--bricks|1"
            ),
            msg="the topology wrapper should forward relative tools unchanged",
        )

    def test_four_state_preserves_forwarded_relative_tools(self) -> None:
        """Resolve forwarded four-state tools from the caller's cwd."""
        invocation, calls = self.run_wrapper(
            "test_spade_four_state.sh",
            "--spade",
            "bin/spade",
            "--transpiler",
            "custom-transpiler",
        )
        self.assertTrue(
            calls[-1].startswith(f"{invocation}|"),
            msg="the four-state CLI should inherit the invocation cwd",
        )
        self.assertTrue(
            calls[-1].endswith(
                "|--spade|bin/spade|--transpiler|custom-transpiler"
            ),
            msg="the four-state wrapper should preserve relative tools",
        )


if __name__ == "__main__":
    unittest.main()

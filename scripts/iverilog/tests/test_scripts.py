# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Test public installer/check commands with fake underlying tools."""

import os
import re
import shutil

# Only fixed argv is executed, never shell strings.
import subprocess  # ruff: ignore[suspicious-subprocess-import]
import tempfile
import unittest
from pathlib import Path

TOOL = Path(__file__).resolve().parents[1]
PINS = dict(
    re.findall(
        r"^readonly (IVERILOG_\w+)=(\S+)$",
        (TOOL / "pins.sh").read_text(encoding="utf-8"),
        flags=re.MULTILINE,
    )
)
VERSION = PINS["IVERILOG_VERSION"]
BASE = PINS["IVERILOG_BASE"]
REPOSITORY = PINS["IVERILOG_REPOSITORY"]

GIT = """#!/bin/sh
set -eu
printf '%s\\n' "$*" >> "$TRACE"
case "$*" in
    init*)
        mkdir "$3"
        printf '#!/bin/sh\\necho configure >> "$TRACE"\\n' > "$3/configure"
        chmod +x "$3/configure"
        ;;
    *fetch*) [ "$MODE" != fetch-failure ] ;;
    *rev-parse*)
        if [ "$MODE" = wrong-head ]; then echo wrong; else echo "$BASE"; fi
        ;;
    *'apply --check'*) [ "$MODE" != patch-failure ] ;;
esac
"""

COMPILER = """#!/bin/sh
set -eu
if [ "$1" = -V ]; then
    if [ "$MODE" = wrong-compiler ]; then echo unpatched; else
        echo "Icarus Verilog version 13.0 (stable) ($VERSION)"
    fi
    exit 0
fi
[ "$MODE" != compile-failure ] || exit 1
[ "$MODE" != compile-warning ] || echo 'warning: unexpected' >&2
for last do :; done
case "$last" in
    *net_input_coercion.sv)
        if [ "$MODE" != missing-net-warning ]; then
            printf '%s:12: warning: input port a is coerced to inout.\\n' \
                "$last" >&2
        fi
        [ "$MODE" != extra-net-warning ] || echo 'warning: extra' >&2
        ;;
esac
"""

RUNTIME = """#!/bin/sh
set -eu
if [ "$1" = -V ]; then
    if [ "$MODE" = wrong-runtime ]; then echo unpatched; else
        echo "Icarus Verilog runtime version 13.0 (stable) ($VERSION)"
    fi
    exit 0
fi
for last do :; done
case "$last" in
    *br_gh1730.vvp)
        if [ "$MODE" = failed-marker ]; then echo FAILED
        else echo PASSED; fi ;;
    *variable_input_conformance.vvp)
        printf 'PASS variable inputs: 40 %s\\n' \
            'four-state/signed/two-state/old-state checks'
        printf '%s:70: $finish called at 24000 (1ps)\\n' \
            "$FIXTURES/variable_input_conformance.sv" ;;
    *net_input_coercion.vvp)
        echo 'PASS: genuine net input coercion retained'
        printf '%s:17: $finish called at 1000 (1ps)\\n' \
            "$FIXTURES/net_input_coercion.sv" ;;
    *vpi_probe.vvp)
        [ "$MODE" != vpi-load-failure ] || exit 1
        echo 'PASS: installed VPI loaded' ;;
esac
"""

MAKE = """#!/bin/sh
set -eu
printf 'make %s\\n' "$*" >> "$TRACE"
[ "$MODE" != make-failure ]
"""


class ScriptTests(unittest.TestCase):
    """Check public entry points and retain failed-command artifacts."""

    def setUp(self) -> None:
        """Isolate recipes without touching installed tools."""
        scratch = tempfile.TemporaryDirectory(prefix="iverilog-public-test-")
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.recipe = self.root / "recipe"
        shutil.copytree(TOOL, self.recipe)
        self.prefix = self.root / "install"
        self.work = self.root / "work"
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.env = dict(os.environ)
        self.env.update(
            PATH=f"{self.bin}:{os.environ['PATH']}",
            TRACE=str(self.root / "trace"),
            MODE="healthy",
            VERSION=VERSION,
            BASE=BASE,
            FIXTURES=str(self.recipe / "tests/fixtures"),
        )
        self.executable(self.bin / "git", GIT)
        self.executable(self.bin / "make", MAKE)

    @staticmethod
    def executable(path: Path, content: str) -> None:
        """Write a fake executable beneath the command being tested."""
        path.write_text(content, encoding="utf-8")
        path.chmod(0o755)

    def run_script(self, script: str) -> subprocess.CompletedProcess[str]:
        """Run a bounded entry point and retain diagnostics."""
        # Fixed public script and paths below this test's directory.
        return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
            [
                "/bin/sh",
                str(self.recipe / script),
                str(self.prefix),
                str(self.work),
            ],
            env=self.env,
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )

    def reject(self, script: str, message: str = "") -> None:
        """Require failure and the specified actionable diagnostic."""
        result = self.run_script(script)
        output = result.stdout + result.stderr
        self.assertNotEqual(
            result.returncode, 0, f"{script} should have failed:\n{output}"
        )
        if message:
            self.assertIn(
                message, output, f"{script} should report {message!r}"
            )

    def _assert_not_built(self) -> None:
        """Require that configure and make never ran."""
        trace = (self.root / "trace").read_text(encoding="utf-8")
        self.assertNotIn("configure", trace, "configure must not run")
        self.assertNotIn("make ", trace, "make must not run")

    def fake_installation(self) -> None:
        """Provide a healthy pair, then inject one failure per test."""
        binary_dir = self.prefix / "bin"
        binary_dir.mkdir(parents=True)
        self.executable(binary_dir / "iverilog", COMPILER)
        self.executable(binary_dir / "vvp", RUNTIME)
        self.executable(
            binary_dir / "iverilog-vpi",
            '#!/bin/sh\n[ "$MODE" != vpi-warning ] || echo "warning: VPI"\n'
            'echo "Compiling probe"\n',
        )
        backend_dir = self.prefix / "lib/ivl"
        backend_dir.mkdir(parents=True)
        for backend in ("ivl", "ivlpp", "vvp.tgt", "system.vpi"):
            (backend_dir / backend).touch()

    def test_patch_checksum_before_fetch(self) -> None:
        """Reject modified patch bytes before any source operation."""
        patch = self.recipe / "v13_0-input-var.patch"
        patch.write_text(
            patch.read_text(encoding="utf-8") + "\n", encoding="utf-8"
        )
        self.reject("install.sh", "FAILED")
        self.assertFalse((self.root / "trace").exists(), "must not fetch")

    def test_refuse_existing_work(self) -> None:
        """Never reuse an existing or failed build directory."""
        self.work.mkdir()
        self.reject("install.sh")
        self.assertFalse((self.root / "trace").exists(), "must not fetch")

    def test_refuse_installed_tool(self) -> None:
        """Never replace an existing compiler, runtime or VPI helper."""
        self.fake_installation()
        self.reject("install.sh", "refusing to replace")

    def test_fetch_failure(self) -> None:
        """A failed exact-commit fetch must stop the build."""
        self.env["MODE"] = "fetch-failure"
        self.reject("install.sh", "cannot fetch")
        self._assert_not_built()

    def test_wrong_head(self) -> None:
        """A different fetched HEAD must not reach patch application."""
        self.env["MODE"] = "wrong-head"
        self.reject("install.sh", "unexpected HEAD")
        self.assertNotIn(
            "apply", (self.root / "trace").read_text(encoding="utf-8")
        )

    def test_patch_application_failure(self) -> None:
        """Reject a nonapplicable patch before compilation."""
        self.env["MODE"] = "patch-failure"
        self.reject("install.sh", "patch does not apply")
        self._assert_not_built()

    def test_build_failure(self) -> None:
        """Propagate make failure without claiming installation."""
        self.env["MODE"] = "make-failure"
        self.reject("install.sh")
        trace = (self.root / "trace").read_text(encoding="utf-8")
        self.assertIn("configure", trace, "the build should have started")
        self.assertFalse(self.prefix.exists(), "failed build must not install")

    def test_checker_healthy_pair(self) -> None:
        """Require a passing baseline for meaningful rejection tests."""
        self.fake_installation()
        result = self.run_script("check.sh")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_checker_rejections(self) -> None:
        """Reject version, diagnostic, result and VPI failures."""
        self.fake_installation()
        modes = (
            "wrong-compiler",
            "wrong-runtime",
            "compile-failure",
            "compile-warning",
            "failed-marker",
            "missing-net-warning",
            "extra-net-warning",
            "vpi-warning",
            "vpi-load-failure",
        )
        for mode in modes:
            with self.subTest(mode=mode):
                self.env["MODE"] = mode
                self.work = self.root / mode
                self.reject("check.sh")

    def test_no_path_fallback(self) -> None:
        """Reject missing installed binaries without host fallback."""
        self.prefix.mkdir()
        self.reject("check.sh", "missing installed tool")

    def test_missing_backend(self) -> None:
        """Reject labels without an installed backend."""
        binary_dir = self.prefix / "bin"
        binary_dir.mkdir(parents=True)
        for binary in ("iverilog", "vvp", "iverilog-vpi"):
            self.executable(binary_dir / binary, "#!/bin/sh\nexit 0\n")
        self.reject("check.sh", "missing installed backend")

    def test_environment_cannot_change_pins(self) -> None:
        """Inherited environment must not override trusted pins."""
        self.env.update(
            IVERILOG_BASE="wrong",
            IVERILOG_REPOSITORY="https://invalid.example/other",
            IVERILOG_PATCH_SHA256="wrong",
            IVERILOG_VERSION="wrong",
            MODE="wrong-head",
        )
        self.reject("install.sh", "unexpected HEAD")
        trace = (self.root / "trace").read_text(encoding="utf-8")
        self.assertIn(
            f"--no-tags {REPOSITORY} {BASE}",
            trace,
        )

    def test_refuse_dangling_installed_tool(self) -> None:
        """Reject an existing dangling tool symlink."""
        binary_dir = self.prefix / "bin"
        binary_dir.mkdir(parents=True)
        (binary_dir / "vvp").symlink_to("missing")
        self.reject("install.sh", "refusing to replace")

    def test_reject_relative_work(self) -> None:
        """Require absolute scratch paths for both public commands."""
        self.work = Path("relative")
        for script in ("install.sh", "check.sh"):
            with self.subTest(script=script):
                self.reject(script, "must be absolute")

    def test_reject_relative_prefix(self) -> None:
        """Require an absolute prefix for both public commands."""
        self.prefix = Path("relative")
        for script in ("install.sh", "check.sh"):
            with self.subTest(script=script):
                self.reject(script, "prefix must be absolute")


if __name__ == "__main__":
    unittest.main()

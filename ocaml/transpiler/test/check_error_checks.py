#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
# SPDX-License-Identifier: Apache-2.0
"""Checks the parameter errors of error_checks_tb.sv against one set of SystemVerilog files.

usage: check_error_checks.py <dut_dir> <error_checks_tb.sv> <work_dir> [--lib FILE]...

Every top of the testbench elaborates one parameter set with iverilog. A bad top must fail
elaboration with its $error message, printed from a file of dut_dir, and with no other error.
The only other error it may print is a side effect listed for it in TOPS. A good top must
elaborate and run without any error.
"""

import argparse
import os
import re
import subprocess
import sys

# (top, expected $error message or None for a good top, side-effect errors it may also print)
TOPS = [
    ("tb_etpu_good", None, ()),
    ("tb_etpu_bad", "ACC_W must be 8 to 32", ()),
    ("tb_etpu_wide", "ACC_W must be 8 to 32", ()),
    ("tb_pe_cache_good", None, ()),
    ("tb_pe_cache_bad", "pe_cache LINES must be a power of two from 1 to 64", ()),
    ("tb_pe_cache_wide", "pe_cache LINES must be a power of two from 1 to 64",
         ("part select req_addr[6:7] is out of order.",
               "part select pend_addr_q[6:7] is out of order.",)),
    ("tb_pe_cache_zero", "pe_cache LINES must be a power of two from 1 to 64",
     ("Dimension size must be greater than zero.",)),
    ("tb_br_cache_bad", "br_cache LINES must be a power of two from 1 to 64", ()),
    ("tb_hier_good", None, ()),
    ("tb_hier_bad", "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES", ()),
    ("tb_hier_bad_order", "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES", ()),
    ("tb_top_bad", "protocol_emulator SLICES must be at least 2: OUT reads bits 7:0",
         ("Index nib_opc[1] is out of range.",)),
]

# iverilog prints an $error as "ERROR: file:line: message" and an ordinary error as
# "file:line: error: message".
ERROR_RE = re.compile(r"^ERROR: (.+):(\d+): (.*)$")
ORDINARY_RE = re.compile(r": error: (.*)$")


def problem_lines(text):
    return [line for line in text.splitlines() if ERROR_RE.match(line) or ORDINARY_RE.search(line)]


def check_bad(message, side_effects, dut_files, returncode, text):
    expected = []
    unexpected = []
    ordinary = []
    for line in text.splitlines():
        match = ERROR_RE.match(line)
        if match:
            if os.path.basename(match.group(1)) in dut_files and match.group(3) == message:
                expected.append(line)
            else:
                unexpected.append(line)
            continue
        match = ORDINARY_RE.search(line)
        if match and match.group(1) not in side_effects:
            ordinary.append(line)
    if ordinary:
        return "ordinary compiler error: " + ordinary[0]
    if unexpected:
        return "unexpected $error: " + unexpected[0]
    if not expected:
        return "expected message not printed, elaboration exit %d" % returncode
    if returncode == 0:
        return "message printed but elaboration exited 0"
    return None


def check_top(top, message, side_effects, dut_files, srcs, work):
    binary = os.path.join(work, top + ".vvp")
    comp = subprocess.run(["iverilog", "-g2012", "-s", top, "-o", binary] + srcs,
                          capture_output=True, text=True, check=False, timeout=30)
    text = comp.stdout + comp.stderr
    if message is not None:
        reason = check_bad(message, side_effects, dut_files, comp.returncode, text)
        return reason is None, reason or message
    if comp.returncode != 0 or problem_lines(text):
        first = problem_lines(text) or ["elaboration exit %d" % comp.returncode]
        return False, "elaboration failed: " + first[0]
    run = subprocess.run(["vvp", "-n", binary], capture_output=True, text=True,
                             check=False, timeout=30)
    if run.returncode != 0 or problem_lines(run.stdout + run.stderr):
        return False, "runtime error, exit %d" % run.returncode
    return True, "silent"


def main():
    if sys.argv[1:] == ["--self-test"]:
        message = "pe_cache_hier needs L1_LINES < L2_LINES < L3_LINES"
        diagnostic = "ERROR: pe_cache_hier.sv:1: " + message + "\n"
        ordinary = "pe_cache_hier.sv:2: error: unknown module\n"
        for text in (ordinary, diagnostic + ordinary):
            reason = check_bad(message, (), {"pe_cache_hier.sv"}, 1, text)
            if reason is None or not reason.startswith("ordinary compiler error:"):
                raise RuntimeError("checker accepted an ordinary compiler failure")
        print("PASS: ordinary compiler failures rejected")
        return 0

    parser = argparse.ArgumentParser(description="Check SystemVerilog parameter errors")
    parser.add_argument("dut_dir")
    parser.add_argument("tb")
    parser.add_argument("work_dir")
    parser.add_argument("--lib", action="append", default=[])
    args = parser.parse_args()

    dut_dir = os.path.abspath(args.dut_dir)
    tb = os.path.abspath(args.tb)
    work = os.path.abspath(args.work_dir)
    if not os.path.isfile(os.path.join(dut_dir, "pe_pkg.sv")):
        print("no pe_pkg.sv in %s" % dut_dir)
        return 2
    os.makedirs(work, exist_ok=True)

    names = sorted(n for n in os.listdir(dut_dir) if n.endswith(".sv") and n != "pe_pkg.sv")
    dut_files = set(names) | {"pe_pkg.sv"}
    srcs = ([os.path.join(dut_dir, "pe_pkg.sv")] + [os.path.join(dut_dir, n) for n in names]
            + [os.path.abspath(lib) for lib in args.lib] + [tb])

    with open(tb) as handle:
        tb_tops = re.findall(r"^module (\w+)", handle.read(), re.M)
    listed = [top for top, _, _ in TOPS]
    failures = ["no expectation for %s" % top for top in tb_tops if top not in listed]
    failures += ["%s is listed but not in %s" % (top, tb) for top in listed if top not in tb_tops]
    for failure in failures:
        print("FAIL " + failure)

    for top, message, side_effects in TOPS:
        if top not in tb_tops:
            continue
        ok, detail = check_top(top, message, side_effects, dut_files, srcs, work)
        if ok:
            print("ok   %s: %s" % (top, detail))
        else:
            print("FAIL %s: %s" % (top, detail))
            failures.append(top)

    if failures:
        print("FAIL: %d problem(s) in %d tops" % (len(failures), len(TOPS)))
        return 1
    print("PASS: %d tops" % len(TOPS))
    return 0


if __name__ == "__main__":
    sys.exit(main())

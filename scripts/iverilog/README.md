# Pinned Icarus input-variable backport

`install.sh` is the single source-build recipe used by the root Dockerfile and
`.github/workflows/test.yaml`. It installs the compiler, runtime, backends, VPI
modules and headers together. It never installs packages or changes a host PATH.
Follow [the coding rules](../../coding_rules/README.md).

## Install and check

On Debian/Ubuntu, prerequisites are `ca-certificates git build-essential bison
flex gperf libreadline-dev zlib1g-dev libbz2-dev`. A C compiler is also required
by the installed-tool VPI check. No optional legacy PLI-1 library is enabled.

From the repository root, choose an absolute prefix and a **new** work directory
whose parent already exists:

```sh
sh scripts/iverilog/install.sh /absolute/prefix /absolute/new-work-directory
sh scripts/iverilog/check.sh /absolute/prefix /absolute/new-check-directory
python3 -B -m unittest discover -s scripts/iverilog/tests -p 'test_*.py' -v
```

The installer refuses to replace existing Icarus executables or reuse a work
directory. Failures retain their source/build/logs. The installer runs `check.sh`
after `make install`, so a failed check leaves the tools in the prefix: remove that
prefix before installing again. Builds use `make -j1` and `GIT=none`, preserving
the explicit version rather than a `git describe` suffix.
Use the installed prefix's `bin` ahead of other Icarus installations when running
production gates. Keep the complete installation, not just the driver binaries.
LibreLane's Nix tools must remain after Debian-linked tools for cocotb/libpython.

## Provenance and trust

The canonical pins are in `pins.sh`:

- Repository: <https://github.com/steveicarus/iverilog.git>.
- Base: `dfeee909ed9f20b4870dd93423156c0170c0e1ff`, release `v13_0`.
- Upstream fix: `708c77e540732adcef08506aee97e9005902c7bf`, Lars-Peter Clausen,
  **elab: Fix input variable ports connected to nets**, resolves upstream #1730.
- Explicit version: `v13_0+input-var-708c77e54073` (not unmodified 13.0).
- Reviewed two-file `v13_0-input-var.patch` SHA-256:
  `4acc6acd1536d7ebf6128ba902d5eb5a5ee27ec1f5da932fec621e151e550a93`.

The patch adds only `&& (prts[0]->type() != NetNet::REG)` to the input-to-inout
coercion predicate in `elaborate.cc`, plus the explicit label in `release_tag.h`.
`br_gh1730.v` is retained unchanged from upstream regression commit
`2e3dbb9443f024aefdc46f7bfb79cfa691bdf547`, also by Lars-Peter Clausen.
The other two conformance fixtures were written for this repository.

The checksum is checked before fetching. The exact base is fetched without tags,
checked out detached, and verified against HEAD before applying the patch. Git
hashes identify content, not authenticated authorship: the retained release tag
is unsigned and a Signed-off-by is not a signature. There is no binary download,
mutable release fallback, unpinned HEAD update, or claimed upstream signing key.
Debian/Ubuntu packages and base images remain separate inputs; this is an exact
source recipe, not a claim of bit-identical builds across environments.

## Checks and limits

`check.sh` exercises the installed compiler/runtime pair and runtime closure,
the unchanged upstream regression, 40 four-state/signed/two-state/NBA checks,
genuine outward net coercion, and a freshly compiled/loaded VPI module. Unexpected
compiler diagnostics fail. The net-coercion fixture must emit exactly its one
expected warning; this is a positive warning test, not a warning waiver. The
upstream regression prints FAILED with exit zero, so simulation stdout is checked
exactly. Rejection tests exercise the public scripts using fake tools below them.

These small checks are not the full upstream suites, transpiler suites, cocotb
production regressions or `cargo xtask test-veryl-checks`. The investigation also
recorded an existing invalid-input-write diagnostic gap and unsupported optional
PLI-1 tests; neither is treated as a passing negative test here.

## Third-party licenses and corresponding source

The compiler source, including the upstream change to `elaborate.cc`, is
GPL-2.0-or-later; preserve its existing copyright/license notices and the upstream
author attribution above. `COPYING` is the upstream GPLv2 text. The unchanged
upstream regression comes from `ivtest`, which also carries GPLv2 license text;
it is not relicensed under this repository's Apache-2.0 license. The `.license`
files next to `v13_0-input-var.patch` and `tests/fixtures/br_gh1730.v` record
this. The other fixtures and the integration code are Apache-2.0.
Icarus additionally contains differently licensed components, including the
LGPLv2.1 text under `tgt-vvp/COPYING.lesser`; retain all per-file notices.

Every installation includes `share/doc/iverilog/COPYING`, `COPYING.lesser`,
`provenance.txt`, this document, and `corresponding-source.tar.gz`. The archive
contains the complete patched preferred-form source (with original notices),
plus this recipe, reviewed patch and checks. Redistribute that archive with any
binary/package/container distribution rather than stripping it or relying only
on an upstream URL. The build working directory is retained separately as well.

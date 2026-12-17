# Development toolchain for protocol_emulator. Usage is in README.md (Development environment).
#
# Only classic instructions are used (no BuildKit-only --mount or heredocs), so the same file
# builds with docker, podman and buildah. On SELinux hosts (Fedora, RHEL) add :Z to the -v volume.
# Each stage is cached on its own: a change to the Rust or OCaml layers does not rebuild SystemC
# or libstdc++_libbacktrace.a.

ARG SYSTEMC_VERSION=3.0.3
ARG OCAML_VERSION=5.3.0
ARG RUST_VERSION=1.100.0
ARG LIBRELANE_VERSION=3.1.0.dev8
ARG TEST_PYTHON_VERSION=3.11.14
ARG TT_SUPPORT_TOOLS_COMMIT=53ac72e47ea11d042505263ca35e0a7683d12a86
ARG TT_PDK_VERSION=e73adb4045731ddec21634146d536380057f6a26
ARG USER_UID=1000
ARG USER_GID=1000
# Spade lives on Codeberg. Both revisions are commit hashes, so a moved tag cannot change the build.
ARG SPADE_REV=423b451b3ed90cd004b6ebd9aae045109c62087b
ARG SWIM_REV=e47c7138c38b1f36055f337452564bbf91fa5349
ARG VERYL_VERSION=0.23.0
ARG SCCACHE_VERSION=0.21.0

# ---------------------------------------------------------------------------
# Stage 1: pinned LibreLane runtime and its EDA tools
# ---------------------------------------------------------------------------
FROM ghcr.io/librelane/librelane:${LIBRELANE_VERSION} AS librelane

FROM ghcr.io/astral-sh/uv:0.10.10 AS uv

# ---------------------------------------------------------------------------
# Stage 2: build SystemC from the Accellera source tarball
# ---------------------------------------------------------------------------
FROM docker.io/library/debian:trixie-slim AS systemc-build
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG SYSTEMC_VERSION

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl build-essential cmake \
 && rm -rf /var/lib/apt/lists/*

RUN curl -fsSL "https://github.com/accellera-official/systemc/archive/refs/tags/${SYSTEMC_VERSION}.tar.gz" \
      | tar -xz -C /tmp \
 && cmake -S "/tmp/systemc-${SYSTEMC_VERSION}" -B /tmp/systemc-build \
      -DCMAKE_CXX_STANDARD=23 \
      -DCMAKE_INSTALL_PREFIX=/opt/systemc \
 && cmake --build /tmp/systemc-build --parallel \
 && cmake --install /tmp/systemc-build

# ---------------------------------------------------------------------------
# Stage 3: build libstdc++_libbacktrace.a from the gcc-14 source that Debian ships
# ---------------------------------------------------------------------------
FROM docker.io/library/debian:trixie-slim AS libbacktrace-build
SHELL ["/bin/bash", "-o", "pipefail", "-c"]

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      gcc-14 g++-14 binutils libc6-dev gcc-14-source rustc xz-utils \
 && rm -rf /var/lib/apt/lists/*

COPY crates/xtask/bootstrap/backtrace.rs /tmp/xtask/bootstrap/
COPY crates/xtask/src/backtrace_archive.rs /tmp/xtask/src/
RUN rustc --edition=2021 /tmp/xtask/bootstrap/backtrace.rs -o /tmp/build-backtrace \
 && tar -xJf /usr/src/gcc-14/gcc-14.2.0-dfsg.tar.xz -C /tmp \
 && CC=gcc-14 CXX=g++-14 /tmp/build-backtrace /tmp/gcc-14.2.0 /opt/libbacktrace \
 && rm -rf /tmp/gcc-14.2.0 /tmp/build-backtrace

# ---------------------------------------------------------------------------
# Stage 4: system packages and the user
# ---------------------------------------------------------------------------
FROM docker.io/library/debian:trixie-slim AS base
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG USER_UID
ARG USER_GID

# No Debian verilator: its 5.032 came first on PATH and shadowed LibreLane's pinned 5.054.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git \
      build-essential cmake pkg-config zlib1g-dev libffi-dev libgmp-dev \
      autoconf bison flex gperf libreadline-dev libbz2-dev help2man perl \
      yosys \
      dash zsh shellcheck shfmt \
      g++ clang clang-format clang-tidy \
      opam \
      musl-tools hyperfine \
      python3 python3-dev libssl-dev \
 && rm -rf /var/lib/apt/lists/*

# The user's UID/GID must match the host so bind-mounted files stay writable.
RUN groupadd --gid "${USER_GID}" dev \
 && useradd --uid "${USER_UID}" --gid "${USER_GID}" --create-home --shell /bin/bash dev \
 && mkdir /work \
 && chown dev:dev /work

COPY --from=systemc-build /opt/systemc /opt/systemc
RUN echo /opt/systemc/lib > /etc/ld.so.conf.d/systemc.conf && ldconfig
ENV SYSTEMC_HOME=/opt/systemc

# ---------------------------------------------------------------------------
# Icarus Verilog: the same exact-release backport recipe as CI. It builds in its own
# stage so neither the recipe nor the build tree invalidates or enlarges the dev stage.
# The prefix is baked into the tools, so the dev stage copies it to the same path.
# ---------------------------------------------------------------------------
FROM base AS iverilog-build
COPY scripts/iverilog /opt/iverilog-recipe
RUN sh /opt/iverilog-recipe/install.sh /opt/iverilog /opt/iverilog-build

# ---------------------------------------------------------------------------
# Stage 5: development image
# ---------------------------------------------------------------------------
FROM base AS dev
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG OCAML_VERSION
ARG RUST_VERSION
ARG SPADE_REV
ARG SWIM_REV
ARG VERYL_VERSION
ARG SCCACHE_VERSION
ARG LIBRELANE_VERSION
ARG TEST_PYTHON_VERSION
ARG TT_SUPPORT_TOOLS_COMMIT
ARG TT_PDK_VERSION

ENV TT_SUPPORT_TOOLS_COMMIT=${TT_SUPPORT_TOOLS_COMMIT} \
    TT_PDK_VERSION=${TT_PDK_VERSION} \
    TT_LIBRELANE_VERSION=${LIBRELANE_VERSION} \
    TT_TEST_PYTHON_VERSION=${TEST_PYTHON_VERSION}

USER dev
WORKDIR /home/dev

# Rust toolchain via rustup. The musl target builds static binaries linked against
# musl libc instead of glibc.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}" \
 && /home/dev/.cargo/bin/rustup component add rustfmt clippy llvm-tools-preview \
 && /home/dev/.cargo/bin/rustup target add x86_64-unknown-linux-musl x86_64-unknown-linux-gnu

# Coverage driver for `cargo xtask coverage` (version matches the host)
RUN /home/dev/.cargo/bin/cargo install --locked --version 0.9.1 cargo-llvm-cov

# Veryl HDL. The Veryl version of the design is written in it.
RUN /home/dev/.cargo/bin/cargo install --locked --version "${VERYL_VERSION}" veryl

# Spade build tool (swim) and the Spade compiler it drives. The crates.io package named swim is an
# unrelated web framework, so both come from Codeberg.
RUN /home/dev/.cargo/bin/cargo install --locked --git https://codeberg.org/spade-lang/swim --rev "${SWIM_REV}" swim
RUN /home/dev/.cargo/bin/cargo install --locked --git https://codeberg.org/spade-lang/spade --rev "${SPADE_REV}" spade-lang

# OCaml switch (separate layers so the slow compiler build is cached)
RUN opam init --bare --yes --disable-sandboxing --no-setup \
 && opam switch create default "ocaml-base-compiler.${OCAML_VERSION}" --yes

# Hardcaml and friends
RUN opam install --yes dune hardcaml ppx_hardcaml hardcaml_waveterm ppx_expect

# Branch coverage for the OCaml model (`scripts/coverage_ocaml.sh`)
RUN opam install --yes bisect_ppx

# Verilator's Makefiles use OBJCACHE for C++ compilation. The Rust build script selects sccache
# when available and falls back to direct compilation on runners without it.
RUN /home/dev/.cargo/bin/cargo install --locked --version "${SCCACHE_VERSION}" sccache

ENV PATH=/home/dev/.venv/bin:/home/dev/.cargo/bin:/home/dev/.opam/default/bin:$PATH

USER root
# tt-support-tools imports CairoSVG even when it only hardens. The Docker CLI lets LibreLane
# launch its pinned tool container through a host-mounted Docker socket.
RUN apt-get update \
 && apt-get install -y --no-install-recommends libcairo2 docker-cli \
 && rm -rf /var/lib/apt/lists/*

# /usr/local/lib is on the default linker search path of both g++ and clang++, so the
# archive needs no -L flag in the SystemC build.
COPY --from=libbacktrace-build /opt/libbacktrace/libstdc++_libbacktrace.a /usr/local/lib/

# The pinned LibreLane image provides the verified tool versions and their runtime closure.
# Its PATH is loaded by the entrypoint so LibreLane can find all EDA tools in this Debian image.
# The PATH is checked in because a RUN in this image fails under podman: its /etc/group has
# a line longer than Go's bufio.Scanner token limit. scripts/librelane-path matches the pinned
# image's PATH, so update it together with LIBRELANE_VERSION.
COPY --from=librelane /nix/store /nix/store
COPY scripts/librelane-path /opt/librelane/path
COPY --from=uv /uv /uvx /usr/local/bin/
COPY scripts/dev-container-entrypoint.sh /usr/local/bin/dev-container-entrypoint
# Its share/doc/iverilog holds the GPL texts and the corresponding source.
COPY --from=iverilog-build /opt/iverilog /opt/iverilog
ENV PATH=/opt/iverilog/bin:$PATH
USER dev

# cocotb and pytest for test/, at the versions pinned in test/requirements.txt, and the
# Python linters and type checker for the same files, pinned in test/requirements-dev.txt
COPY test/requirements.txt test/requirements-dev.txt /tmp/
RUN uv python install "${TEST_PYTHON_VERSION}" \
 && uv venv --python "${TEST_PYTHON_VERSION}" /home/dev/.venv \
 && uv pip install --python /home/dev/.venv/bin/python \
      --requirements /tmp/requirements.txt --requirements /tmp/requirements-dev.txt

# OCaml build output goes under the Cargo target directory, so `cargo clean` removes it too.
ENV DUNE_BUILD_DIR=/work/target/dune/ocaml

WORKDIR /work
ENTRYPOINT ["/usr/local/bin/dev-container-entrypoint"]
CMD ["bash"]

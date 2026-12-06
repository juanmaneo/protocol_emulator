# Development toolchain for protocol_emulator. Usage is in README.md (Development environment).
#
# Only classic instructions are used (no BuildKit-only --mount or heredocs), so the same file
# builds with docker, podman and buildah. On SELinux hosts (Fedora, RHEL) add :Z to the -v volume.
# Each stage is cached on its own: a change to the Rust or OCaml layers does not rebuild SystemC
# or libstdc++_libbacktrace.a.

ARG SYSTEMC_VERSION=3.0.3
ARG OCAML_VERSION=5.3.0
ARG RUST_VERSION=1.100.0
ARG LIBRELANE_VERSION=3.1.0.dev4
ARG USER_UID=1000
ARG USER_GID=1000
# Spade lives on Codeberg. Both revisions are commit hashes, so a moved tag cannot change the build.
ARG SPADE_REV=423b451b3ed90cd004b6ebd9aae045109c62087b
ARG SWIM_REV=e47c7138c38b1f36055f337452564bbf91fa5349
ARG VERYL_VERSION=0.23.0

# ---------------------------------------------------------------------------
# Stage 1: pinned LibreLane runtime and its EDA tools
# ---------------------------------------------------------------------------
FROM ghcr.io/librelane/librelane:${LIBRELANE_VERSION} AS librelane
RUN printf '%s\n' "$PATH" > /tmp/librelane-path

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
      gcc-14 g++-14 binutils libc6-dev gcc-14-source xz-utils \
 && rm -rf /var/lib/apt/lists/*

COPY scripts/build_libstdcxx_backtrace.sh /tmp/
RUN tar -xJf /usr/src/gcc-14/gcc-14.2.0-dfsg.tar.xz -C /tmp \
 && CC=gcc-14 CXX=g++-14 /tmp/build_libstdcxx_backtrace.sh /tmp/gcc-14.2.0 /opt/libbacktrace \
 && rm -rf /tmp/gcc-14.2.0

# ---------------------------------------------------------------------------
# Stage 4: system packages and the user
# ---------------------------------------------------------------------------
FROM docker.io/library/debian:trixie-slim AS base
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG USER_UID
ARG USER_GID

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git \
      build-essential cmake pkg-config zlib1g-dev libffi-dev libgmp-dev \
      verilator iverilog yosys \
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
# Stage 5: development image
# ---------------------------------------------------------------------------
FROM base AS dev
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG OCAML_VERSION
ARG RUST_VERSION
ARG SPADE_REV
ARG SWIM_REV
ARG VERYL_VERSION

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

ENV PATH=/home/dev/.venv/bin:/home/dev/.cargo/bin:/home/dev/.opam/default/bin:$PATH

USER root
# /usr/local/lib is on the default linker search path of both g++ and clang++, so the
# archive needs no -L flag in the SystemC build.
COPY --from=libbacktrace-build /opt/libbacktrace/libstdc++_libbacktrace.a /usr/local/lib/

# The pinned LibreLane image provides the verified tool versions and their runtime closure.
# Its PATH is loaded by the entrypoint so LibreLane can find all EDA tools in this Debian image.
COPY --from=librelane /nix/store /nix/store
COPY --from=librelane /tmp/librelane-path /opt/librelane/path
COPY --from=uv /uv /uvx /usr/local/bin/
COPY scripts/dev-container-entrypoint.sh /usr/local/bin/dev-container-entrypoint
USER dev

# cocotb and pytest for test/, at the versions pinned in test/requirements.txt, and the
# Python linters and type checker for the same files, pinned in test/requirements-dev.txt
COPY test/requirements.txt test/requirements-dev.txt /tmp/
RUN uv venv --python /usr/bin/python3 /home/dev/.venv \
 && uv pip install --python /home/dev/.venv/bin/python \
      --requirements /tmp/requirements.txt --requirements /tmp/requirements-dev.txt

# OCaml build output goes under the Cargo target directory, so `cargo clean` removes it too.
ENV DUNE_BUILD_DIR=/work/target/ocaml

WORKDIR /work
ENTRYPOINT ["/usr/local/bin/dev-container-entrypoint"]
CMD ["bash"]

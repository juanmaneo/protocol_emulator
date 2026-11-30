# Development toolchain for protocol_emulator. Usage is in README.md (Development environment).
#
# Only classic instructions are used (no BuildKit-only --mount or heredocs), so the same file
# builds with docker, podman and buildah. On SELinux hosts (Fedora, RHEL) add :Z to the -v volume.
# Each stage is cached on its own: a change to the Rust or OCaml layers does not rebuild SystemC,
# libstdc++_libbacktrace.a, Alliance or Coriolis.

ARG SYSTEMC_VERSION=3.0.3
ARG OCAML_VERSION=5.3.0
ARG RUST_VERSION=1.100.0
ARG ALLIANCE_VERSION=v5.1.1
ARG CORIOLIS_VERSION=v2.5.4
ARG USER_UID=1000
ARG USER_GID=1000

# ---------------------------------------------------------------------------
# Stage 1: build SystemC from the Accellera source tarball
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
# Stage 2: build libstdc++_libbacktrace.a from the gcc-14 source that Debian ships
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
# Stage 3: system packages and the user, shared by the EDA build and the development image
# ---------------------------------------------------------------------------
FROM docker.io/library/debian:trixie-slim AS base
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG USER_UID
ARG USER_GID

# The Alliance and Coriolis packages are the ones .github/workflows/regression.yml in lip6/coriolis
# installs on its runner. autoconf, automake, libtool, bison and flex are for Alliance's autostuff.
# libbz2-dev is for Coriolis. python3-setuptools is for ccb.py, which imports distutils, and
# Python 3.13 no longer ships it.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git \
      build-essential cmake pkg-config m4 libgmp-dev zlib1g-dev \
      verilator iverilog yosys \
      g++ clang clang-format clang-tidy \
      opam \
      python3 python3-venv \
      musl-tools hyperfine \
      autoconf automake autotools-dev libtool bison flex \
      libboost-all-dev rapidjson-dev libbz2-dev libeigen3-dev liblemon-dev \
      qtbase5-dev qtbase5-dev-tools libqt5svg5-dev libqwt-qt5-dev \
      libffi-dev libmotif-dev libxpm-dev libxt-dev tcl-dev \
      python-dev-is-python3 python3-doit python3-setuptools \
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
# Stage 4: build Alliance and Coriolis from their latest GitHub release tags
# ---------------------------------------------------------------------------
FROM base AS eda-build
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG ALLIANCE_VERSION
ARG CORIOLIS_VERSION

# Upstream expects <root>/coriolis-2.x/src/{coriolis,alliance} and installs under
# <root>/coriolis-2.x/Linux.x86_64/Release.Shared/install, so the paths below follow that layout.
# GCC 10 and later default to -fno-common. Alliance's elp.c has a tentative definition of
# elpyylineno that the flex-generated elp_l.c also defines, so the link needs -fcommon.
# GCC 14 makes several old C diagnostics errors by default. Alliance 5.1.1 is older C whose
# flex and yacc output relies on them, so they stay warnings for this upstream build only.
# druc/src/Makefile.am assigns CFLAGS itself and ignores the environment, so the flags also go
# in CPPFLAGS, which no Makefile.am assigns. The upstream sources are not edited.
# druc calls delphfig, which is defined in libMph, but links only libMpu, and libMpu depends on
# libMph. ld does not add that transitive dependency to the link unless asked, so the link fails
# with "DSO missing from command line". --copy-dt-needed-entries asks for it, and LDFLAGS reaches
# every link because no Makefile.am assigns it.
# nero/src/Makefile.am assigns CXXFLAGS too. GCC 14 defaults to C++17, which rejects the dynamic
# exception specifications in its headers, so CXX selects gnu++14 for the C++ compiles only.
# CPPFLAGS would also reach the C compiles, where -std=gnu++14 is not valid.
# nero still fails to link. Its TMatrix<char> members are defined in MDRGrid.cpp and never
# explicitly instantiated, and modern ld does not find the implicit instantiations older compilers
# emitted. Fixing that means editing upstream, which is not allowed. MAKEFLAGS=-k builds the rest,
# and the check after the installer fails the build if any target other than nero fails. The
# Coriolis build files do not reference nero outside deprecated/.
ENV LEGACY_C_FLAGS="-fcommon \
    -Wno-error=implicit-int -Wno-error=implicit-function-declaration \
    -Wno-error=int-conversion -Wno-error=incompatible-pointer-types \
    -Wno-error=return-mismatch -Wno-error=declaration-missing-parameter-type"

RUN git clone --depth 1 --branch "${CORIOLIS_VERSION}" --recurse-submodules --shallow-submodules \
      https://github.com/lip6/coriolis.git /opt/coriolis-2.x/src/coriolis \
 && git clone --depth 1 --branch "${ALLIANCE_VERSION}" \
      https://github.com/lip6/alliance.git /opt/coriolis-2.x/src/alliance \
 && { CXX="g++ -std=gnu++14" CFLAGS="-g -O2 ${LEGACY_C_FLAGS}" CPPFLAGS="${LEGACY_C_FLAGS}" \
      LDFLAGS="-Wl,--copy-dt-needed-entries" MAKEFLAGS=-k \
      /opt/coriolis-2.x/src/coriolis/bootstrap/allianceInstaller.sh --github-runner=/opt \
      > /tmp/alliance-install.log 2>&1 || true; } \
 && test -x /opt/coriolis-2.x/Linux.x86_64/Release.Shared/install/bin/druc \
 && failed="$(sed -n 's/.*\[Makefile:[0-9]*: \([^]]*\)\] Error.*/\1/p' /tmp/alliance-install.log \
      | sed '/^install-recursive$/d' | sort -u)" \
 && { test -z "${failed}" || test "${failed}" = nero; } \
 && rm /tmp/alliance-install.log

# Documentation is skipped: it would pull in Doxygen and Pelican, and TeX for Alliance.
# coloquinte/src/place_detailed/tetris_legalizer.cpp uses std::clamp without including <algorithm>,
# which GCC 14 no longer pulls in through other headers. -include adds it to every C++ compile of
# this build, and CMake reads CXXFLAGS from the environment on its first configure.
RUN CXXFLAGS="-include algorithm" \
    /opt/coriolis-2.x/src/coriolis/bootstrap/ccb.py --root=/opt/coriolis-2.x \
      --project=coriolis --make="-j$(nproc) install"

# ---------------------------------------------------------------------------
# Stage 5: development image
# ---------------------------------------------------------------------------
FROM base AS dev
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
ARG OCAML_VERSION
ARG RUST_VERSION

USER dev
WORKDIR /home/dev

# Rust toolchain via rustup. The musl target builds static binaries linked against
# musl libc instead of glibc.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}" \
 && /home/dev/.cargo/bin/rustup component add rustfmt clippy llvm-tools-preview \
 && /home/dev/.cargo/bin/rustup target add x86_64-unknown-linux-musl

# Coverage driver for `cargo xtask coverage` (version matches the host)
RUN /home/dev/.cargo/bin/cargo install --locked --version 0.9.1 cargo-llvm-cov

# OCaml switch (separate layers so the slow compiler build is cached)
RUN opam init --bare --yes --disable-sandboxing --no-setup \
 && opam switch create default "ocaml-base-compiler.${OCAML_VERSION}" --yes

# Hardcaml and friends
RUN opam install --yes dune hardcaml ppx_hardcaml hardcaml_waveterm ppx_expect

# Branch coverage for the OCaml model (`scripts/coverage_ocaml.sh`)
RUN opam install --yes bisect_ppx

ENV PATH=/home/dev/.cargo/bin:/home/dev/.opam/default/bin:$PATH

ENV ALLIANCE_TOP=/opt/coriolis-2.x/Linux.x86_64/Release.Shared/install
ENV CORIOLIS_TOP=${ALLIANCE_TOP}

USER root
# /usr/local/lib is on the default linker search path of both g++ and clang++, so the
# archive needs no -L flag in the SystemC build.
COPY --from=libbacktrace-build /opt/libbacktrace/libstdc++_libbacktrace.a /usr/local/lib/
COPY --from=eda-build /opt/coriolis-2.x/Linux.x86_64/Release.Shared/install \
                      /opt/coriolis-2.x/Linux.x86_64/Release.Shared/install

# Alliance keeps its libraries in lib and Coriolis keeps most of its in lib64. cgt does not start
# without lib64 (it needs libisobar), so both go on the loader path.
RUN printf '%s\n' "${ALLIANCE_TOP}/lib" "${ALLIANCE_TOP}/lib64" > /etc/ld.so.conf.d/alliance.conf \
 && ldconfig
USER dev

ENV PATH=${ALLIANCE_TOP}/bin:${PATH}
ENV PYTHONPATH=${CORIOLIS_TOP}/lib64/python3/dist-packages

# OCaml build output goes under the Cargo target directory, so `cargo clean` removes it too.
ENV DUNE_BUILD_DIR=/work/target/ocaml

WORKDIR /work
CMD ["bash"]

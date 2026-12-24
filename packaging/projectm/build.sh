#!/usr/bin/env bash
# Builds projectM (the optional visualizer library, LGPL-2.1, never linked
# into STEPcraft) from a pinned commit, unmodified.
#
# Usage: packaging/projectm/build.sh linux|windows|source <out-dir>
#   linux    out-dir gets libprojectM-4.so (built for this machine)
#   windows  out-dir gets projectM-4.dll (mingw-w64 cross build)
#   source   out-dir gets projectm-<version>-src.tar.gz, the source we ship
#            beside every release (the LGPL's source offer); needs only git
# The builds also get the licence and README-projectM.txt, and need git, cmake,
# ninja and scripts/ci-deps.sh [windows]. Works in $PM_WORK (default: a temp
# folder).
#
# Why a development commit and not a release: 4.2 isn't out yet, but it draws
# the MilkDrop presets with less than half the GPU time of 4.1.8 and frees the
# memory 4.1.8 leaks on every preset (decided with Lee, Dec 2026). Move to the
# 4.2.0 tag when it is released; when COMMIT changes, measure the presets again
# (assets/visualizer/README.md) and bump COST_TABLE in
# crates/stepcraft/src/visualizer/quality.rs.
set -euo pipefail

COMMIT=666e06826a44817cf593e86b6a18e9b66394a566
VERSION=4.2.0-dev-${COMMIT:0:8}

platform=${1:?linux, windows or source}
mkdir -p "${2:?output folder}"
out=$(cd "$2" && pwd)
work=${PM_WORK:-$(mktemp -d)}
mkdir -p "$work"
cd "$work"

git init -q pm-src
git -C pm-src fetch -q --depth 1 https://github.com/projectM-visualizer/projectm.git "$COMMIT"
git -C pm-src -c advice.detachedHead=false checkout -q FETCH_HEAD
git -C pm-src submodule update --init --recursive --depth 1

if [[ "$platform" == source ]]; then
  tar -czf "$out/projectm-$VERSION-src.tar.gz" --exclude=.git \
    --transform "s,^pm-src,projectm-$VERSION," pm-src
  ls -l "$out"
  exit 0
fi

args=(-G Ninja -S pm-src -B pm-build -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=ON -DENABLE_PLAYLIST=OFF -DENABLE_SDL_UI=OFF -DBUILD_TESTING=OFF
  -DCMAKE_INSTALL_PREFIX="$work/pm-install")

case "$platform" in
  linux)
    file=libprojectM-4.so
    # Our own libstdc++ inside, with none of it visible outside: Mesa's
    # drivers load the system's libstdc++ into the game, and the two mixed
    # crash projectM as it starts.
    cmake "${args[@]}" -DCMAKE_CXX_FLAGS=-fno-gnu-unique \
      "-DCMAKE_SHARED_LINKER_FLAGS=-static-libgcc -static-libstdc++ -Wl,--exclude-libs,ALL"
    ninja -C pm-build install
    cp -L pm-install/lib*/libprojectM-4.so "$out/$file"
    strip --strip-unneeded "$out/$file"
    ;;
  windows)
    file=projectM-4.dll
    host=x86_64-w64-mingw32
    cat > toolchain.cmake <<EOF
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER $host-gcc)
set(CMAKE_CXX_COMPILER $host-g++)
set(CMAKE_RC_COMPILER $host-windres)
set(CMAKE_FIND_ROOT_PATH /usr/$host)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
EOF
    # Static runtimes: the DLL needs only Windows' own libraries.
    cmake "${args[@]}" -DCMAKE_TOOLCHAIN_FILE="$work/toolchain.cmake" \
      "-DCMAKE_SHARED_LINKER_FLAGS=-static-libgcc -static-libstdc++ -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic"
    ninja -C pm-build install
    "$host-strip" -o "$out/$file" pm-install/bin/libprojectM-4.dll
    ;;
  *)
    echo "unknown platform: $platform" >&2
    exit 1
    ;;
esac

cp pm-src/LICENSE.txt "$out/LICENSE-projectM.txt"
cat > "$out/README-projectM.txt" <<EOF
$file: projectM $VERSION (LGPL-2.1, LICENSE-projectM.txt), an unmodified
development version of projectM 4.2, built from
https://github.com/projectM-visualizer/projectm commit
$COMMIT by packaging/projectm/build.sh in
https://github.com/leecyrille/STEPcraft. STEPcraft loads it at run time and
never links it; replace it with your own projectM 4 build (same file name) if
you like. Source: the commit above, or projectm-$VERSION-src.tar.gz
beside this STEPcraft release on GitHub.
EOF
ls -l "$out"

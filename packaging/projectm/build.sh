#!/usr/bin/env bash
# Builds projectM (the optional visualizer library, LGPL-2.1, never linked
# into STEPcraft) from its release tag plus leaks.patch.
#
# Usage: packaging/projectm/build.sh linux|windows <out-dir>
#   linux    out-dir gets libprojectM-4.so (built for this machine)
#   windows  out-dir gets projectM-4.dll and glew32.dll (mingw-w64 cross build)
# Both get the licences and README-projectM.txt. Needs git, cmake, ninja and
# scripts/ci-deps.sh [windows]. Builds in $PM_WORK (default: a temp folder).
set -euo pipefail

TAG=v4.1.8
GLEW=2.2.0
GLEW_SHA256=d4fc82893cfb00109578d0a1a2337fb8ca335b3ceccf97b97e5cc7f08e4353e1

platform=${1:?linux or windows}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${2:?output folder}"
out=$(cd "$2" && pwd)
work=${PM_WORK:-$(mktemp -d)}
mkdir -p "$work"
cd "$work"

git clone --depth 1 --branch "$TAG" --recurse-submodules --shallow-submodules \
  https://github.com/projectM-visualizer/projectm.git pm-src
commit=$(git -C pm-src rev-parse HEAD)
git -C pm-src apply "$here/leaks.patch"

args=(-G Ninja -S pm-src -B pm-build -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=ON -DENABLE_PLAYLIST=OFF -DENABLE_SDL_UI=OFF -DBUILD_TESTING=OFF
  -DCMAKE_INSTALL_PREFIX="$work/pm-install")

case "$platform" in
  linux)
    file=libprojectM-4.so
    cmake "${args[@]}" "-DCMAKE_SHARED_LINKER_FLAGS=-static-libgcc -static-libstdc++"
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
set(CMAKE_FIND_ROOT_PATH /usr/$host $work/glew-install)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
EOF
    # projectM reaches OpenGL through GLEW on Windows.
    curl -fsSL -o glew.tgz \
      "https://github.com/nigels-com/glew/releases/download/glew-$GLEW/glew-$GLEW.tgz"
    echo "$GLEW_SHA256  glew.tgz" | sha256sum -c -
    tar xzf glew.tgz
    cmake -G Ninja -S "glew-$GLEW/build/cmake" -B glew-build \
      -DCMAKE_TOOLCHAIN_FILE="$work/toolchain.cmake" -DCMAKE_BUILD_TYPE=Release \
      -DBUILD_UTILS=OFF -DBUILD_SHARED_LIBS=ON -DCMAKE_INSTALL_PREFIX="$work/glew-install"
    ninja -C glew-build install
    # Static runtimes: the DLL needs only Windows' own libraries and GLEW.
    cmake "${args[@]}" -DCMAKE_TOOLCHAIN_FILE="$work/toolchain.cmake" \
      -DCMAKE_PREFIX_PATH="$work/glew-install" \
      "-DCMAKE_SHARED_LINKER_FLAGS=-static-libgcc -static-libstdc++ -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic"
    ninja -C pm-build install
    "$host-strip" -o "$out/$file" pm-install/bin/libprojectM-4.dll
    "$host-strip" -o "$out/glew32.dll" glew-install/bin/glew32.dll
    cp "glew-$GLEW/LICENSE.txt" "$out/LICENSE-GLEW.txt"
    ;;
  *)
    echo "unknown platform: $platform" >&2
    exit 1
    ;;
esac

cp pm-src/LICENSE.txt "$out/LICENSE-projectM.txt"
{
  cat <<EOF
$file: projectM ${TAG#v} (LGPL-2.1, LICENSE-projectM.txt) with the memory leak
fixes at the end of this file, built from
https://github.com/projectM-visualizer/projectm tag $TAG (commit
$commit) by packaging/projectm/build.sh in
https://github.com/leecyrille/STEPcraft. STEPcraft loads it at run time and
never links it; replace it with your own projectM 4 build (same file name) if
you like. Source: the tag above, or projectm-4.1.8-src.tar.gz on the
STEPcraft v0.1.0 release, plus this patch:

EOF
  cat "$here/leaks.patch"
} > "$out/README-projectM.txt"
ls -l "$out"

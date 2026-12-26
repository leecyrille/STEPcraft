#!/usr/bin/env bash
# System packages for building StepStream on Ubuntu / Debian (CI and release
# builds): cmake and the headers SDL3 and cpal need. `windows` adds the
# mingw-w64 cross compiler for x86_64-pc-windows-gnu.
set -euo pipefail
sudo apt-get update -q
sudo apt-get install -y -q --no-install-recommends \
  build-essential cmake ninja-build pkg-config zip \
  libasound2-dev libpulse-dev libudev-dev libdbus-1-dev \
  libx11-dev libxext-dev libxrandr-dev libxcursor-dev libxfixes-dev libxi-dev \
  libxss-dev libxtst-dev libxkbcommon-dev libwayland-dev wayland-protocols libdecor-0-dev \
  libegl1-mesa-dev libgl1-mesa-dev libgles2-mesa-dev libdrm-dev libgbm-dev
if [[ "${1:-}" == windows ]]; then
  sudo apt-get install -y -q --no-install-recommends gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64
fi

#!/bin/bash
# Builds arc.exe on Linux. Needs Rust with the x86_64-pc-windows-gnu library and gcc-mingw-w64-x86-64.
set -e
cd "$(dirname "$0")/.."
export ARC_BUILD="$(git rev-parse --short HEAD 2>/dev/null || echo none), $(date +%Y-%m-%d)"
cargo build --release --target x86_64-pc-windows-gnu

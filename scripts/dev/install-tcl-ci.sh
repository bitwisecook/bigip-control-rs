#!/usr/bin/env bash
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set -euo pipefail

tools="$RUNNER_TEMP/tcl-tools"
mkdir -p "$tools/tcl" "$tools/tcllib" "$tools/bin"

extract() {
    local url=$1 checksum=$2 dest=$3
    curl --fail --silent --show-error --location "$url" -o "$dest/source.tar.gz"
    printf '%s  %s\n' "$checksum" "$dest/source.tar.gz" | shasum -a 256 -c
    tar -xzf "$dest/source.tar.gz" -C "$dest" --strip-components=1
}

extract https://codeload.github.com/tcltk/tcl/tar.gz/refs/tags/core-9-0-5 \
    be06029d79cdf16fda38ec36f4a35e80a5348558be6d4f5c5ae94f8e029c97a9 "$tools/tcl"
extract https://codeload.github.com/tcltk/tcllib/tar.gz/2a63bf212cc6423efb7a39958596ae2a2333c266 \
    afedb976f5dd0a96fdfab6f028ad617b4d30d3ab1876280e3dea502825a09d37 "$tools/tcllib"
(
    cd "$tools/tcl/unix"
    ./configure --prefix="$tools" --disable-shared
    make -j 4
    make install
)
echo "$tools/bin" >> "$GITHUB_PATH"
echo "TCLLIBPATH=$tools/tcllib/modules" >> "$GITHUB_ENV"

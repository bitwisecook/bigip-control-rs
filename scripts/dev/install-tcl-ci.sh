#!/usr/bin/env bash
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set -euo pipefail

tools="$RUNNER_TEMP/tcl-tools"
mkdir -p "$tools/tcllib"

extract() {
    local url=$1 checksum=$2 dest=$3
    curl --fail --silent --show-error --location "$url" -o "$dest/source.tar.gz"
    printf '%s  %s\n' "$checksum" "$dest/source.tar.gz" | shasum -a 256 -c
    tar -xzf "$dest/source.tar.gz" -C "$dest" --strip-components=1
}

build_tcl() {
    local tag=$1 abi=$2 checksum=$3
    local source="$tools/source-$abi" prefix="$tools/$abi"
    mkdir -p "$source" "$prefix"
    extract "https://codeload.github.com/tcltk/tcl/tar.gz/refs/tags/core-$tag" "$checksum" "$source"
    (
        cd "$source/unix"
        ./configure --prefix="$prefix" --disable-shared
        make -j 4
        make install
    )
    echo "$prefix/bin" >> "$GITHUB_PATH"
    echo "BIGIP_TCL${abi}_CONFIG=$prefix/lib/tclConfig.sh" >> "$GITHUB_ENV"
}

build_tcl 8-6-18 86 b4461184488d1bbd218f78c1f96f19c08d02d790b29d6051543c5a4632b74335
if [[ "${1:-}" == "--test-91" ]]; then
    build_tcl 9-1-0 91 78953cd1405d1c845f40cc4f282cf124842f583a8a3b7232c52541bbb78101ad
fi
build_tcl 9-0-5 90 be06029d79cdf16fda38ec36f4a35e80a5348558be6d4f5c5ae94f8e029c97a9

extract https://codeload.github.com/tcltk/tcllib/tar.gz/2a63bf212cc6423efb7a39958596ae2a2333c266 \
    afedb976f5dd0a96fdfab6f028ad617b4d30d3ab1876280e3dea502825a09d37 "$tools/tcllib"
echo "TCLLIBPATH=$tools/tcllib/modules" >> "$GITHUB_ENV"

#!/usr/bin/env bash
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set -euo pipefail

if (( $# != 0 )); then
    echo "Edit bigip-conf-rs.rev to change the pinned dependency." >&2
    exit 2
fi

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
destination="$root/../bigip-conf-rs"
upstream=https://github.com/bitwisecook/bigip-conf-rs.git
revision=$(<"$root/bigip-conf-rs.rev")
if [[ ! "$revision" =~ ^[0-9a-f]{64}$ ]]; then
    echo "Expected a full bigip-conf-rs SHA-256 commit ID in bigip-conf-rs.rev" >&2
    exit 1
fi

if [[ -e "$destination" || -L "$destination" ]]; then
    if [[ -L "$destination" || ! -d "$destination/.git" ]] ||
        [[ "$(git -C "$destination" remote get-url origin)" != "$upstream" ]]; then
        echo "Move the existing path before fetching bigip-conf-rs: $destination" >&2
        exit 1
    fi
    changes=$(git -C "$destination" status --porcelain)
    if [[ -n "$changes" ]]; then
        echo "Preserve your changes in $destination before switching to the pinned revision" >&2
        exit 1
    fi
    if [[ "$(git -C "$destination" rev-parse HEAD)" != "$revision" ]]; then
        if ! git -C "$destination" cat-file -e "$revision^{commit}" 2>/dev/null; then
            git -C "$destination" fetch --quiet origin "$revision"
        fi
        git -C "$destination" -c advice.detachedHead=false checkout --quiet --detach "$revision"
    fi
else
    mkdir -p "$(dirname "$destination")"
    scratch=$(mktemp -d "$root/../bigip-conf-rs.XXXXXX")
    trap 'rm -rf "$scratch"' EXIT
    git clone --quiet --no-checkout "$upstream" "$scratch"
    git -C "$scratch" -c advice.detachedHead=false checkout --quiet --detach "$revision"
    mv "$scratch" "$destination"
fi

bash "$destination/scripts/dev/sync-bigip-conf-tree-rs.sh"

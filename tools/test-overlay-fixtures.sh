#!/usr/bin/env bash
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Runs the tests that need a capability that no device has qualified, with each
# overlay of fixtures/overlays. Give the names of the modes to run fewer.

set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

# The overlay changes the compiled catalogue, so these builds have a folder of their own.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}/overlays"

run() {
    local mode=$1 name
    local -a settings=("BIGIP_PRIVATE_CATALOGUE=$root/fixtures/overlays/$mode")
    shift
    for name in "$@"; do
        settings+=("BIGIP_${name}_FIXTURE_CAPABILITY=1")
    done
    echo "== $mode"
    env "${settings[@]}" cargo test --locked --no-fail-fast \
        -p bigip-control --test traffic --test onboarding \
        -p bigip-execution --test slice
}

if (( $# == 0 )); then
    set -- sync-only hold full as3
fi
for mode in "$@"; do
    case $mode in
        sync-only) run "$mode" CONFIG_SYNC ;;
        hold) run "$mode" CONFIG_SYNC DEFERRED_SWITCH DEFERRED_INVERSE ;;
        full) run "$mode" CONFIG_SYNC DEFERRED_SWITCH DEFERRED_INVERSE INDEPENDENT_INVERSE DO ;;
        as3)
            BIGIP_PRIVATE_CATALOGUE="$root/fixtures/overlays/as3" \
                cargo test --locked -p bigip-control --features document-types \
                --test as3_workload -- --ignored
            ;;
        *)
            echo "Unknown mode $mode: use sync-only, hold, full or as3" >&2
            exit 2
            ;;
    esac
done

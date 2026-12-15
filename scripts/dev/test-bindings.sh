#!/usr/bin/env bash
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
export PATH="${CARGO_TARGET_DIR:-$root/target}/debug:$PATH"

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

examples="$root/wrapper/examples"
python3 "$examples/prepare.py" "$scratch"
requests=("$scratch"/*.json)
if (( $# == 0 )); then
    set -- c cpp go java js ts tcl ruby
fi

for request in "${requests[@]}"; do
    bigip-control-bridge binding < "$request"
done > "$scratch/reference.jsonl"

for language in "$@"; do
    case "$language" in
        c|cpp)
            cc -std=c11 -Wall -Wextra -Werror -c wrapper/c/bigip.c -o "$scratch/bigip.o"
            if [[ "$language" == c ]]; then
                compiler=(cc -std=c11)
                extension=c
                expected='2001:db8::1 domain=0 port=0 folder=/Common/apps'
            else
                compiler=(c++ -std=c++17)
                extension=cpp
                expected='IPv6, 16 bytes domain=0 port=0 folder=/Common/apps'
            fi
            compiler+=(-Wall -Wextra -Werror)
            "${compiler[@]}" "$examples/${language}_layers.$extension" "$scratch/bigip.o" -o "$scratch/client"
            library="${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a"
            "${compiler[@]}" "wrapper/$language/endpoint_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/endpoint-test"
            "$scratch/endpoint-test"
            "${compiler[@]}" -Iwrapper "$examples/${language}_endpoint.$extension" "$library" -lpthread -ldl -lm -o "$scratch/endpoint-example"
            [[ $("$scratch/endpoint-example") == "$expected" ]]
            "${compiler[@]}" -Iwrapper "$examples/${language}_archive.$extension" "$library" -lpthread -ldl -lm -o "$scratch/archive-example"
            python3 scripts/dev/test_archive_fixture.py -- "$scratch/archive-example" >&2
            "$scratch/client" "${requests[@]}"
            ;;
        go)
            (cd wrapper/go && BIGIP_TEST_BRIDGE="$(command -v bigip-control-bridge)" go test ./... >&2)
            (cd "$examples/go" && go run . "${requests[@]}")
            ;;
        java)
            library="${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a"
            python3 scripts/dev/java_wrapper.py "$scratch/java" "$scratch/jni" "$library"
            javac --release 17 -encoding UTF-8 -cp "$scratch/java" -d "$scratch/java" \
                wrapper/java/test/EstateTest.java wrapper/java/test/RolloutTest.java wrapper/java/test/EndpointTest.java wrapper/java/test/ArchiveTest.java wrapper/java/test/TmshTest.java wrapper/java/test/RestTest.java wrapper/java/test/RestCatalogueFixture.java wrapper/java/test/RestCatalogueHttps.java \
                "$examples/BigipLayers.java" "$examples/BigipEndpoint.java" "$examples/BigipArchive.java" "$examples/BigipTmsh.java" "$examples/BigipRest.java" "$examples/BigipRestTarget.java" "$examples/BigipRuleTiming.java" "$examples/BigipSampleTiming.java" "$examples/BigipSampleConnections.java" "$examples/BigipPoolMembers.java" "$examples/BigipMonitorTiming.java" "$examples/BigipVirtualConfiguration.java" "$examples/BigipInspectRest.java" "$examples/BigipRollout.java" "$examples/BigipEstate.java" "$examples/BigipEstateReaders.java"
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" EndpointTest
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipEndpoint > "$scratch/endpoint.log"
            grep -Fxq 'Route domain 0' "$scratch/endpoint.log"
            python3 scripts/dev/test_archive_fixture.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" ArchiveTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                RolloutTest docs/design/f5/examples/checkout-two-site-release.json
            python3 scripts/dev/test_native_rollout.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipRollout >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                EstateTest docs/design/f5/examples/checkout-rehearsal.json
            python3 scripts/dev/test_native_estate.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipEstate >&2
            python3 scripts/dev/test_estate_readers.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipEstateReaders >&2
            python3 scripts/dev/test_rest_fixture.py --native -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" RestTest /Tenant/Apps/checkout >&2
            python3 scripts/dev/test_rest_manual.py --language Java -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipInspectRest >&2
            python3 scripts/dev/test_rest_target.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipRestTarget >&2
            python3 scripts/dev/test_rest_catalogue.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" RestCatalogueFixture >&2
            report=()
            if [[ -n ${BIGIP_REST_HTTPS_REPORT:-} ]]; then
                report=(--out "$BIGIP_REST_HTTPS_REPORT")
            fi
            python3 scripts/dev/test_rest_catalogue_https.py "${report[@]}" -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" RestCatalogueHttps >&2
            python3 scripts/dev/test_rule_timing.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipRuleTiming >&2
            python3 scripts/dev/test_timing_sample.py --check-codes -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipSampleTiming >&2
            python3 scripts/dev/test_connection_sample.py --check-codes -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipSampleConnections >&2
            python3 scripts/dev/test_rest_pool_members.py --configuration -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipPoolMembers >&2
            python3 scripts/dev/test_rest_monitor_timing.py --full-width -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipMonitorTiming >&2
            python3 scripts/dev/test_rest_virtual_configuration.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipVirtualConfiguration >&2
            python3 scripts/dev/test_tmsh_https.py --check-topology-lines -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" TmshTest /Tenant/App/checkout >&2
            python3 scripts/dev/test_tmsh_https.py --virtual-configuration -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipVirtualConfiguration /Tenant/App/checkout --tmsh >&2
            if [[ -n ${BIGIP_TMSH_FIXTURE:-} ]]; then
                python3 scripts/dev/test_tmsh_fixture.py --check-topology-lines "$BIGIP_TMSH_FIXTURE" -- \
                    java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                    -cp "$scratch/java" TmshTest /Tenant/App/checkout >&2
            fi
            java -cp "$scratch/java" BigipLayers "${requests[@]}"
            ;;
        js) node "$examples/node_layers.mjs" "${requests[@]}" ;;
        ts) node "$examples/typescript_layers.mts" "${requests[@]}" ;;
        tcl)
            shell=$(python3 scripts/dev/package-wrappers.py --tcl-shell)
            BIGIP_TCL_PACKAGE_DIR="${BIGIP_TCL_PACKAGE_DIR:-$root/dist/tcl}" "$shell" "$examples/tcl_layers.tcl" "${requests[@]}"
            ;;
        ruby) ruby "$examples/ruby_layers.rb" "${requests[@]}" ;;
        python) python3 "$examples/python_layers.py" "${requests[@]}" ;;
        *) printf 'Unknown test language: %s\n' "$language" >&2; exit 2 ;;
    esac > "$scratch/$language.jsonl"

    python3 - "$language" "$scratch/reference.jsonl" "$scratch/$language.jsonl" <<'PY'
import json
from pathlib import Path
import sys

language, reference_path, actual_path = sys.argv[1:]
reference, actual = (
    [json.loads(line) for line in Path(path).read_text().splitlines()]
    for path in (reference_path, actual_path)
)
assert len(reference) == 6 and all("result" in reply for reply in reference[:5])
assert reference[5]["error"]["code"] == "invalid_request"
assert len(actual) == len(reference), f"{language} returned {len(actual)} envelopes"
for index, (observed, expected) in enumerate(zip(actual, reference, strict=True), start=1):
    assert observed == expected, f"{language} differs on request {index}"
print(f"{language}: {len(actual)} matching management operation responses")
PY
done

#!/usr/bin/env bash
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
export PATH="${CARGO_TARGET_DIR:-$root/target}/debug:$PATH"

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

python3 bindings/tests/prepare.py "$scratch"
requests=("$scratch"/*.json)
if (( $# == 0 )); then
    set -- c cpp go java kotlin js ts tcl ruby
fi

cargo run --quiet --locked -p bigip-control-protocol --example requests -- "${requests[@]}" > "$scratch/reference.jsonl"

# The native archive that can refuse to register a callback, made once. It needs GNU objcopy.
refused() {
    [[ $(uname) == Linux ]] || return 0
    if [[ ! -e "$scratch/refuse" ]]; then
        python3 bindings/tests/refusing_library.py "${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a" "$scratch/refuse"
        ln -s libbigip_control_c.a "$scratch/refuse/libbigip-control.a"
    fi
    "refused_$1" "$scratch/refuse/libbigip_control_c.a" "$scratch/refused-$1" >&2
}

released() { python3 bindings/tests/test_refused_registration.py -- "$@"; }

refused_cpp() {
    c++ -std=c++17 -Wall -Wextra -Werror -Ibindings bindings/cpp/tests/adaptor/refused_test.cpp "$1" -lpthread -ldl -lm -o "$2"
    released "$2"
}

refused_go() {
    (cd bindings/go && CGO_LDFLAGS="-L$(dirname "$1")" go test -c -o "$2" ./adaptor/native)
    released "$2" -test.run ARefusedRegistration
}

refused_java() {
    python3 tools/java_binding.py "$2" "$2-jni" "$1"
    javac --release 21 -encoding UTF-8 -cp "$2" -d "$2" bindings/java/test/adaptor/RefusedTest.java
    released java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$2-jni" -cp "$2" RefusedTest
}

refused_js() {
    mkdir "$2"
    cp -R bindings/js/{package.json,dist,test} "$2"
    python3 tools/node_binding.py "$1" "$2/native"
    released node --expose-gc "$2/test/adaptor/refused.fixture.mjs"
}

refused_ruby() {
    cp -R bindings/ruby/lib "$2"
    python3 tools/ruby_binding.py "$1" "$2/bigip/native"
    released ruby -w "-I$2" bindings/ruby/test/adaptor/refused_fixture.rb
}

refused_swift() {
    local -x BIGIP_CONTROL_LIB_DIR
    BIGIP_CONTROL_LIB_DIR=$(dirname "$1")
    swift build --build-tests --package-path bindings/swift --scratch-path "$2"
    released swift test --skip-build --package-path bindings/swift --scratch-path "$2" --filter aRefusedRegistration
}

for language in "$@"; do
    case "$language" in
        c|cpp)
            cc -std=c11 -Wall -Wextra -Werror -c bindings/c/bigip.c -o "$scratch/bigip.o"
            if [[ "$language" == c ]]; then
                compiler=(cc -std=c11)
                extension=c
                expected='2001:db8::1 domain=0 port=0 folder=/Common/apps'
            else
                compiler=(c++ -std=c++17)
                extension=cpp
                expected='IPv6, 16 bytes domain=0 port=0 folder=/Common/apps'
            fi
            compiler+=(-Wall -Wextra -Werror -Ibindings)
            library="${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a"
            native_links=(-lpthread -ldl -lm)
            if [[ $(uname) == Darwin ]]; then
                native_links+=(-framework Security -framework CoreFoundation -framework SystemConfiguration)
            fi
            "${compiler[@]}" "bindings/$language/examples/layers.$extension" "$scratch/bigip.o" \
                "$library" "${native_links[@]}" -o "$scratch/client"
            "${compiler[@]}" "bindings/$language/tests/model/endpoint_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/endpoint-test"
            "$scratch/endpoint-test"
            if [[ "$language" == c ]]; then
                "${compiler[@]}" bindings/c/tests/protocol_test.c "$scratch/bigip.o" \
                    "$library" "${native_links[@]}" -o "$scratch/protocol-test"
                "$scratch/protocol-test"
                "${compiler[@]}" bindings/c/tests/model/declared_view_test.c "$library" -lpthread -ldl -lm -o "$scratch/declared-view-test"
                "$scratch/declared-view-test"
                "${compiler[@]}" bindings/c/tests/adaptor/adaptor_test.c "$library" -lpthread -ldl -lm -o "$scratch/adaptor-test"
            else
                "${compiler[@]}" bindings/cpp/tests/adaptor/adaptor_test.cpp "$library" -lpthread -ldl -lm -o "$scratch/adaptor-test"
                "${compiler[@]}" bindings/cpp/tests/adaptor/report_test.cpp "$library" -lpthread -ldl -lm -o "$scratch/report-test"
                mkdir "$scratch/report-journals"
                "$scratch/report-test" fixtures/onboarding "$scratch/report-journals"
            fi
            "$scratch/adaptor-test" >&2
            "${compiler[@]}" "bindings/$language/tests/adaptor/cache_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/cache-test"
            "$scratch/cache-test" >&2
            "${compiler[@]}" "bindings/$language/tests/adaptor/as3_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/as3-test"
            "$scratch/as3-test" fixtures/as3-deployment >&2
            "${compiler[@]}" "bindings/$language/examples/adaptor/as3_tenant.$extension" "$library" -lpthread -ldl -lm -o "$scratch/as3-tenant"
            "${compiler[@]}" "bindings/$language/tests/errors/errors_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/errors-test"
            python3 bindings/tests/test_errors.py "$language" -- "$scratch/errors-test" >&2
            "${compiler[@]}" "bindings/$language/tests/driver/error_matrix.$extension" "$library" -lpthread -ldl -lm -o "$scratch/error-matrix"
            python3 bindings/tests/test_error_matrix.py "$language" -- "$scratch/error-matrix" >&2
            "${compiler[@]}" "bindings/$language/tests/model/kinds_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/kinds-test"
            "$scratch/kinds-test" >&2
            "${compiler[@]}" "bindings/$language/tests/model/links_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/links-test"
            "$scratch/links-test" fixtures/tls-path/backup.ucs >&2
            "${compiler[@]}" "bindings/$language/tests/model/lists_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/lists-test"
            "$scratch/lists-test" fixtures/lists.scf >&2
            "${compiler[@]}" "bindings/$language/tests/model/blocks_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/blocks-test"
            "$scratch/blocks-test" fixtures/blocks.scf >&2
            "${compiler[@]}" "bindings/$language/tests/model/documents_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/documents-test"
            "$scratch/documents-test" >&2
            "${compiler[@]}" "bindings/$language/examples/document/as3_service.$extension" "$library" -lpthread -ldl -lm -o "$scratch/as3-service"
            "$scratch/as3-service" fixtures/documents/as3.json | grep -Fxq '  certificate /shop/web/certificate, with its key'
            "${compiler[@]}" "bindings/$language/tests/model/variables_test.$extension" "$library" -lpthread -ldl -lm -o "$scratch/variables-test"
            "$scratch/variables-test" fixtures/variables/backup.ucs >&2
            "${compiler[@]}" "bindings/$language/examples/adaptor/certificate_path.$extension" "$library" -lpthread -ldl -lm -o "$scratch/certificate-path"
            "$scratch/certificate-path" fixtures/tls-path/backup.ucs /Shop/checkout | grep -Fxq 'the pair matches'
            "${compiler[@]}" "bindings/$language/examples/adaptor/https_listener.$extension" "$library" -lpthread -ldl -lm -o "$scratch/https-listener"
            "$scratch/https-listener" | diff fixtures/https-listener.txt - >&2
            "${compiler[@]}" "bindings/$language/examples/model/endpoint.$extension" "$library" -lpthread -ldl -lm -o "$scratch/endpoint-example"
            [[ $("$scratch/endpoint-example") == "$expected" ]]
            "${compiler[@]}" "bindings/$language/examples/adaptor/archive.$extension" "$library" -lpthread -ldl -lm -o "$scratch/archive-example"
            python3 bindings/tests/test_archive_fixture.py -- "$scratch/archive-example" >&2
            "$scratch/client" "${requests[@]}"
            ;;
        go)
            ln -sf "${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a" "$scratch/libbigip-control.a"
            (cd bindings/go && CGO_LDFLAGS="-L$scratch" go test ./... >&2)
            (cd bindings/go && CGO_LDFLAGS="-L$scratch" go build -o "$scratch/error-matrix" ./internal/test/errormatrix >&2)
            python3 bindings/tests/test_error_matrix.py go -- "$scratch/error-matrix" >&2
            (cd bindings/go/examples && go run ./document/as3-service "$root/fixtures/documents/as3.json" | grep -Fxq '  certificate /shop/web/certificate, with its key')
            (cd bindings/go/examples && go run ./adaptor/https-listener) | diff fixtures/https-listener.txt - >&2
            (cd bindings/go/examples && go run . "${requests[@]}")
            ;;
        java)
            library="${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a"
            python3 tools/java_binding.py "$scratch/java" "$scratch/jni" "$library"
            javac --release 21 -encoding UTF-8 -cp "$scratch/java" -d "$scratch/java" \
                bindings/java/test/estate/EstateTest.java bindings/java/test/orchestrator/RolloutTest.java bindings/java/test/model/EndpointTest.java bindings/java/test/adaptor/ArchiveTest.java bindings/java/test/driver/TmshTest.java bindings/java/test/driver/RestTest.java bindings/java/test/driver/RestCatalogueFixture.java bindings/java/test/driver/RestCatalogueHttps.java bindings/java/test/driver/DeclaredTest.java bindings/java/test/secret/SecretsTest.java bindings/java/test/transport/DriverTest.java bindings/java/test/driver/TmshChangeTest.java bindings/java/test/errors/ErrorsTest.java \
                bindings/java/examples/BigipLayers.java bindings/java/examples/BigipConnect.java bindings/java/examples/model/BigipEndpoint.java bindings/java/examples/adaptor/BigipArchive.java bindings/java/examples/adaptor/BigipCertificatePath.java bindings/java/examples/adaptor/BigipHttpsListener.java bindings/java/examples/adaptor/BigipAs3Tenant.java bindings/java/examples/driver/BigipTmsh.java bindings/java/examples/driver/BigipRest.java bindings/java/examples/driver/BigipRestTarget.java bindings/java/examples/profile/BigipRuleTiming.java bindings/java/examples/profile/BigipSampleTiming.java bindings/java/examples/profile/BigipSampleConnections.java bindings/java/examples/driver/BigipDeclared.java bindings/java/examples/secret/BigipSecrets.java bindings/java/examples/secret/BigipWriteSecret.java bindings/java/examples/driver/BigipTmshChange.java bindings/java/examples/transport/BigipDriver.java bindings/java/examples/adaptor/BigipPoolMembers.java bindings/java/examples/adaptor/BigipMonitorTiming.java bindings/java/examples/adaptor/BigipVirtualConfiguration.java bindings/java/examples/driver/BigipInspectRest.java bindings/java/examples/orchestrator/BigipRollout.java bindings/java/examples/estate/BigipEstate.java bindings/java/examples/estate/BigipEstateReaders.java
            javac --release 21 -encoding UTF-8 -cp "$scratch/java" -d "$scratch/java" bindings/java/test/adaptor/AdaptorTest.java bindings/java/test/adaptor/CacheTest.java bindings/java/test/adaptor/As3Test.java bindings/java/test/adaptor/EncryptedUcsTest.java \
                bindings/java/test/document/DocumentsTest.java bindings/java/examples/document/BigipAs3Service.java \
                bindings/java/test/model/KindsTest.java bindings/java/test/model/LinksTest.java bindings/java/test/model/ListsTest.java bindings/java/test/model/BlocksTest.java bindings/java/test/model/VariablesTest.java bindings/java/test/driver/ErrorMatrix.java
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                AdaptorTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                BigipHttpsListener | diff fixtures/https-listener.txt - >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                CacheTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                EncryptedUcsTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                KindsTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                As3Test fixtures/as3-deployment >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                LinksTest fixtures/tls-path/backup.ucs >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                ListsTest fixtures/lists.scf >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                BlocksTest fixtures/blocks.scf >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                VariablesTest fixtures/variables/backup.ucs >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                DocumentsTest fixtures >&2
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                BigipAs3Service fixtures/documents/as3.json | grep -Fxq '  certificate /shop/web/certificate, with its key'
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                BigipCertificatePath fixtures/tls-path/backup.ucs /Shop/checkout | grep -Fxq 'the pair matches'
            python3 bindings/tests/test_abi_version.py bindings/java/src io/github/bitwisecook/bigip/NativeLibrary.java -- \
                bash -c 'javac --release 21 -d classes io/github/bitwisecook/bigip/NativeLibrary.java && java \
                    --enable-native-access=ALL-UNNAMED -Djava.library.path="$0" -cp "classes:$1" BigipEndpoint' \
                "$scratch/jni" "$scratch/java" >&2
            python3 bindings/tests/test_errors.py java -- java -Xcheck:jni -ea -cp "$scratch/java" ErrorsTest >&2
            python3 bindings/tests/test_error_matrix.py java -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" ErrorMatrix >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" EndpointTest
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipEndpoint > "$scratch/endpoint.log"
            grep -Fxq 'Route domain 0' "$scratch/endpoint.log"
            python3 bindings/tests/test_archive_fixture.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" ArchiveTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                RolloutTest fixtures/estate/checkout-two-site-release.json
            python3 bindings/tests/test_native_rollout.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipRollout >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                EstateTest fixtures/estate/checkout-rehearsal.json
            python3 bindings/tests/test_native_estate.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipEstate >&2
            python3 bindings/tests/test_estate_readers.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipEstateReaders >&2
            python3 bindings/tests/test_rest_fixture.py --native -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" RestTest /Tenant/Apps/checkout >&2
            python3 bindings/tests/test_rest_manual.py --language Java -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipInspectRest >&2
            python3 bindings/tests/test_private_ca.py --typed -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipInspectRest >&2
            python3 bindings/tests/test_rest_target.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipRestTarget >&2
            python3 bindings/tests/test_rest_catalogue.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" RestCatalogueFixture >&2
            report=()
            if [[ -n ${BIGIP_REST_HTTPS_REPORT:-} ]]; then
                report=(--out "$BIGIP_REST_HTTPS_REPORT")
            fi
            python3 bindings/tests/test_rest_catalogue_https.py "${report[@]}" -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" RestCatalogueHttps >&2
            python3 bindings/tests/test_rule_timing.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipRuleTiming >&2
            python3 bindings/tests/test_timing_sample.py --taxonomy-codes -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipSampleTiming >&2
            python3 bindings/tests/test_connection_sample.py --taxonomy-codes -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipSampleConnections >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                DeclaredTest >&2
            python3 bindings/tests/test_declared.py --taxonomy-codes -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipDeclared >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                SecretsTest fixtures/estate/checkout-rehearsal.json >&2
            python3 bindings/tests/test_secrets.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipSecrets >&2
            python3 bindings/tests/test_write_secret.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipWriteSecret >&2
            python3 bindings/tests/test_tmsh_change.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" TmshChangeTest >&2
            python3 bindings/tests/test_tmsh_change.py --example -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipTmshChange >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" \
                DriverTest >&2
            python3 bindings/tests/test_driver.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipDriver >&2
            python3 bindings/tests/test_rest_pool_members.py --configuration -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipPoolMembers >&2
            python3 bindings/tests/test_rest_monitor_timing.py --full-width -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipMonitorTiming >&2
            python3 bindings/tests/test_rest_virtual_configuration.py -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipVirtualConfiguration >&2
            python3 bindings/tests/test_tmsh_https.py --check-topology-lines -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" TmshTest /Tenant/App/checkout >&2
            python3 bindings/tests/test_tmsh_https.py --virtual-configuration -- java --enable-native-access=ALL-UNNAMED \
                -Xcheck:jni -ea -Djava.library.path="$scratch/jni" -cp "$scratch/java" BigipVirtualConfiguration /Tenant/App/checkout --tmsh >&2
            if [[ -n ${BIGIP_TMSH_FIXTURE:-} ]]; then
                python3 bindings/tests/test_tmsh_fixture.py --check-topology-lines "$BIGIP_TMSH_FIXTURE" -- \
                    java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                    -cp "$scratch/java" TmshTest /Tenant/App/checkout >&2
            fi
            javac --release 21 -encoding UTF-8 -cp "$scratch/java" -d "$scratch/java" \
                bindings/java/test/client/ClientTest.java
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java" ClientTest >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java" BigipLayers "${requests[@]}"
            ;;
        js)
            python3 tools/node_binding.py "${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a" >&2
            BIGIP_NATIVE_REQUIRED=1 node --test \
                bindings/js/test/adaptor/*.test.mjs >&2
            python3 bindings/tests/test_node_providers.py "${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a" >&2
            node --test bindings/js/test/{browser.test.mjs,model/kinds.test.mjs} >&2
            python3 bindings/tests/test_abi_version.py bindings/js dist/adaptor/native.mjs -- node --input-type=module --eval \
                'import { FixtureDevice } from "bigip-control";
                try { FixtureDevice.withPool("/Common/web", []); } catch (error) { throw `${error.code}: ${error}`; }' >&2
            python3 bindings/tests/test_errors.py js -- node bindings/js/test/adaptor/errors.fixture.mjs >&2
            for entry in async sync; do
                python3 bindings/tests/test_error_matrix.py "js $entry" -- node bindings/js/test/adaptor/error-matrix.fixture.mjs "$entry" >&2
            done
            node bindings/js/examples/adaptor/https_listener.mjs | diff fixtures/https-listener.txt - >&2
            node bindings/js/examples/layers.mjs "${requests[@]}"
            ;;
        ts)
            python3 tools/node_binding.py "${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a" >&2
            node bindings/js/test/adaptor/adaptor.types.mts >&2
            node bindings/js/test/model/kinds.types.mts >&2
            node bindings/js/examples/adaptor/https_listener.mts | diff fixtures/https-listener.txt - >&2
            node bindings/js/examples/layers.mts "${requests[@]}"
            ;;
        tcl)
            shell=$(python3 tools/package-bindings.py --tcl-shell)
            python3 bindings/tests/test_abi_version.py "${BIGIP_TCL_PACKAGE_DIR:-$root/dist/tcl}" pkgIndex.tcl -- \
                "$shell" "$root/bindings/tcl/tests/errors/load.tcl" >&2
            BIGIP_TCL_PACKAGE_DIR="${BIGIP_TCL_PACKAGE_DIR:-$root/dist/tcl}" python3 bindings/tests/test_errors.py tcl -- \
                "$shell" bindings/tcl/tests/errors/test-errors.tcl >&2
            BIGIP_TCL_PACKAGE_DIR="${BIGIP_TCL_PACKAGE_DIR:-$root/dist/tcl}" python3 bindings/tests/test_error_matrix.py tcl -- \
                "$shell" bindings/tcl/tests/driver/test-error-matrix.tcl >&2
            BIGIP_TCL_PACKAGE_DIR="${BIGIP_TCL_PACKAGE_DIR:-$root/dist/tcl}" "$shell" bindings/tcl/examples/adaptor/https_listener.tcl |
                diff fixtures/https-listener.txt - >&2
            BIGIP_TCL_PACKAGE_DIR="${BIGIP_TCL_PACKAGE_DIR:-$root/dist/tcl}" "$shell" bindings/tcl/examples/layers.tcl "${requests[@]}"
            ;;
        ruby)
            python3 tools/ruby_binding.py "${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a" >&2
            for test in view drivers cache transaction secret wait run claim as3 onboarding; do
                ruby -w -Ibindings/ruby/lib "bindings/ruby/test/adaptor/${test}_test.rb" >&2
            done
            for test in kinds certificate_path lists blocks variables; do
                ruby -w -Ibindings/ruby/lib "bindings/ruby/test/model/${test}_test.rb" >&2
            done
            ruby -w -Ibindings/ruby/lib bindings/ruby/test/document/documents_test.rb >&2
            ruby -w -Ibindings/ruby/lib bindings/ruby/examples/document/as3_service.rb fixtures/documents/as3.json |
                grep -Fxq '  certificate /shop/web/certificate, with its key'
            ruby -w -Ibindings/ruby/lib bindings/ruby/examples/adaptor/certificate_path.rb \
                fixtures/tls-path/backup.ucs /Shop/checkout >&2
            python3 bindings/tests/test_abi_version.py bindings/ruby lib/bigip/adaptor/native.rb -- \
                ruby -Ilib -e 'require "bigip"; BigIP::FixtureDevice.with_pool("/Common/web", [])' >&2
            python3 bindings/tests/test_errors.py ruby -- ruby -w -Ibindings/ruby/lib bindings/ruby/test/adaptor/errors_fixture.rb >&2
            python3 bindings/tests/test_error_matrix.py ruby -- ruby -w -Ibindings/ruby/lib bindings/ruby/test/driver/error_matrix.rb >&2
            ruby -w -Ibindings/ruby/lib bindings/ruby/examples/adaptor/https_listener.rb | diff fixtures/https-listener.txt - >&2
            ruby bindings/ruby/examples/layers.rb "${requests[@]}"
            ;;
        swift)
            library_dir="${CARGO_TARGET_DIR:-$root/target}/debug"
            (cd bindings/swift && BIGIP_CONTROL_LIB_DIR="$library_dir" swift test >&2)
            (cd bindings/swift/Examples/Consumer && BIGIP_CONTROL_LIB_DIR="$library_dir" swift run Consumer >&2)
            (cd bindings/swift/Examples/Consumer && BIGIP_CONTROL_LIB_DIR="$library_dir" swift run -q HTTPSListener) | diff fixtures/https-listener.txt - >&2
            (cd bindings/swift/Examples/Consumer && BIGIP_CONTROL_LIB_DIR="$library_dir" swift run -q As3Service \
                "$root/fixtures/documents/as3.json") | grep -Fxq '  certificate /shop/web/certificate, with its key'
            (cd bindings/swift/Examples/Consumer && BIGIP_CONTROL_LIB_DIR="$library_dir" swift run -q CertificatePath \
                "$root/fixtures/tls-path/backup.ucs" /Shop/checkout) | grep -Fxq 'the pair matches'
            BIGIP_CONTROL_LIB_DIR="$library_dir" python3 bindings/tests/test_error_matrix.py swift -- \
                swift run -q --package-path bindings/swift/Tests/ErrorMatrix >&2
            ;;
        kotlin)
            export JAVA_OPTS="${JAVA_OPTS:--Xmx2g}"
            library="${CARGO_TARGET_DIR:-$root/target}/debug/libbigip_control_c.a"
            kotlin_home=$(dirname "$(dirname "$(readlink -f "$(command -v kotlinc)")")")
            kotlin_lib="$kotlin_home/lib"
            [[ -d "$kotlin_home/libexec/lib" ]] && kotlin_lib="$kotlin_home/libexec/lib"
            coroutines="$kotlin_lib/kotlinx-coroutines-core-jvm.jar"
            python3 tools/java_binding.py "$scratch/java" "$scratch/jni" "$library" >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$coroutines" -d "$scratch/kotlin" bindings/kotlin/src >&2
            javac --release 21 -encoding UTF-8 -cp "$scratch/java" -d "$scratch/kotlin-test" \
                bindings/java/test/adaptor/EncryptedUcsTest.java
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-test:$coroutines" -d "$scratch/kotlin-test" \
                bindings/kotlin/test/adaptor/AdaptorTest.kt bindings/kotlin/test/driver/RestCatalogueHttps.kt \
                bindings/kotlin/test/adaptor/EncryptedUcsKotlinTest.kt >&2
            kotlin_classpath="$scratch/java:$scratch/kotlin:$scratch/kotlin-test:$kotlin_lib/kotlin-stdlib.jar:$coroutines"
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$kotlin_classpath" AdaptorTestKt >&2
            report=()
            if [[ -n ${BIGIP_KOTLIN_REST_HTTPS_REPORT:-} ]]; then
                report=(--out "$BIGIP_KOTLIN_REST_HTTPS_REPORT")
            fi
            python3 bindings/tests/test_rest_catalogue_https.py --jobs 3 --empty-path "${report[@]}" -- \
                "$(command -v java)" --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea \
                -Djava.library.path="$scratch/jni" -cp "$kotlin_classpath" RestCatalogueHttpsKt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$kotlin_classpath" EncryptedUcsKotlinTestKt >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-cache" \
                bindings/kotlin/test/adaptor/CacheTest.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-cache:$kotlin_lib/kotlin-stdlib.jar:$coroutines" CacheTestKt >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-as3" \
                bindings/kotlin/test/adaptor/As3Test.kt bindings/kotlin/examples/adaptor/BigipAs3Tenant.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-as3:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                As3TestKt fixtures/as3-deployment >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-kinds" \
                bindings/kotlin/test/model/KindsTest.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-kinds:$kotlin_lib/kotlin-stdlib.jar:$coroutines" KindsTestKt >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-links" \
                bindings/kotlin/test/model/LinksTest.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-links:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                LinksTestKt fixtures/tls-path/backup.ucs >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-lists" \
                bindings/kotlin/test/model/ListsTest.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-lists:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                ListsTestKt fixtures/lists.scf >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-blocks" \
                bindings/kotlin/test/model/BlocksTest.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-blocks:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                BlocksTestKt fixtures/blocks.scf >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-variables" \
                bindings/kotlin/test/model/VariablesTest.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-variables:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                VariablesTestKt fixtures/variables/backup.ucs >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-documents" \
                bindings/kotlin/test/document/DocumentsTest.kt bindings/kotlin/examples/document/BigipAs3Service.kt >&2
            java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-documents:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                DocumentsTestKt fixtures >&2
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-documents:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                BigipAs3ServiceKt fixtures/documents/as3.json |
                grep -Fxq '  certificate /shop/web/certificate, with its key'
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-examples" \
                bindings/kotlin/examples/adaptor/BigipCertificatePath.kt bindings/kotlin/examples/adaptor/BigipHttpsListener.kt >&2
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-examples:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                BigipHttpsListenerKt | diff fixtures/https-listener.txt - >&2
            java --enable-native-access=ALL-UNNAMED -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-examples:$kotlin_lib/kotlin-stdlib.jar:$coroutines" \
                BigipCertificatePathKt fixtures/tls-path/backup.ucs /Shop/checkout | grep -Fxq 'the pair matches'
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin" -d "$scratch/kotlin-errors" \
                bindings/kotlin/test/errors/ErrorsTest.kt >&2
            python3 bindings/tests/test_errors.py kotlin -- java -Xcheck:jni -ea \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-errors:$kotlin_lib/kotlin-stdlib.jar" ErrorsTestKt >&2
            kotlinc -jvm-target 21 -cp "$scratch/java:$scratch/kotlin:$coroutines" -d "$scratch/kotlin-faults" \
                bindings/kotlin/test/driver/ErrorMatrix.kt >&2
            python3 bindings/tests/test_error_matrix.py kotlin -- java --enable-native-access=ALL-UNNAMED -Xcheck:jni -ea \
                -Djava.library.path="$scratch/jni" \
                -cp "$scratch/java:$scratch/kotlin:$scratch/kotlin-faults:$kotlin_lib/kotlin-stdlib.jar:$coroutines" ErrorMatrixKt >&2
            ;;
        python) python3 bindings/python/examples/layers.py "${requests[@]}" ;;
        *) printf 'Unknown test language: %s\n' "$language" >&2; exit 2 ;;
    esac > "$scratch/$language.jsonl"

    case "$language" in
        cpp|go|java|js|ruby|swift) refused "$language" ;;
    esac

    # Swift and Kotlin have only the front door, which their own tests check.
    if [[ "$language" == swift || "$language" == kotlin ]]; then
        printf '%s: front door tests passed\n' "$language"
        continue
    fi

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
assert "legacy_code" not in reference[5]["error"]
assert reference[5]["error"]["code"] == "bigip.protocol.invalid-request"
assert len(actual) == len(reference), f"{language} returned {len(actual)} envelopes"
# Each reply names the catalogue that made it. An example writes only the
# version, the result and the error again, so the comparison leaves it out.
assert all(reply["catalogue"].startswith("sha256:") for reply in reference)
for index, (observed, expected) in enumerate(zip(actual, reference, strict=True), start=1):
    observed.pop("catalogue", None)
    expected.pop("catalogue", None)
    assert observed == expected, f"{language} differs on request {index}"
print(f"{language}: {len(actual)} matching management operation responses")
PY
done

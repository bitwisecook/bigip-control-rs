// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#undef NDEBUG

#include <assert.h>
#include <stdio.h>
#include <string.h>

static bigip_bytes bytes(const char *text) {
    return (bigip_bytes){(const uint8_t *)text, strlen(text)};
}

static bigip_tls_handshake *probe(const char *endpoint, const char *name,
                                  uint32_t sni, bigip_bytes ca) {
    bigip_tls_handshake *result = NULL;
    bigip_error *error = NULL;
    assert(bigip_tls_probe_handshake(endpoint, name, sni, ca, 3000, &result, &error) == BIGIP_SUCCEEDED);
    assert(result && !error);
    return result;
}

static void reject(const char *endpoint, const char *name, uint32_t sni, bigip_bytes ca,
                   uint64_t timeout, const char *code, const char *classification) {
    bigip_tls_handshake *result;
    bigip_error *error = NULL;
    assert(bigip_tls_probe_handshake(endpoint, name, sni, ca, timeout, &result, &error) == BIGIP_FAILED);
    assert(!result && error);
    assert(strcmp(bigip_error_code(error), code) == 0);
    assert(strcmp(bigip_error_class(error), classification) == 0);
    bigip_error_free(error);
}

int main(int argc, char **argv) {
    assert(argc == 4);
    assert(bigip_abi_check(BIGIP_ABI_VERSION, NULL) == BIGIP_SUCCEEDED);
    const char *endpoint = argv[1];
    const bigip_bytes ca = bytes(argv[2]);
    bigip_tls_handshake *named = probe(endpoint, "localhost", BIGIP_TLS_SNI_SEND, ca);
    bigip_tls_handshake *fallback = probe(endpoint, "localhost", BIGIP_TLS_SNI_OMIT, ca);
    bigip_tls_handshake_summary named_details, default_details;
    assert(!bigip_tls_handshake_get_summary(NULL, &named_details));
    assert(!bigip_tls_handshake_get_summary(named, NULL));
    assert(bigip_tls_handshake_get_summary(named, &named_details));
    assert(bigip_tls_handshake_get_summary(fallback, &default_details));
    assert(named_details.sni == BIGIP_TLS_SNI_SEND && default_details.sni == BIGIP_TLS_SNI_OMIT);
    assert(strcmp(named_details.endpoint, endpoint) == 0);
    assert(strcmp(named_details.verified_name, "localhost") == 0);
    assert(named_details.started_at.seconds > 0 && named_details.started_at.nanoseconds < 1000000000);
    assert(named_details.trust_roots_sha256.length == 32 && default_details.trust_roots_sha256.length == 32);
    assert(memcmp(named_details.trust_roots_sha256.data, default_details.trust_roots_sha256.data, 32) == 0);
    assert(named_details.leaf_der.length && named_details.leaf_der.length == default_details.leaf_der.length);
    assert(memcmp(named_details.leaf_der.data, default_details.leaf_der.data, named_details.leaf_der.length) == 0);
    assert(fwrite(named_details.trust_roots_sha256.data, 1, 32, stdout) == 32);
    assert(fwrite(named_details.leaf_der.data, 1, named_details.leaf_der.length, stdout) == named_details.leaf_der.length);
    bigip_tls_handshake_free(named);
    bigip_tls_handshake_free(fallback);
    bigip_tls_handshake_free(NULL);

    reject(endpoint, "wrong.example", BIGIP_TLS_SNI_OMIT, ca, 3000, "bigip.transport.certificate", "integrity");
    reject(endpoint, "localhost", BIGIP_TLS_SNI_OMIT, bytes(argv[3]), 3000, "bigip.transport.certificate", "integrity");
    reject("localhost:443", "localhost", BIGIP_TLS_SNI_OMIT, ca, 3000, "bigip.c.argument", "invalid");
    reject(endpoint, "localhost", 0, ca, 3000, "bigip.c.argument", "invalid");
    reject(endpoint, "localhost", BIGIP_TLS_SNI_OMIT, ca, 0, "bigip.tls.probe-input", "invalid");
    reject(endpoint, "localhost", BIGIP_TLS_SNI_OMIT, bytes(""), 3000, "bigip.connection.ca", "invalid");
    assert(bigip_tls_probe_handshake(endpoint, "localhost", BIGIP_TLS_SNI_SEND, ca, 3000, NULL, NULL) == BIGIP_FAILED);
}

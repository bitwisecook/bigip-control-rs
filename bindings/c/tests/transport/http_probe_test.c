// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static bigip_bytes bytes(const char *text) {
    return (bigip_bytes){(const uint8_t *)text, strlen(text)};
}

static bool equals(bigip_bytes text, const char *expected) {
    return text.length == strlen(expected) &&
        (text.length == 0 || memcmp(text.data, expected, text.length) == 0);
}

static void refused(const bigip_http_probe_request *request, const char *code) {
    bigip_http_probe_evidence *evidence = NULL;
    bigip_error *error = NULL;
    assert(bigip_http_probe_observe(request, &evidence, &error) != 0);
    assert(evidence == NULL && error != NULL);
    assert(strcmp(bigip_error_code(error), code) == 0);
    bigip_error_free(error);
}

int main(int argc, char **argv) {
    assert(argc == 3);
    const bigip_http_probe_request request = {
        .vantage = bytes("fixture"), .scope_revision = bytes("scope-v1"),
        .endpoint = bytes(argv[1]), .authority = bytes("localhost"),
        .resource = bytes("/health?view=short"), .http_host = bytes("service.test"),
        .ca_pem = bytes(argv[2]), .timeout_ms = 2500,
        .protocol = BIGIP_HTTP_PROBE_HTTP11, .method = BIGIP_HTTP_PROBE_HEAD,
        .trust = BIGIP_HTTP_PROBE_TLS,
    };
    bigip_http_probe_evidence *evidence = NULL;
    bigip_error *error = NULL;
    assert(bigip_http_probe_observe(&request, &evidence, &error) == 0);
    assert(evidence && !error);
    bigip_http_probe_summary value;
    assert(bigip_http_probe_get_summary(evidence, &value));
    assert(equals(value.vantage, "fixture") && equals(value.scope_revision, "scope-v1"));
    assert(equals(value.endpoint, argv[1]) && equals(value.peer, argv[1]));
    assert(equals(value.verified_name, "localhost") && value.local.length > 0);
    assert(equals(value.authority, "localhost") && equals(value.resource, "/health?view=short"));
    assert(equals(value.http_host, "service.test") && value.status == 302);
    assert(value.requested_protocol == BIGIP_HTTP_PROBE_HTTP11);
    assert(value.observed_protocol == BIGIP_HTTP_PROBE_HTTP11);
    assert(value.method == BIGIP_HTTP_PROBE_HEAD && value.trust == BIGIP_HTTP_PROBE_TLS);
    assert(value.started_at.seconds > 0 && value.headers_elapsed_seconds < 3);
    assert(value.leaf_sha256.length == 32 && value.roots_sha256.length == 32);
    const size_t count = bigip_http_probe_header_count(evidence);
    bool timing = false;
    for (size_t i = 0; i < count; ++i) {
        bigip_bytes name, header;
        assert(bigip_http_probe_get_header(evidence, i, &name, &header));
        assert(!equals(name, "set-cookie") && !equals(name, "location"));
        if (equals(name, "server-timing")) {
            assert(equals(header, "backend;dur=2"));
            timing = true;
        }
    }
    assert(timing);
    bigip_bytes name, header;
    assert(!bigip_http_probe_get_header(evidence, count, &name, &header));

    uint8_t wrong[32];
    memcpy(wrong, value.leaf_sha256.data, sizeof wrong);
    wrong[0] ^= 1;
    bigip_http_probe_request changed = request;
    changed.leaf_sha256 = (bigip_bytes){wrong, sizeof wrong};
    refused(&changed, "bigip.http.probe-leaf");
    changed.leaf_sha256 = (bigip_bytes){NULL, 0};
    changed.authority = bytes("other.test");
    refused(&changed, "bigip.http.probe-tls");
    changed.protocol = 0;
    refused(&changed, "bigip.c.argument");
    changed = request;
    changed.resource = bytes("//service.test");
    refused(&changed, "bigip.http.probe-argument");
    assert(fwrite(value.leaf_sha256.data, 1, value.leaf_sha256.length, stdout) == 32);
    assert(fwrite(value.roots_sha256.data, 1, value.roots_sha256.length, stdout) == 32);
    bigip_http_probe_free(evidence);
    bigip_http_probe_free(NULL);
    return EXIT_SUCCESS;
}

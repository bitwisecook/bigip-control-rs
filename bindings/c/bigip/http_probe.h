// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_HTTP_PROBE_H
#define BIGIP_BINDING_HTTP_PROBE_H

#include "tls.h"

#ifdef __cplusplus
extern "C" {
#endif

/** @file http_probe.h
 * Exact-protocol HTTP evidence collected from a pinned native socket.
 */

/** The requested or observed wire protocol. */
enum bigip_http_probe_protocol {
    BIGIP_HTTP_PROBE_HTTP10 = 1,
    BIGIP_HTTP_PROBE_HTTP11 = 2,
    BIGIP_HTTP_PROBE_HTTP2 = 3,
    BIGIP_HTTP_PROBE_HTTP3 = 4,
};

/** The permitted request methods. */
enum bigip_http_probe_method {
    BIGIP_HTTP_PROBE_HEAD = 1,
    BIGIP_HTTP_PROBE_GET = 2,
};

/** Transport and certificate trust policy. */
enum bigip_http_probe_trust {
    BIGIP_HTTP_PROBE_PLAIN = 1,
    BIGIP_HTTP_PROBE_TLS = 2,
};

/** One reviewed request. All byte spans are borrowed during the call. */
typedef struct {
    bigip_bytes vantage; /**< Operator-provided vantage, in UTF-8. */
    bigip_bytes scope_revision; /**< Reviewed scope, in UTF-8. */
    bigip_bytes endpoint; /**< Literal socket address with port. */
    bigip_bytes authority; /**< HTTP authority and TLS verification name. */
    bigip_bytes resource; /**< Origin-form path and optional query. */
    bigip_bytes http_host; /**< Optional HTTP/1.x Host override. */
    bigip_bytes ca_pem; /**< For TLS, an optional exclusive root set. Empty uses Web PKI roots. */
    bigip_bytes leaf_sha256; /**< Empty or exactly 32 DER fingerprint bytes for TLS. */
    uint64_t timeout_ms; /**< Positive deadline through complete response headers. */
    uint32_t protocol; /**< A bigip_http_probe_protocol value. */
    uint32_t method; /**< A bigip_http_probe_method value. */
    uint32_t trust; /**< A bigip_http_probe_trust value. */
} bigip_http_probe_request;

/** Independently owned evidence. */
typedef struct bigip_http_probe_evidence bigip_http_probe_evidence;

/** Byte spans remain readable until the evidence is freed. Empty spans can have NULL data. */
typedef struct {
    bigip_bytes vantage;
    bigip_bytes scope_revision;
    bigip_bytes endpoint;
    bigip_bytes authority;
    bigip_bytes resource;
    bigip_bytes http_host;
    bigip_bytes peer; /**< Actual remote socket address. */
    bigip_bytes local; /**< Local socket address, empty if unavailable. */
    bigip_bytes verified_name; /**< Empty for cleartext. */
    bigip_bytes leaf_sha256; /**< Serving DER fingerprint, empty for cleartext. */
    bigip_bytes roots_sha256; /**< Explicit root-set fingerprint, otherwise empty. */
    bigip_certificate_timestamp started_at;
    uint64_t headers_elapsed_seconds; /**< Whole seconds to completed headers. */
    uint32_t headers_elapsed_nanoseconds; /**< Fractional nanoseconds to completed headers. */
    uint32_t requested_protocol;
    uint32_t observed_protocol;
    uint32_t method;
    uint32_t trust;
    uint16_t status; /**< Any observed HTTP status, including 3xx, 4xx or 5xx. */
} bigip_http_probe_summary;

/**
 * Block for a single HEAD or GET. Uses the caller's network, verifies the literal
 * peer, and returns complete bounded headers. Does not follow redirects, retry,
 * fall back to another protocol, or collect the response body. The caller must
 * provide a writable output slot and free a successful result.
 */
bigip_result bigip_http_probe_observe(const bigip_http_probe_request *request,
    bigip_http_probe_evidence **out, bigip_error **error);

/** Lend evidence fields. Returns false for a NULL input or output. */
bool bigip_http_probe_get_summary(const bigip_http_probe_evidence *evidence,
    bigip_http_probe_summary *out);

/** Count the retained response headers. Returns zero for NULL. */
size_t bigip_http_probe_header_count(const bigip_http_probe_evidence *evidence);

/** Lend one header name and value. Returns false for NULL or an invalid index. */
bool bigip_http_probe_get_header(const bigip_http_probe_evidence *evidence, size_t index,
    bigip_bytes *name, bigip_bytes *value);

/** Release evidence. NULL is safe. */
void bigip_http_probe_free(bigip_http_probe_evidence *evidence);

#ifdef __cplusplus
}
#endif
#endif

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_TLS_H
#define BIGIP_BINDING_TLS_H

#include "control.h"
#include "tls_rollout.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Configured TLS certificate file evidence from an already loaded view.
 */

/** Owned expiry inventory. */
typedef struct bigip_certificate_expiry bigip_certificate_expiry;

/** Unix time. For a negative fractional value, seconds is rounded down. */
typedef struct {
    int64_t seconds; /**< Whole seconds since the Unix epoch, rounded down. */
    uint32_t nanoseconds; /**< From 0 through 999,999,999. */
} bigip_certificate_timestamp;

/** Whether to include the verified DNS name in the TLS SNI extension. */
enum bigip_tls_sni_mode {
    BIGIP_TLS_SNI_SEND = 1,
    BIGIP_TLS_SNI_OMIT = 2,
};

/** Owned observation from one successful serving TLS handshake. */
typedef struct bigip_tls_handshake bigip_tls_handshake;

/** Pointers and byte buffers are borrowed from the observation. */
typedef struct {
    const char *endpoint; /**< Literal socket address the probe reached. */
    const char *verified_name; /**< DNS name verified in either SNI mode. */
    uint32_t sni; /**< A bigip_tls_sni_mode value. */
    bigip_certificate_timestamp started_at; /**< Connection start time. */
    bigip_bytes trust_roots_sha256; /**< 32-byte fingerprint of the trusted CA root set. */
    bigip_bytes leaf_der; /**< DER encoding of the serving leaf. */
} bigip_tls_handshake_summary;

/**
 * Verify a fresh TLS connection to a literal IPv4 or bracketed IPv6 address and port.
 * The probe requires the DNS name, explicit PEM trust roots, a positive timeout in
 * milliseconds and an output slot. It sends no application data. On success free
 * the independent result with bigip_tls_handshake_free(). On failure there is no
 * observation. A shared endpoint alone cannot identify the physical member.
 */
bigip_result bigip_tls_probe_handshake(const char *endpoint, const char *verification_name,
    uint32_t sni, bigip_bytes ca_pem, uint64_t timeout_ms, bigip_tls_handshake **out,
    bigip_error **error);

/** Copy the summary, returning false for a NULL observation or output. */
bool bigip_tls_handshake_get_summary(const bigip_tls_handshake *observation,
    bigip_tls_handshake_summary *out);
/** Free the observation. NULL is safe. */
void bigip_tls_handshake_free(bigip_tls_handshake *observation);

/** One endpoint of the live socket. The scope ID is zero for IPv4. */
typedef struct {
    const char *ip; /**< Literal IP without a port, route domain or scope suffix. */
    uint16_t port; /**< The socket port. */
    uint32_t scope_id; /**< IPv6 interface scope ID, if present. */
} bigip_tls_socket_endpoint;

/** Addresses and handshake evidence captured while one verified connection was open. */
typedef struct {
    bigip_tls_socket_endpoint local; /**< The source address used by the client. */
    bigip_tls_socket_endpoint peer; /**< The destination reached by the client. */
    bigip_tls_handshake_summary handshake; /**< Evidence from the same socket. */
} bigip_tls_inspection_summary;

/**
 * Inspects the verified socket on the calling thread. The token and all
 * summary pointers are borrowed for this callback. Copy any evidence needed
 * later. Returning false withholds the owned result. The callback must return
 * normally and must not unwind or leave via longjmp.
 */
typedef bool (*bigip_tls_inspect_function)(void *context, uint64_t token,
    const bigip_tls_inspection_summary *summary);

/**
 * Verify a fresh TLS connection, invoke the callback once while it is open,
 * and close it on return, including on failure. TLS trust failures never
 * invoke the callback. The timeout covers the handshake and inspection. The
 * caller must bound external work using the remaining budget. The callback
 * must leave the outer call's output and error slots untouched. A late
 * successful callback returns no observation. Free an accepted result with
 * bigip_tls_handshake_free().
 */
bigip_result bigip_tls_inspect_handshake(const char *endpoint, const char *verification_name,
    uint32_t sni, bigip_bytes ca_pem, uint64_t timeout_ms, bigip_tls_inspect_function inspect,
    void *context, bigip_tls_handshake **out, bigip_error **error);

/**
 * Return the positive remaining budget in whole milliseconds, rounded down.
 * Fails when less than one millisecond remains. Inspection operations accept
 * only the current token on its callback thread. No token owns a connection.
 */
bigip_result bigip_tls_inspection_remaining_ms(uint64_t token, uint64_t *out, bigip_error **error);

/**
 * Read application data once with the handshake's deadline. Capacity is 1
 * through 65536 bytes. A successful zero count means end of stream. The
 * caller owns the buffer. Only the returned prefix has been written.
 */
bigip_result bigip_tls_inspection_read(uint64_t token, uint8_t *buffer, size_t capacity,
    size_t *out, bigip_error **error);

/**
 * Write application data once with the handshake's deadline. The input is 1
 * through 65536 bytes and stays readable for the call. A successful short
 * count leaves the remainder with the caller. A failed write does not prove
 * that the peer received no data.
 */
bigip_result bigip_tls_inspection_write(uint64_t token, bigip_bytes bytes, size_t *out,
    bigip_error **error);

/** Flush TLS output using the original handshake deadline. */
bigip_result bigip_tls_inspection_flush(uint64_t token, bigip_error **error);

/** Owned handshake receipt for a reviewed fleet rollout path. */
typedef struct bigip_tls_serving_receipt bigip_tls_serving_receipt;

/** Allocate the trust revision for the supplied PEM roots. Free it with bigip_text_free(). */
bigip_result bigip_tls_serving_trust_revision(bigip_bytes ca_pem, char **out, bigip_error **error);

/**
 * Set independent member and selector evidence once on the current serving
 * callback thread. The function copies both strings. NULL means unknown.
 * If the callback never sets evidence, both fields stay unknown.
 */
bigip_result bigip_tls_serving_set_attribution(uint64_t token, const char *member,
    const char *selector_digest, bigip_error **error);

/**
 * Collect a verified handshake receipt for the enrolled literal listener.
 * The callback reads member and selector evidence from the appliance while
 * the verified socket is still open. Use the inspection API to check the
 * budget or send reviewed application data. The callback, timeout, pointers
 * and cleanup follow bigip_tls_inspect_handshake(). Caller frees the receipt.
 */
bigip_result bigip_tls_observe_serving(const bigip_tls_rollout_request *request,
    const bigip_tls_serving_path *path, const char *endpoint, bigip_bytes ca_pem,
    uint64_t timeout_ms, bigip_tls_inspect_function inspect, void *context,
    bigip_tls_serving_receipt **out, bigip_error **error);

/**
 * Lend a proof suitable for bigip_tls_verify_rollout(). Provide separate
 * writable proof and leaf storage. The proof may point at that leaf record
 * and its text is owned by receipt. Keep both live for verification.
 * Returns false if any argument is NULL.
 */
bool bigip_tls_serving_receipt_get(const bigip_tls_serving_receipt *receipt,
    bigip_tls_handshake_proof *proof, bigip_tls_rollout_leaf *leaf);

/** Free an owned receipt. NULL is safe. */
void bigip_tls_serving_receipt_free(bigip_tls_serving_receipt *receipt);

/** The available expiry value or the reason it is unavailable. */
enum bigip_certificate_expiry_state {
    BIGIP_CERTIFICATE_EXPIRES = 1, /**< Row carries an expiry. */
    BIGIP_CERTIFICATE_PRESENCE_UNKNOWN = 2, /**< The file's presence is unresolved. */
    BIGIP_CERTIFICATE_EXPIRY_UNREAD = 3, /**< The expiry field was unread. */
    BIGIP_CERTIFICATE_EXPIRY_MISSING = 4, /**< The field had no expiry value. */
    BIGIP_CERTIFICATE_EXPIRY_INVALID = 5, /**< The expiry field had an invalid value. */
    BIGIP_CERTIFICATE_EXPIRY_OUT_OF_RANGE = 6, /**< The timestamp exceeds the supported range. */
    BIGIP_CERTIFICATE_EXPIRY_UNAVAILABLE = 7, /**< Another reason supplied by the library. */
};

/** Why a field or object could not be read. */
enum bigip_certificate_unread_reason {
    BIGIP_CERTIFICATE_NO_UNREAD_REASON = 0, /**< The state does not carry an unread reason. */
    BIGIP_CERTIFICATE_NOT_REQUESTED = 1, /**< The request omitted this information. */
    BIGIP_CERTIFICATE_NOT_VISIBLE = 2, /**< The account cannot see the data. */
    BIGIP_CERTIFICATE_TRUNCATED = 3, /**< The reply stopped before the value. */
    BIGIP_CERTIFICATE_UNSUPPORTED = 4, /**< The source cannot provide the data. */
    BIGIP_CERTIFICATE_READ_FAILED = 5, /**< The read failed. The row can carry detail. */
};

/** One configured certificate file. Pointers belong to the result. */
typedef struct {
    const bigip_key *key; /**< File object key. */
    bigip_certificate_timestamp expires; /**< Set for BIGIP_CERTIFICATE_EXPIRES. */
    uint32_t state; /**< A bigip_certificate_expiry_state value. */
    uint32_t unread_reason; /**< Applies to unknown presence and unread fields. */
    const char *reason_detail; /**< Diagnostic for BIGIP_CERTIFICATE_READ_FAILED, otherwise NULL. */
} bigip_certificate_expiry_row;

/** A source refusal to read this kind. Text belongs to the result. */
typedef struct {
    const char *class_name; /**< Error class. */
    const char *code; /**< Error code. */
    const char *message; /**< Source diagnostic. */
} bigip_certificate_expiry_refusal_record;

/**
 * Projects file-level expiry from a loaded view. No I/O.
 * Free the result with bigip_certificate_expiry_free(). The view may be freed first.
 */
bigip_result bigip_view_certificate_expiry(const bigip_view *view,
    bigip_certificate_expiry **out, bigip_error **error);

/** Frees the inventory. NULL is safe. */
void bigip_certificate_expiry_free(bigip_certificate_expiry *report);
/** Authority of the loaded view. */
const char *bigip_certificate_expiry_authority(const bigip_certificate_expiry *report);
/** True when the view covered certificate files across all partitions without a refusal. */
bool bigip_certificate_expiry_complete(const bigip_certificate_expiry *report);
/** Copies the view's oldest answer time when available. */
bool bigip_certificate_expiry_read_at(const bigip_certificate_expiry *report, bigip_certificate_timestamp *out);
/** Copies the source refusal when present. */
bool bigip_certificate_expiry_refusal(const bigip_certificate_expiry *report,
    bigip_certificate_expiry_refusal_record *out);
/** Number of present or unresolved certificate files. Proven absences are omitted. */
size_t bigip_certificate_expiry_count(const bigip_certificate_expiry *report);
/** Copies the row for this index. Returns false for an invalid index or NULL argument. */
bool bigip_certificate_expiry_at(const bigip_certificate_expiry *report, size_t index,
    bigip_certificate_expiry_row *out);


/** Per-certificate detail from a loaded view. Each file can hold several certificates. */
typedef struct bigip_certificate_findings bigip_certificate_findings;

/** One readable certificate. Pointers belong to its findings report. */
typedef struct {
    const char *path; /**< Qualified file path. */
    size_t position; /**< One-based position in the file. */
    const char *subject;
    const char *issuer;
    bigip_certificate_timestamp expires;
    const char *key_algorithm; /**< Lowercase standard name or the source's algorithm word. */
    uint32_t key_bits;
    const char *key_curve; /**< NULL when the source gives no named curve. */
} bigip_certificate_finding;

/** A present certificate file without readable per-certificate facts. */
typedef struct {
    const char *path;
    const char *reason;
} bigip_certificate_unread;

/**
 * Projects readable certificates and unread files without I/O.
 * REST and archives can describe bundles. tmsh can give only the first
 * certificate. Use the view for coverage. Free the result with
 * bigip_certificate_findings_free(). The view may be freed first.
 */
bigip_result bigip_view_certificate_findings(const bigip_view *view,
    bigip_certificate_findings **out, bigip_error **error);
void bigip_certificate_findings_free(bigip_certificate_findings *report);
size_t bigip_certificate_findings_count(const bigip_certificate_findings *report);
bool bigip_certificate_findings_at(const bigip_certificate_findings *report,
    size_t index, bigip_certificate_finding *out);
size_t bigip_certificate_findings_unread_count(const bigip_certificate_findings *report);
bool bigip_certificate_findings_unread_at(const bigip_certificate_findings *report,
    size_t index, bigip_certificate_unread *out);

/** Effective SSL profile settings resolved from a view. */
typedef struct bigip_ssl_profile_findings bigip_ssl_profile_findings;

enum bigip_ssl_side {
    BIGIP_SSL_CLIENTSIDE = 1,
    BIGIP_SSL_SERVERSIDE = 2,
};

enum bigip_ssl_cipher_kind {
    BIGIP_SSL_CIPHERS_UNKNOWN = 0,
    BIGIP_SSL_CIPHER_SUITES = 1,
    BIGIP_SSL_CIPHER_GROUP = 2,
};

/** A profile with the settings the view can resolve. Pointers belong to the report. */
typedef struct {
    const char *path;
    uint32_t side; /**< A bigip_ssl_side value. */
    uint32_t cipher_kind; /**< A bigip_ssl_cipher_kind value. */
    const char *ciphers; /**< A cipher string, qualified group path, or NULL. */
    bool post_quantum_known; /**< A known empty list means no post-quantum group. */
    size_t post_quantum_count;
} bigip_ssl_profile_finding;

/**
 * Resolves client and server SSL profiles without I/O. For custom cipher
 * groups load their rules as well as both profile kinds and their parents.
 * Free the result with bigip_ssl_profile_findings_free().
 */
bigip_result bigip_view_ssl_profile_findings(const bigip_view *view,
    bigip_ssl_profile_findings **out, bigip_error **error);
void bigip_ssl_profile_findings_free(bigip_ssl_profile_findings *report);
size_t bigip_ssl_profile_findings_count(const bigip_ssl_profile_findings *report);
bool bigip_ssl_profile_findings_at(const bigip_ssl_profile_findings *report,
    size_t index, bigip_ssl_profile_finding *out);
/** Lends a named group. Returns NULL for an unknown or out-of-range index. */
const char *bigip_ssl_profile_findings_group(const bigip_ssl_profile_findings *report,
    size_t profile, size_t group);

#ifdef __cplusplus
}
#endif

#endif

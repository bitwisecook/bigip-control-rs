// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_TLS_ROLLOUT_H
#define BIGIP_BINDING_TLS_ROLLOUT_H

#include "control.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Reconciliation of configured and served certificate evidence.
 */

/** How the listener selects a certificate. */
enum bigip_tls_selector_kind {
    BIGIP_TLS_SELECTOR_SNI = 1,
    BIGIP_TLS_SELECTOR_DEFAULT_PROFILE = 2,
    BIGIP_TLS_SELECTOR_IRULE = 3,
    BIGIP_TLS_SELECTOR_LTM_POLICY = 4,
};

/** The site-scoped physical member, listener and selection path. */
typedef struct {
    const char *member;
    const char *listener; /**< Fully qualified virtual server path. */
    uint32_t selector; /**< A bigip_tls_selector_kind value. */
    const char *selector_object; /**< Required for a reviewed iRule or LTM policy, otherwise NULL. */
    const char *server_name; /**< The requested SNI, or NULL when omitted. */
} bigip_tls_serving_path;

/** The identity of one certificate leaf. Digests in this API are SHA-256 hexadecimal text. */
typedef struct {
    const char *serial; /**< Normalised hexadecimal serial without a prefix. */
    const char *sha256;
} bigip_tls_rollout_leaf;

/** Approved selection inputs and trust policy for one path. */
typedef struct {
    bigip_tls_serving_path path;
    const char *selector_digest;
    const char *verification_name; /**< Required even without SNI. */
    const char *trust_revision;
} bigip_tls_required_selection;

/** Approved issuance and scope. Times in this API are whole Unix seconds. */
typedef struct {
    const char *generation;
    const char *scope_revision;
    bigip_tls_rollout_leaf expected_leaf;
    uint64_t evidence_not_before;
    uint64_t leaf_expires_at;
    uint64_t max_evidence_age;
    const bigip_tls_required_selection *required;
    size_t required_count;
} bigip_tls_rollout_request;

/** Independently observed configuration for one path. */
typedef struct {
    bigip_tls_serving_path path;
    uint64_t observed_at;
    const char *selector_digest; /**< NULL when unknown. */
    const bigip_tls_rollout_leaf *leaf; /**< NULL when unknown. */
} bigip_tls_configured_selection;

/** Configuration readback collected against the scoped selector inventory. */
typedef struct {
    const char *scope_revision;
    bool complete;
    const bigip_tls_configured_selection *selections;
    size_t selection_count;
} bigip_tls_configured_inventory;

/** Independent handshake evidence for one path. */
typedef struct {
    const char *generation;
    const char *scope_revision;
    bigip_tls_serving_path path;
    const char *serving_member; /**< NULL when the observer could not attribute the member. */
    uint64_t observed_at;
    bool fresh_handshake;
    const bigip_tls_rollout_leaf *leaf; /**< NULL when the peer leaf is unknown. */
    const char *selector_digest; /**< NULL when the selector revision is unknown. */
    bool chain_verified;
    const char *trust_revision; /**< NULL when the trust policy revision is unknown. */
    const char *verified_name; /**< NULL when name verification has not succeeded. */
} bigip_tls_handshake_proof;

/** Fleet-level reasons to withhold completion. */
enum bigip_tls_scope_hold {
    BIGIP_TLS_SCOPE_EMPTY = 1,
    BIGIP_TLS_SCOPE_INVALID = 2,
    BIGIP_TLS_SCOPE_OUTSIDE_VALIDITY = 3,
    BIGIP_TLS_SCOPE_INCOMPLETE_INVENTORY = 4,
    BIGIP_TLS_SCOPE_REVISION_CHANGED = 5,
    BIGIP_TLS_SCOPE_UNEXPECTED_SELECTION = 6,
};

/** Outcomes for an individual approved selection. */
enum bigip_tls_selection_status {
    BIGIP_TLS_SELECTION_ABSENT_CONFIGURATION = 1,
    BIGIP_TLS_SELECTION_AMBIGUOUS_CONFIGURATION = 2,
    BIGIP_TLS_SELECTION_STALE_CONFIGURATION = 3,
    BIGIP_TLS_SELECTION_UNVERIFIED_SELECTOR = 4,
    BIGIP_TLS_SELECTION_CHANGED_SELECTOR = 5,
    BIGIP_TLS_SELECTION_UNKNOWN_CONFIGURED_LEAF = 6,
    BIGIP_TLS_SELECTION_WRONG_CONFIGURED_LEAF = 7,
    BIGIP_TLS_SELECTION_MISSING_HANDSHAKE = 8,
    BIGIP_TLS_SELECTION_UNBOUND_HANDSHAKE = 9,
    BIGIP_TLS_SELECTION_STALE_HANDSHAKE = 10,
    BIGIP_TLS_SELECTION_AMBIGUOUS_HANDSHAKE = 11,
    BIGIP_TLS_SELECTION_HANDSHAKE_NOT_FRESH = 12,
    BIGIP_TLS_SELECTION_UNVERIFIED_MEMBER = 13,
    BIGIP_TLS_SELECTION_UNVERIFIED_TRUST = 14,
    BIGIP_TLS_SELECTION_UNKNOWN_SERVED_LEAF = 15,
    BIGIP_TLS_SELECTION_WRONG_SERVED_LEAF = 16,
    BIGIP_TLS_SELECTION_VERIFIED = 17,
};

/** Owned verification. Its accessors lend strings until it is freed. */
typedef struct bigip_tls_rollout_report bigip_tls_rollout_report;

/** Scope and result for this evaluation. */
typedef struct {
    const char *generation;
    const char *reviewed_scope_revision;
    const char *observed_scope_revision;
    uint64_t evaluated_at;
    bool complete;
} bigip_tls_rollout_summary;

/** One evaluated path, in the order of the request. */
typedef struct {
    bigip_tls_serving_path path;
    uint32_t status; /**< A bigip_tls_selection_status value. */
} bigip_tls_selection_verification;

/**
 * Verify checked configuration and independent handshake receipts. No I/O.
 * A hold is a successful evaluation with complete=false. Malformed input
 * produces a bigip_error. Keep all inputs readable for the call. A zero count
 * allows a NULL array. The report owns its data and is freed independently.
 */
bigip_result bigip_tls_verify_rollout(const bigip_tls_rollout_request *request,
    const bigip_tls_configured_inventory *inventory, const bigip_tls_handshake_proof *proofs,
    size_t proof_count, uint64_t now, bigip_tls_rollout_report **out, bigip_error **error);

/** Free an owned verification. NULL is safe. */
void bigip_tls_rollout_free(bigip_tls_rollout_report *report);
/** Copy the summary, returning false for a NULL argument. */
bool bigip_tls_rollout_get_summary(const bigip_tls_rollout_report *report, bigip_tls_rollout_summary *out);
/** Number of reasons to withhold fleet completion. */
size_t bigip_tls_rollout_hold_count(const bigip_tls_rollout_report *report);
/** A bigip_tls_scope_hold value, or zero for an invalid index or NULL report. */
uint32_t bigip_tls_rollout_hold_at(const bigip_tls_rollout_report *report, size_t index);
/** Number of evaluated paths. */
size_t bigip_tls_rollout_selection_count(const bigip_tls_rollout_report *report);
/** Copy a path and outcome, returning false for an invalid index or NULL argument. */
bool bigip_tls_rollout_selection_at(const bigip_tls_rollout_report *report,
    size_t index, bigip_tls_selection_verification *out);

#ifdef __cplusplus
}
#endif

#endif

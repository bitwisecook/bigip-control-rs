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

#ifdef __cplusplus
}
#endif

#endif

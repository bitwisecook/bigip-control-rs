// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_LOGS_H
#define TCL_LSP_BIGIP_BINDING_LOGS_H

#include "control.h"

#ifdef __cplusplus
extern "C" {
#endif

/** @file Bounded native audit and LTM log evidence from a provisioned stream. */

typedef struct bigip_log_reader bigip_log_reader;
typedef struct bigip_log_batch bigip_log_batch;

enum bigip_log_source {
    BIGIP_LOG_AUDIT = 1,
    BIGIP_LOG_LTM = 2,
};

/** The host supplies verified identity before feeding bytes from this source. */
typedef struct bigip_log_origin {
    uint32_t source; /**< One of enum bigip_log_source. */
    const char *authority;
    const char *member;
    const char *version;
    const char *build;
} bigip_log_origin;

/** Configuration, monitor, session, and continuity signals. */
enum bigip_log_kind {
    BIGIP_LOG_CREATED = 1,
    BIGIP_LOG_MODIFIED = 2,
    BIGIP_LOG_DELETED = 3,
    BIGIP_LOG_RENAMED = 4,
    BIGIP_LOG_MONITOR_UP = 5,
    BIGIP_LOG_MONITOR_DOWN = 6,
    BIGIP_LOG_MONITOR_CHECKING = 7,
    BIGIP_LOG_MONITOR_UNKNOWN = 8,
    BIGIP_LOG_SESSION_ENABLED = 9,
    BIGIP_LOG_SESSION_DISABLED = 10,
    BIGIP_LOG_SESSION_UNKNOWN = 11,
    BIGIP_LOG_INTERRUPTED = 12,
    BIGIP_LOG_OVERSIZE_FRAME = 13,
};

/** A hint or gap. Text is borrowed from the batch. */
typedef struct bigip_log_evidence {
    uint32_t kind; /**< One of enum bigip_log_kind. */
    const char *code; /**< Message code, or NULL for a gap. */
    const char *pool; /**< Qualified pool path, or NULL when no pool scope was proved. */
    const char *member; /**< Native pool member identifier, or NULL. */
} bigip_log_evidence;

/**
 * Starts at a line boundary. The reader copies all origin strings. Serialize
 * calls on each reader.
 */
uint32_t bigip_log_reader_new(const bigip_log_origin *origin,
    bigip_log_reader **reader, bigip_error **error);
void bigip_log_reader_free(bigip_log_reader *reader);

/**
 * Feeds up to 16 KiB per call and returns an owned batch, which can be empty.
 * Only complete newline-terminated records produce hints. Log frames above
 * 16 KiB produce one gap and are dropped through the next newline.
 * A NULL buffer is allowed only with zero length. A rejected feed consumes no
 * input. The batch timestamp is the host receipt time in Unix milliseconds.
 */
uint32_t bigip_log_reader_push(bigip_log_reader *reader, const uint8_t *bytes,
    size_t length, uint64_t received_at_ms, bigip_log_batch **batch, bigip_error **error);

/** Discards a partial record and returns a batch carrying one interruption gap. */
uint32_t bigip_log_reader_interrupted(bigip_log_reader *reader, uint64_t received_at_ms,
    bigip_log_batch **batch, bigip_error **error);

void bigip_log_batch_free(bigip_log_batch *batch);
/** The batch origin strings are valid through the lifetime of the batch. */
bool bigip_log_batch_origin(const bigip_log_batch *batch, bigip_log_origin *origin);
uint64_t bigip_log_batch_received_at_ms(const bigip_log_batch *batch);
size_t bigip_log_batch_count(const bigip_log_batch *batch);
/** Copies the row descriptor, with strings borrowed from the batch. */
bool bigip_log_batch_at(const bigip_log_batch *batch, size_t index, bigip_log_evidence *row);

#ifdef __cplusplus
}
#endif

#endif

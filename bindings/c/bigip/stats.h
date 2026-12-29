// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef BIGIP_BINDING_STATS_H
#define BIGIP_BINDING_STATS_H

#include "control.h"

#ifdef __cplusplus
extern "C" {
#endif

/** @file Exact TCP connection evidence through the native tmsh carrier. */

/** A literal IPv4 or IPv6 address, a port and an optional BIG-IP route domain. */
typedef struct {
    const char *address;
    uint32_t route_domain;
    uint16_t port;
    bool has_route_domain;
} bigip_tcp_endpoint;

/** Both exact client-side endpoints. Each input must have a route domain. */
typedef struct {
    bigip_tcp_endpoint client;
    bigip_tcp_endpoint listener;
} bigip_tcp_tuple;

/** Previously enrolled base MAC, running TMOS version and build. */
typedef struct {
    const char *member; /**< Normalized baseMac:xx:xx:xx:xx:xx:xx identifier. */
    const char *version;
    const char *build;
} bigip_tcp_identity;

/** Expected floating group, local CM device and the complete reviewed member set. */
typedef struct {
    const char *group;
    const char *local;
    const char *const *members;
    size_t member_count;
} bigip_tcp_owner_scope;

/** Exactly one evidence scope per read. */
enum bigip_tcp_scope_kind {
    BIGIP_TCP_SCOPE_EXACT = 1,           /**< Exact tuple and physical identity. */
    BIGIP_TCP_SCOPE_OWNER = 2,           /**< Also check the reviewed floating group. */
    BIGIP_TCP_SCOPE_LOCAL_LISTENER = 3,  /**< Check the named local-only listener. */
    BIGIP_TCP_SCOPE_FLOATING_LISTENER = 4 /**< Check the named listener and floating owner. */
};

/** Reviewed binding. Names are full paths. Inapplicable fields must be NULL. */
typedef struct {
    uint32_t kind;
    const bigip_tcp_owner_scope *owner;
    const char *virtual_server;
    const char *virtual_address;
} bigip_tcp_scope;

/** Coverage of the complete exact query. */
enum bigip_tcp_match {
    BIGIP_TCP_MATCH_ABSENT = 1,
    BIGIP_TCP_MATCH_UNIQUE = 2,
    BIGIP_TCP_MATCH_AMBIGUOUS = 3
};

/** Owned exact TCP sample. */
typedef struct bigip_tcp_sample bigip_tcp_sample;

/** The sample's wall time immediately before dispatching the tuple read. */
typedef struct {
    int64_t seconds; /**< Whole seconds since the Unix epoch, rounded down. */
    uint32_t nanoseconds; /**< From 0 through 999,999,999. */
} bigip_tcp_sample_time;

/** Summary copied by value. Pointers remain valid while the sample lives. */
typedef struct {
    bigip_tcp_identity device;
    bigip_tcp_tuple query;
    bigip_tcp_sample_time observed_at;
    uint32_t match;
    size_t count;
} bigip_tcp_sample_summary;

/** One unique row. Unobserved server-side endpoints have NULL address fields. */
typedef struct {
    bigip_tcp_tuple client_side;
    bigip_tcp_endpoint translated_source;
    bigip_tcp_endpoint origin;
} bigip_tcp_connection_row;

/**
 * Read one exact TCP tuple over a native tmsh connection. Ownership modes require
 * protected management replies. The carrier, input and any provider must remain
 * valid until the call returns. Free the successful sample with
 * bigip_tcp_sample_free(). No sample is returned on failure.
 */
bigip_result bigip_connection_read_tcp(const bigip_connection *connection,
    const bigip_providers *providers, const bigip_tcp_identity *expected,
    const bigip_tcp_tuple *query, const bigip_tcp_scope *scope, const bigip_call *call,
    bigip_tcp_sample **out, bigip_error **error);

/** Copies the summary. Returns false for a NULL input or output. */
bool bigip_tcp_sample_get_summary(const bigip_tcp_sample *sample, bigip_tcp_sample_summary *out);
/** Copies the row only for a unique match. */
bool bigip_tcp_sample_get_row(const bigip_tcp_sample *sample, bigip_tcp_connection_row *out);
/** Releases the sample. NULL is safe. */
void bigip_tcp_sample_free(bigip_tcp_sample *sample);

#ifdef __cplusplus
}
#endif

#endif

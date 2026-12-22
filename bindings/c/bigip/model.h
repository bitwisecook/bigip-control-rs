// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_MODEL_H
#define TCL_LSP_BIGIP_BINDING_MODEL_H

#include "call.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Model layer: endpoints, the kinds of objects, the identity of an object and the state of an
 * observation. It does not connect to a device.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/**
 * Parsed BIG-IP address and port. Free it with bigip_endpoint_free(), which also frees its
 * strings.
 * See the @ref c_endpoint_example "C endpoint example".
 */
typedef struct {
    const char *address; /**< IP address in its standard form, or a DNS name. */
    const char *folder; /**< Path of the folder, with its partition. NULL if the source has none. */
    const char *port_spelling; /**< Port as the source has it. NULL if the source has none. */
    uint32_t route_domain; /**< Valid if has_route_domain is true. */
    uint16_t port; /**< Port number, if port_spelling is not NULL. Zero matches all ports. */
    bool has_route_domain; /**< False if the source has no route domain. Zero is a valid route domain. */
    uint8_t family; /**< 4 for IPv4, 6 for IPv6, 0 for a DNS name. */
    uint8_t ip_bytes[16]; /**< IP address in network order. IPv4 uses the first 4 bytes. */
} bigip_endpoint;

/**
 * Parses a BIG-IP address and port. It does not connect to a device or use DNS.
 * @param source Text in BIG-IP syntax.
 * @param error Optional output for a message.
 * @return Endpoint to free with bigip_endpoint_free(), or NULL.
 */
const bigip_endpoint *bigip_endpoint_parse(const char *source, char **error);

/**
 * Resolves the endpoint of a configured pool member without device I/O.
 * @param name Qualified member name including its service.
 * @param address Configured address, or NULL to use the address in the name.
 * @return Endpoint to free with bigip_endpoint_free(), or NULL if unresolved.
 * If a port is present, port_spelling contains its decimal representation.
 */
const bigip_endpoint *bigip_pool_member_endpoint(const char *name, const char *address);

/** Frees an endpoint and its strings. NULL is safe. */
void bigip_endpoint_free(const bigip_endpoint *endpoint);

/** How a monitor policy uses its monitors. */
typedef uint32_t bigip_monitor_mode;
enum { BIGIP_MONITOR_INHERIT = 1, BIGIP_MONITOR_DISABLED,
       BIGIP_MONITOR_ALL_OF, BIGIP_MONITOR_AT_LEAST };

/** Parsed monitor expression of a pool. bigip_monitor_policy_free() also frees its strings. */
typedef struct {
    bigip_monitor_mode mode; /**< Use of the monitors. */
    size_t minimum; /**< Number of monitors that must succeed in mode BIGIP_MONITOR_AT_LEAST. Otherwise it is zero. */
    const char *const *monitors; /**< Full paths of the monitors. */
    size_t monitor_count; /**< Number of monitors. */
} bigip_monitor_policy;

/**
 * Parses the `monitor` field of a pool, such as `min 1 of { /Common/tcp /Common/http }`. It does
 * not connect to a device. The text `default` gives BIGIP_MONITOR_INHERIT.
 * @param source Text in BIG-IP syntax.
 * @param error Optional output for a message.
 * @return Policy to free with bigip_monitor_policy_free(), or NULL.
 */
const bigip_monitor_policy *bigip_monitor_policy_parse(const char *source, char **error);

/** Frees a policy and its strings. NULL is safe. */
void bigip_monitor_policy_free(const bigip_monitor_policy *policy);

#if defined(__GNUC__) || defined(__clang__)
#define BIGIP_DEPRECATED(message) __attribute__((deprecated(message)))
#else
#define BIGIP_DEPRECATED(message)
#endif

/**
 * @deprecated Kinds are text in catalogue form, such as "ltm/pool". This name goes in the
 * next minor version.
 */
typedef const char *bigip_object_kind BIGIP_DEPRECATED("use the kind as text, such as \"ltm/pool\"");

/**
 * @deprecated Write the kind as text, such as "ltm/virtual". These names go in the next minor
 * version. A family kind ends in a star and selects the record type from the fields.
 */
#define BIGIP_OBJECT_KIND_(name) BIGIP_DEPRECATED("use the kind as text, such as \"ltm/pool\"") \
    static const char *const name
BIGIP_OBJECT_KIND_(BIGIP_OBJECT_VIRTUAL) = "ltm/virtual";
BIGIP_OBJECT_KIND_(BIGIP_OBJECT_POOL) = "ltm/pool";
BIGIP_OBJECT_KIND_(BIGIP_OBJECT_MONITOR) = "ltm/monitor/tcp";
BIGIP_OBJECT_KIND_(BIGIP_OBJECT_RULE) = "ltm/rule";
BIGIP_OBJECT_KIND_(BIGIP_OBJECT_DNS_POOL) = "gtm/pool/*";
BIGIP_OBJECT_KIND_(BIGIP_OBJECT_WIDE_IP) = "gtm/wideip/*";
#undef BIGIP_OBJECT_KIND_

/**
 * Key of an object: its authority, its kind and its name. The partition is the first folder
 * of the name.
 */
typedef struct {
    bigip_bytes authority; /**< Authority that owns the object. */
    bigip_bytes kind; /**< Kind in catalogue form, such as "ltm/pool". */
    bigip_bytes name; /**< Name that the authority recorded. It is usually a full path. */
} bigip_plan_object;

/**
 * State of an observation. BIGIP_READ_VERSIONED_ABSENT is absence with a revision from the
 * authority. No driver reports absence: if it does not find an object, the state is
 * BIGIP_READ_UNKNOWN or the read fails. BIGIP_READ_INVALID is the state of a NULL result.
 */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_INVALID = 0, BIGIP_READ_UNKNOWN, BIGIP_READ_PRESENT,
       BIGIP_READ_ABSENT, BIGIP_READ_VERSIONED_ABSENT };

#ifdef __cplusplus
}
#endif
#endif

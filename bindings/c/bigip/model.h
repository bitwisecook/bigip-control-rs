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

/** Frees an endpoint and its strings. NULL is safe. */
void bigip_endpoint_free(const bigip_endpoint *endpoint);

/**
 * Kind of a managed object. Use a BIGIP_OBJECT_* constant. A read accepts the first six
 * kinds. The other kinds occur only in an estate.
 */
typedef uint32_t bigip_object_kind;
enum { BIGIP_OBJECT_VIRTUAL = 1, BIGIP_OBJECT_POOL, BIGIP_OBJECT_MONITOR,
       BIGIP_OBJECT_RULE, BIGIP_OBJECT_DNS_POOL, BIGIP_OBJECT_WIDE_IP,
       BIGIP_OBJECT_DNS_SERVER_VIRTUAL, BIGIP_OBJECT_PROFILE,
       BIGIP_OBJECT_FIREWALL_POLICY, BIGIP_OBJECT_WAF_POLICY };

/** Identity of an object in an estate. */
typedef struct {
    bigip_bytes authority; /**< Authority that owns the object. */
    bigip_bytes partition; /**< Partition that the authority recorded. */
    bigip_object_kind kind; /**< Object kind. */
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

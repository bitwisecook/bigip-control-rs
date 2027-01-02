// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_MODEL_H
#define TCL_LSP_BIGIP_BINDING_MODEL_H

#include "call.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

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

/**
 * True if the folder, the address, the route domain and the port number are equal. The spelling of
 * the port does not count. No route domain is not route domain 0. NULL equals only NULL.
 */
static inline bool bigip_endpoint_equal(const bigip_endpoint *one, const bigip_endpoint *other) {
    if (one == NULL || other == NULL) return one == other;
    return one->family == other->family && strcmp(one->address, other->address) == 0
        && (one->folder == NULL) == (other->folder == NULL)
        && (one->folder == NULL || strcmp(one->folder, other->folder) == 0)
        && one->has_route_domain == other->has_route_domain
        && (!one->has_route_domain || one->route_domain == other->route_domain)
        && (one->port_spelling == NULL) == (other->port_spelling == NULL)
        && (one->port_spelling == NULL || one->port == other->port);
}

/** A hash that is the same for each two endpoints that bigip_endpoint_equal() says are equal. */
static inline uint64_t bigip_endpoint_hash(const bigip_endpoint *endpoint) {
    uint64_t hash = UINT64_C(14695981039346656037);
    if (endpoint == NULL) return hash;
    const char *const texts[] = {endpoint->address, endpoint->folder ? endpoint->folder : ""};
    for (size_t i = 0; i < 2; ++i) {
        for (const char *at = texts[i];; ++at) {
            hash = (hash ^ (uint8_t)*at) * UINT64_C(1099511628211);
            if (*at == '\0') break;
        }
    }
    const uint64_t numbers[] = {
        endpoint->has_route_domain ? endpoint->route_domain + UINT64_C(1) : 0,
        endpoint->port_spelling ? endpoint->port + UINT64_C(1) : 0,
    };
    for (size_t i = 0; i < 2; ++i) hash = (hash ^ numbers[i]) * UINT64_C(1099511628211);
    return hash;
}

/** An address and the number of its fixed bits, such as `10.0.0.0%5/8`. */
typedef struct {
    /**
     * The text as it was read. Write this text back: for the device, `192.0.2.5` and `192.0.2.5/32`
     * are different entries of a list.
     */
    const char *text;
    const char *address; /**< IP address in its standard form. It keeps the bits of a host. */
    uint32_t route_domain; /**< Valid if has_route_domain is true. */
    bool has_route_domain; /**< False if the source has no route domain. */
    uint8_t family; /**< 4 for IPv4, 6 for IPv6. */
    uint8_t prefix; /**< Number of fixed bits. A text without a length gives each bit, and `any` gives 0. */
    uint8_t ip_bytes[16]; /**< IP address in network order. IPv4 uses the first 4 bytes. */
} bigip_network;

/** True if an address is in a network. It does not compare the route domains. */
static inline bool bigip_network_contains(const bigip_network *network, const bigip_endpoint *address) {
    if (network == NULL || address == NULL || network->family != address->family) return false;
    const size_t bytes = network->prefix / 8, bits = network->prefix % 8;
    if (memcmp(network->ip_bytes, address->ip_bytes, bytes) != 0) return false;
    return bits == 0 || ((network->ip_bytes[bytes] ^ address->ip_bytes[bytes]) >> (8 - bits)) == 0;
}

/** Where a monitor sends its probes, such as `*:80` or `192.0.2.5:*`. */
typedef struct {
    const char *text; /**< The text as it was read. */
    /** The address. NULL for the address of the member or the node that uses the monitor. */
    const bigip_endpoint *address;
    uint16_t port; /**< Valid if has_port is true. */
    bool has_port; /**< False for the port of the member, and for a monitor without ports. */
    /** True if the text has no port, such as `*` for a monitor of the type `icmp`. */
    bool bare;
} bigip_probe_target;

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
 * State of an observation in an estate fixture. BIGIP_READ_VERSIONED_ABSENT is absence with a
 * revision from the authority.
 */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_UNKNOWN = 1, BIGIP_READ_PRESENT,
       BIGIP_READ_ABSENT, BIGIP_READ_VERSIONED_ABSENT };

#ifdef __cplusplus
}
#endif
#endif

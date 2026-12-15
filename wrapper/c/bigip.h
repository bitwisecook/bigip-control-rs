// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_H
#define TCL_LSP_BIGIP_BINDING_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** @file
 * Native BIG-IP values and versioned offline requests.
 */

/** Transport status for a versioned request. */
typedef enum {
    BIGIP_OK = 0, /**< A JSON response was received. */
    BIGIP_INVALID_ARGUMENT, /**< A required argument was missing. */
    BIGIP_PROCESS_ERROR, /**< The process could not run the request. */
    BIGIP_OUTPUT_ERROR /**< The response could not be read. */
} bigip_status;

/**
 * Parsed BIG-IP destination. All strings are borrowed until bigip_endpoint_free().
 * See the complete @ref c_endpoint_example "C endpoint example".
 */
typedef struct {
    const char *address; /**< Canonical IP address or FQDN. */
    const char *folder; /**< Partition/folder path, or NULL when omitted. */
    const char *port_spelling; /**< Original port spelling, or NULL when omitted. */
    uint32_t route_domain; /**< Route-domain ID when has_route_domain is true. */
    uint16_t port; /**< Port number when port_spelling is non-NULL. Zero matches any port. */
    bool has_route_domain; /**< Distinguishes an omitted route domain from explicit zero. */
    uint8_t family; /**< IPv4 is 4, IPv6 is 6, FQDN is 0. */
    uint8_t ip_bytes[16]; /**< Network-order IP bytes (first 4 for IPv4). */
} bigip_endpoint;

/**
 * Parse a BIG-IP endpoint in-process with the native Rust value parser.
 * @param source NUL-terminated UTF-8 destination string.
 * @param error Optional output for an allocated UTF-8 error message, set to NULL on success.
 * @return Immutable result to release with bigip_endpoint_free(), or NULL on failure.
 * Release an error message with bigip_parse_error_free().
 */
const bigip_endpoint *bigip_endpoint_parse(const char *source, char **error);

/** Release an endpoint and its strings. NULL is accepted. */
void bigip_endpoint_free(const bigip_endpoint *endpoint);

/** Release a parse error. NULL is accepted. */
void bigip_parse_error_free(char *error);

/**
 * Invoke a complete UTF-8 JSON request.
 * @param executable Path or name of bigip-control-bridge, or NULL to search PATH.
 * @param request NUL-terminated version 1 request.
 * @param response On success, receives a NUL-terminated JSON envelope.
 * @return Transport status. Operation errors are in the JSON envelope.
 * Release a successful response with bigip_free(). A failure sets *response to NULL.
 */
bigip_status bigip_invoke(const char *executable, const char *request, char **response);

/** Release a response returned by bigip_invoke(). */
void bigip_free(char *response);

#ifdef __cplusplus
}
#endif
#endif

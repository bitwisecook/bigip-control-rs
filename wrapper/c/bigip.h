// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_H
#define TCL_LSP_BIGIP_BINDING_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/** @file
 * Versioned offline BIG-IP requests over the bigip-control-bridge process.
 */

/** Transport status for a versioned request. */
typedef enum {
    BIGIP_OK = 0, /**< A JSON response was received. */
    BIGIP_INVALID_ARGUMENT, /**< A required argument was missing. */
    BIGIP_PROCESS_ERROR, /**< The process could not run the request. */
    BIGIP_OUTPUT_ERROR /**< The response could not be read. */
} bigip_status;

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

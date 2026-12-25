// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_H
#define TCL_LSP_BIGIP_BINDING_H

#include "bigip/call.h"
#include "bigip/model.h"
#include "bigip/secret.h"
#include "bigip/transport.h"
#include "bigip/driver.h"
#include "bigip/control.h"
#include "bigip/as3.h"
#include "bigip/cache.h"
#include "bigip/profile.h"
#include "bigip/application.h"
#include "bigip/estate.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * C interface to the BIG-IP library.
 *
 * A function that returns a pointer to an opaque type gives you an object that you must
 * free with the function in its description. Text and values that an accessor returns
 * belong to that object. They are valid until you free it.
 *
 * All strings are UTF-8. An `error` output is optional. If a function fails, it returns
 * NULL and stores a message there. Free the message with bigip_parse_error_free(). If it
 * succeeds, it stores NULL.
 *
 * An accessor returns false, zero or NULL if an argument is NULL or an index is out of
 * range.
 *
 * The memory of an output must not overlap the memory of another argument.
 *
 * The declarations are in the folder bigip, in one header for each layer: model.h, secret.h,
 * transport.h, driver.h, control.h, cache.h, profile.h, application.h and estate.h. call.h has the
 * types that all the layers use. This header includes all of them, and declares bigip_invoke().
 */

/**
 * Result of bigip_invoke(). It does not include errors of the operation, which are in the
 * JSON reply.
 */
typedef enum {
    BIGIP_OK = 0, /**< The bridge sent a reply. */
    BIGIP_INVALID_ARGUMENT, /**< A necessary argument is NULL. */
    BIGIP_PROCESS_ERROR, /**< The bridge did not start, or it stopped with an error. */
    BIGIP_OUTPUT_ERROR /**< The reply is empty, not readable or larger than 64 MiB. */
} bigip_status;

/**
 * Runs one request of the binding protocol in a bigip-control-bridge process.
 * @param executable Path or name of the program. NULL finds bigip-control-bridge in PATH.
 * @param request JSON request for protocol version 1. The limit is 16 MiB.
 * @param response Output for the JSON reply. If the function fails, the output is NULL.
 * @return BIGIP_OK also for an operation that the bridge rejected. The error is in the
 *     reply.
 *
 * Free the reply with bigip_free().
 */
bigip_status bigip_invoke(const char *executable, const char *request, char **response);

/** Frees a reply from bigip_invoke(). NULL is safe. */
void bigip_free(char *response);

#ifdef __cplusplus
}
#endif
#endif

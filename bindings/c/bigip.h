// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_H
#define TCL_LSP_BIGIP_BINDING_H

#include "bigip/call.h"
#include "bigip/model.h"
#include "bigip/secret.h"
#include "bigip/transport.h"
#include "bigip/http_probe.h"
#include "bigip/driver.h"
#include "bigip/control.h"
#include "bigip/report.h"
#include "bigip/as3.h"
#include "bigip/logs.h"
#include "bigip/tls.h"
#include "bigip/profile.h"
#include "bigip/stats.h"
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
 * transport.h, driver.h, control.h, tls.h, profile.h, application.h and estate.h. call.h has the types
 * that all the layers use. This header includes all of them, and declares bigip_invoke().
 */

/**
 * Result of bigip_invoke(). It does not include errors of the operation, which are in the
 * JSON reply.
 */
typedef enum {
    BIGIP_OK = 0, /**< The native library returned a reply. */
    BIGIP_INVALID_ARGUMENT, /**< An argument is missing or invalid. */
    BIGIP_PROCESS_ERROR, /**< Reserved for compatibility. */
    BIGIP_OUTPUT_ERROR /**< The reply could not be produced or exceeds 64 MiB. */
} bigip_status;

/**
 * Runs one offline JSON request in the process of the caller.
 * @param executable Legacy parameter. Pass NULL or an empty string. A non-empty value
 *     returns BIGIP_INVALID_ARGUMENT.
 * @param request NUL-terminated UTF-8 request for protocol version 1. The limit is 16 MiB.
 * @param response Output for the JSON reply, terminated by a newline and NUL.
 *     On failure the output is NULL.
 * @return BIGIP_OK also for a rejected protocol operation. Inspect the JSON reply.
 *
 * Link the native C SDK library. Free the reply with bigip_free().
 */
bigip_status bigip_invoke(const char *executable, const char *request, char **response);

/** Frees a reply from bigip_invoke(). NULL is safe. */
void bigip_free(char *response);

#ifdef __cplusplus
}
#endif
#endif

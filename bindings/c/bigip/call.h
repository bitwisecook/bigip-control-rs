// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_CALL_H
#define TCL_LSP_BIGIP_BINDING_CALL_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Types that all the layers use: bytes, the result of a read, the identity of a device, and the
 * function that frees a message. They agree with the bigip-call package.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** Frees a message from an `error` output. NULL is safe. */
void bigip_parse_error_free(char *error);

/** Bytes that belong to another object. */
typedef struct {
    const uint8_t *data; /**< NULL if the length is zero. */
    size_t length; /**< Number of bytes. */
} bigip_bytes;

/**
 * Result of a timing, connection or application read from a device.
 * BIGIP_READ_UNAUTHENTICATED means that the password of the account has expired. Only
 * bigip_apply_declared() has the result BIGIP_READ_BLOCKED. The same type name also holds the
 * state of an observation, which has its own BIGIP_READ_* constants.
 */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_OK = 0, BIGIP_READ_DRIVER_ERROR, BIGIP_READ_DENIED,
       BIGIP_READ_UNAUTHENTICATED, BIGIP_READ_WRONG_DEVICE, BIGIP_READ_BLOCKED };

/** Identity of a device. Its text belongs to the sample. */
typedef struct {
    bigip_bytes member; /**< Identity of the device. A manifest uses the same text for the writer. */
    bigip_bytes version; /**< Software version. */
    bigip_bytes build; /**< Software build. */
} bigip_read_device;

#ifdef __cplusplus
}
#endif
#endif

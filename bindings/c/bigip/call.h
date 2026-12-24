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

/** Result of a function that can fail with a bigip_error. */
typedef uint32_t bigip_result;
enum { BIGIP_SUCCEEDED = 0, BIGIP_FAILED = 1 };

/** The limit and the cancellation of the waits that use it. See bigip_call_new(). */
typedef struct bigip_call bigip_call;

/** One error of the taxonomy. See bigip_error_code(). */
typedef struct bigip_error bigip_error;

/** A driver over a connection. See bigip_driver_rest(). Add it with bigip_drivers_add(). */
typedef struct bigip_driver bigip_driver;

/**
 * The drivers of an adaptor: for each authority, one driver or more in order. A read uses the
 * next driver only when the one before it did not send. A write goes through the first driver
 * that carries the whole change; when none does, it runs as ordered groups, which need
 * bigip_transaction_accept_ordered(). More than one driver for an authority must all be REST or
 * tmsh drivers. An adaptor takes a copy, so you can use the drivers again.
 */
typedef struct bigip_drivers bigip_drivers;

/** Providers of an adaptor: the journal, the resolver of secrets and the credentials function. */
typedef struct bigip_providers bigip_providers;

/**
 * Version of the ABI of these headers and of the native module of each binding. A release raises it
 * by one if any function, struct, constant or rule of ownership is not the same as in the release
 * before it. A new function counts, because an older library does not have it.
 */
#define BIGIP_ABI_VERSION 1
/** Version of the ABI of the linked library. */
uint32_t bigip_abi_version(void);
/**
 * Call it first, with BIGIP_ABI_VERSION. It fails with the code `bigip.abi.version` if the library is
 * not from the release of the headers. Then call no other function than those of bigip_error.
 */
bigip_result bigip_abi_check(uint32_t version, bigip_error **error);

/** Frees a message from an `error` output. NULL is safe. */
void bigip_parse_error_free(char *error);

/** Bytes that belong to another object. */
typedef struct {
    const uint8_t *data; /**< NULL if the length is zero. */
    size_t length; /**< Number of bytes. */
} bigip_bytes;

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

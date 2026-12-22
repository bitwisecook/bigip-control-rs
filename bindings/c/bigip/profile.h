// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_PROFILE_H
#define TCL_LSP_BIGIP_BINDING_PROFILE_H

#include "call.h"
#include "transport.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Profile service: iRule timing and samples of the connection table.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** Timing counters of one iRule. */
typedef struct bigip_rule_timing bigip_rule_timing;
/** Timing counters and the device that they came from. */
typedef struct bigip_timing_sample bigip_timing_sample;

/** Result of a timing read. */
typedef bigip_read_status bigip_timing_status;
enum { BIGIP_TIMING_OK = BIGIP_READ_OK, BIGIP_TIMING_DRIVER_ERROR = BIGIP_READ_DRIVER_ERROR,
       BIGIP_TIMING_DENIED = BIGIP_READ_DENIED, BIGIP_TIMING_UNAUTHENTICATED = BIGIP_READ_UNAUTHENTICATED,
       BIGIP_TIMING_WRONG_DEVICE = BIGIP_READ_WRONG_DEVICE };

/** Identity of the device of a timing sample. */
typedef bigip_read_device bigip_timing_device;

/** Unsigned 64-bit counter that the device can omit. */
typedef struct {
    uint64_t value; /**< Value, if present is true. */
    bool present; /**< False if the device did not report the counter. Zero is a valid value. */
} bigip_optional_counter;

/** Counters of one event and priority. The name belongs to the timing result. */
typedef struct {
    bigip_bytes event; /**< Event name. */
    bigip_optional_counter priority; /**< Handler priority. */
    bigip_optional_counter executions; /**< All runs. */
    bigip_optional_counter failures; /**< Failed runs. */
    bigip_optional_counter aborts; /**< Aborted runs. */
    bigip_optional_counter min_cycles; /**< Minimum CPU cycles per run. */
    bigip_optional_counter avg_cycles; /**< Average CPU cycles per run. */
    bigip_optional_counter max_cycles; /**< Maximum CPU cycles per run. */
} bigip_timing_event;

/**
 * Decodes a saved iControl REST stats reply of an iRule. Give it the original bytes,
 * because a JSON parser can lose digits of a 64-bit count. It does not connect to a device.
 * Free the result with bigip_rule_timing_free(). See @ref c_rule_timing_example.
 */
const bigip_rule_timing *bigip_parse_rule_timing(const char *rule, bigip_bytes document, char **error);
/**
 * Frees a result from bigip_parse_rule_timing(). Do not use it for the counters of a
 * sample. NULL is safe.
 */
void bigip_rule_timing_free(const bigip_rule_timing *timing);
/** Returns the full path of the iRule. */
bigip_bytes bigip_rule_timing_path(const bigip_rule_timing *timing);
/** Returns the configuration generation, if the device reported it. */
bigip_optional_counter bigip_rule_timing_generation(const bigip_rule_timing *timing);
/** Copies the warning from the device. Returns false if there is none. */
bool bigip_rule_timing_warning(const bigip_rule_timing *timing, bigip_bytes *output);
/** Returns the number of events. */
size_t bigip_rule_timing_event_count(const bigip_rule_timing *timing);
/** Copies the counters of one event. */
bool bigip_rule_timing_event(const bigip_rule_timing *timing, size_t index, bigip_timing_event *output);

/**
 * Reads the timing counters of an iRule through an iControl REST session. If the path of the
 * iRule is not valid, the status is BIGIP_READ_DRIVER_ERROR. If the device changes during the
 * read, the sample fails. The sample stays valid after you free the
 * session. Free it with bigip_timing_sample_free(). The `status` output is optional.
 * See @ref c_sample_timing_example.
 */
const bigip_timing_sample *bigip_session_sample_rule_timing(
    const bigip_session *session, const char *rule, bigip_timing_status *status, char **error);
/**
 * Reads the timing counters of an iRule through a REST driver. If the device changes during the
 * read, the sample fails with the class `integrity`. Free it with bigip_timing_sample_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 * See @ref c_sample_timing_example.
 */
bigip_result bigip_driver_sample_rule_timing(const bigip_driver *driver, const bigip_providers *providers,
                                             const char *rule, const bigip_call *call,
                                             bigip_timing_sample **sample, bigip_error **error);
/** Frees a sample and its counters. NULL is safe. */
void bigip_timing_sample_free(const bigip_timing_sample *sample);
/** Returns the counters of a sample. Do not free them separately. */
const bigip_rule_timing *bigip_timing_sample_rule(const bigip_timing_sample *sample);
/** Copies the identity of the device. */
bool bigip_timing_sample_device(const bigip_timing_sample *sample, bigip_timing_device *output);

/** Connections to one listener port. */
typedef struct bigip_connection_sample bigip_connection_sample;

/** Device, listener port and number of connections of a sample. */
typedef struct {
    bigip_read_device device; /**< Device that the connections came from. */
    uint16_t listener_port; /**< Listener port. */
    size_t count; /**< Number of connections. */
    bigip_bytes warning; /**< Valid if has_warning is true. */
    bool has_warning; /**< False if there is no warning. A warning can be empty. */
} bigip_connection_info;

/** IP address with an optional route domain and port. */
typedef struct {
    uint8_t ip_bytes[16]; /**< IP address in network order. IPv4 uses the first 4 bytes. */
    uint32_t route_domain; /**< Valid if has_route_domain is true. */
    uint16_t port; /**< Valid if has_port is true. */
    uint8_t family; /**< 4 for IPv4, 6 for IPv6, 0 if there is no endpoint. */
    bool has_route_domain; /**< False if the device reported none. */
    bool has_port; /**< False if the device reported none. */
} bigip_connection_endpoint;

/** Traffic counters of one leg. The device is the receiver and the sender. */
typedef struct {
    bigip_optional_counter bytes_received; /**< Bytes received. */
    bigip_optional_counter bytes_sent; /**< Bytes sent. */
    bigip_optional_counter packets_received; /**< Packets received. */
    bigip_optional_counter packets_sent; /**< Packets sent. */
} bigip_leg_counters;

/** One client flow. The text of the slot belongs to the sample. */
typedef struct {
    bigip_connection_endpoint client; /**< Client. */
    bigip_connection_endpoint listener; /**< Listener to which the client connected. */
    bigip_connection_endpoint appliance; /**< Source on the server side. Its family is 0 if there is none. */
    bigip_connection_endpoint origin; /**< Server. Its family is 0 if there is none. */
    bigip_leg_counters client_leg; /**< Counters between the client and the device. */
    bigip_leg_counters origin_leg; /**< Counters between the device and the server. */
    bigip_optional_counter ip_protocol; /**< IP protocol number, such as 6 for TCP. */
    bigip_optional_counter idle_seconds; /**< Time without traffic, in seconds. */
    bigip_optional_counter tmm; /**< Index of the TMM (Traffic Management Microkernel). */
    bigip_bytes slot; /**< Valid if has_slot is true. */
    bool has_slot; /**< False if the device reported none. */
} bigip_connection_row;

/**
 * Reads the connections to a listener port through an iControl REST session. If the device
 * changes during the read, the sample fails. The sample stays valid after you free the
 * session. Free it with bigip_connection_sample_free(). The `status` output is optional.
 * See @ref c_sample_connections_example.
 */
const bigip_connection_sample *bigip_session_sample_connections(
    const bigip_session *session, uint16_t listener_port, bigip_read_status *status, char **error);
/**
 * Reads the connections to a listener port through a REST driver. If the device changes during
 * the read, the sample fails with the class `integrity`. Free it with bigip_connection_sample_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 * See @ref c_sample_connections_example.
 */
bigip_result bigip_driver_sample_connections(const bigip_driver *driver, const bigip_providers *providers,
                                             uint16_t listener_port, const bigip_call *call,
                                             bigip_connection_sample **sample, bigip_error **error);
/** Frees a sample and its text. NULL is safe. */
void bigip_connection_sample_free(const bigip_connection_sample *sample);
/** Copies the device, the listener port and the number of connections. */
bool bigip_connection_sample_info(const bigip_connection_sample *sample, bigip_connection_info *output);
/** Copies one connection. */
bool bigip_connection_sample_row(
    const bigip_connection_sample *sample, size_t index, bigip_connection_row *output);

#ifdef __cplusplus
}
#endif
#endif

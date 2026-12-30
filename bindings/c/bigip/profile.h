// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_PROFILE_H
#define TCL_LSP_BIGIP_BINDING_PROFILE_H

#include "control.h"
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

/** The endpoint of a connection whose address or port is selected. */
typedef uint32_t bigip_connection_end;
enum {
    BIGIP_CONNECTION_CLIENT = 0,
    BIGIP_CONNECTION_LISTENER = 1,
    BIGIP_CONNECTION_TRANSLATED_SOURCE = 2,
    BIGIP_CONNECTION_ORIGIN = 3
};

/** Match one role. Family 0 selects only a port and cannot carry a route domain. */
typedef struct {
    bigip_connection_end end; /**< The role on the client or origin leg. */
    bigip_connection_endpoint endpoint; /**< Address, positive port, or both. */
} bigip_connection_filter;

/** A conjunction of one to four filters, with each role selected at most once. */
typedef struct {
    const bigip_connection_filter *filters; /**< Readable filters for this call. */
    size_t filter_count; /**< Number of filters, from 1 through 4. */
    size_t max_rows; /**< Positive row budget. An over-budget reply returns an error. */
} bigip_connection_lookup;

/** An owned, scoped observation from one physical appliance. */
typedef struct bigip_connection_lookup_sample bigip_connection_lookup_sample;

/** The sample's scope, device and host read-start time. Text is borrowed from the sample. */
typedef struct {
    bigip_read_device device; /**< Device whose identity was checked around the read. */
    size_t filter_count; /**< Number of endpoint selectors. */
    size_t max_rows; /**< Requested row budget. */
    size_t count; /**< Number of connection rows. */
    uint64_t read_started_seconds; /**< Whole seconds since the Unix epoch, when present. */
    uint32_t read_started_nanoseconds; /**< Fractional nanoseconds, when present. */
    bool has_read_started_at; /**< False if the caller's clock precedes the Unix epoch. */
    bigip_bytes warning; /**< Borrowed warning text, valid when has_warning is true. */
    bool has_warning; /**< False when the device did not report a warning. */
} bigip_connection_lookup_info;

/**
 * Reads one filtered REST connection table. Every returned row must match each
 * selector. The request and its filters are borrowed only during this call.
 * The providers and call can be NULL. Free the result with
 * bigip_connection_lookup_sample_free().
 */
bigip_result bigip_driver_lookup_connections(
    const bigip_driver *driver, const bigip_providers *providers,
    const bigip_connection_lookup *request, const bigip_call *call,
    bigip_connection_lookup_sample **sample, bigip_error **error);
/** Frees the sample and borrowed text. NULL is safe. */
void bigip_connection_lookup_sample_free(const bigip_connection_lookup_sample *sample);
/** Reads metadata. Returns false if the sample or output is NULL. */
bool bigip_connection_lookup_sample_info(
    const bigip_connection_lookup_sample *sample, bigip_connection_lookup_info *output);
/** Copies a selector from the sample. Returns false for an invalid index or output. */
bool bigip_connection_lookup_sample_filter(
    const bigip_connection_lookup_sample *sample, size_t index, bigip_connection_filter *output);
/** Copies one connection. The row's slot text belongs to the sample. */
bool bigip_connection_lookup_sample_row(
    const bigip_connection_lookup_sample *sample, size_t index, bigip_connection_row *output);
/** One fixed BIG-IP round-robin database (RRD) dataset. */
typedef uint32_t bigip_rrd_dataset;
enum {
    BIGIP_RRD_CPU = 0, /**< CPU ratio and idle time. */
    BIGIP_RRD_MEMORY = 1, /**< TMM memory size and use. */
    BIGIP_RRD_THROUGHPUT = 2, /**< Inbound and outbound throughput. */
    BIGIP_RRD_CONNECTIONS = 3, /**< Client- and server-side connections. */
};

/** One bounded AVERAGE history request. All times are Unix seconds. */
typedef struct {
    bigip_rrd_dataset dataset; /**< Fixed dataset. */
    uint64_t start; /**< Exclusive lower timestamp. */
    uint64_t end; /**< Inclusive upper timestamp. */
    uint32_t resolution; /**< Requested spacing in seconds. Must be positive. */
} bigip_rrd_query;

/** An owned history returned by the native statistics reader. */
typedef struct bigip_rrd_sample bigip_rrd_sample;

/** The verified member and requested and observed history scope. */
typedef struct {
    bigip_read_device device; /**< Device that supplied the history. */
    bigip_rrd_query query; /**< Original request. */
    uint64_t read_started_at_ms; /**< Start of member verification in Unix milliseconds. */
    bigip_bytes columns[2]; /**< Column names in row value order. */
    bigip_optional_counter observed_step_seconds; /**< Observed spacing, if known. */
    size_t count; /**< Number of available rows. */
} bigip_rrd_info;

/** A recorded number or an unknown value. */
typedef struct {
    double value; /**< Value, if present is true. */
    bool present; /**< False if RRD reported an unknown value. */
} bigip_rrd_value;

/** One consolidated interval. The row owns its numeric values. */
typedef struct {
    uint64_t unix_seconds; /**< End of the interval. */
    bigip_rrd_value values[2]; /**< Values in column order. */
} bigip_rrd_row;

/**
 * Reads one bounded RRD history over the REST utility. The connection must
 * have utility access. The SDK verifies the member and build before and after
 * the read. Providers and call are optional. Free the result with
 * bigip_rrd_sample_free().
 */
bigip_result bigip_driver_rrd_history(const bigip_driver *driver, const bigip_providers *providers,
                                     const bigip_rrd_query *query, const bigip_call *call,
                                     bigip_rrd_sample **sample, bigip_error **error);
/** Frees the sample and its text. NULL is safe. */
void bigip_rrd_sample_free(const bigip_rrd_sample *sample);
/** Copies metadata. The strings remain valid as long as the sample is alive. */
bool bigip_rrd_sample_info(const bigip_rrd_sample *sample, bigip_rrd_info *output);
/** Copies an indexed row. Returns false if the sample or row is missing. */
bool bigip_rrd_sample_row(const bigip_rrd_sample *sample, size_t index, bigip_rrd_row *output);

/** Physical identity of a raw RRD source, including its boot. */
typedef struct {
    bigip_bytes authority;
    bigip_read_device device;
    bigip_bytes boot_id;
} bigip_rrd_origin;

/** How the host obtained a consistent image of this RRD file. */
typedef uint32_t bigip_rrd_consistency;
enum {
    BIGIP_RRD_UNVERIFIED = 0,
    BIGIP_RRD_IMMUTABLE_SNAPSHOT = 1,
    BIGIP_RRD_COORDINATED_READ = 2,
};

/** Evidence for the original database image. sha256 is 64 hexadecimal digits. */
typedef struct {
    bigip_rrd_origin origin;
    bigip_rrd_dataset dataset;
    bigip_rrd_consistency consistency;
    size_t length;
    bigip_bytes sha256;
} bigip_rrd_receipt;

typedef struct bigip_rrd_origin_answer bigip_rrd_origin_answer;
typedef struct bigip_rrd_transfer bigip_rrd_transfer;
typedef struct bigip_rrd_archive bigip_rrd_archive;

/** Transient callbacks borrowed by one synchronous archive read on the calling thread. */
typedef struct {
    void *context; /**< Remains valid until bigip_device_rrd_archive() returns. */
    bool (*origin)(void *context, bigip_rrd_origin_answer *answer);
    bool (*copy)(void *context, const bigip_rrd_origin *expected, bigip_rrd_dataset dataset,
                 size_t max_bytes, bigip_rrd_transfer *transfer);
} bigip_rrd_provider;

/** True while the callback's call can admit origin checks. */
bool bigip_rrd_origin_active(const bigip_rrd_origin_answer *answer);
/** Copies origin once while the origin callback is running. */
bool bigip_rrd_origin_set(bigip_rrd_origin_answer *answer, const bigip_rrd_origin *origin);
/** True while the copy callback is allowed to write. */
bool bigip_rrd_transfer_active(const bigip_rrd_transfer *transfer);
/** Copies a bounded chunk while the copy callback is running. Return false on refusal. */
bool bigip_rrd_transfer_write(bigip_rrd_transfer *transfer, bigip_bytes bytes);
/** Copies the receipt once, after the last chunk and while the copy callback is running. */
bool bigip_rrd_transfer_finish(bigip_rrd_transfer *transfer, const bigip_rrd_receipt *receipt);

/**
 * Reads one original RRD image through a qualified provider. Callbacks run
 * synchronously on the calling thread. They must use the same authenticated
 * appliance connection, enforce the source and byte limit, and use a
 * verified stable snapshot. Use the activity checks during a long callback.
 * Use callback arguments only on that thread and only until the callback
 * returns. Free the result with bigip_rrd_archive_free().
 */
bigip_result bigip_device_rrd_archive(const bigip_device *device, const bigip_rrd_origin *expected,
    bigip_rrd_dataset dataset, size_t max_bytes, const bigip_rrd_provider *provider,
    const bigip_call *call, bigip_rrd_archive **archive, bigip_error **error);
/** Copies the receipt view. Its text borrows the archive. */
bool bigip_rrd_archive_receipt(const bigip_rrd_archive *archive, bigip_rrd_receipt *receipt);
/** Borrows the raw file bytes. They remain valid until the archive is freed. */
bigip_bytes bigip_rrd_archive_bytes(const bigip_rrd_archive *archive);
/** Frees the archive and all views into it. NULL is safe. */
void bigip_rrd_archive_free(const bigip_rrd_archive *archive);

#ifdef __cplusplus
}
#endif
#endif

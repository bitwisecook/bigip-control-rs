// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ADAPTOR_H
#define TCL_LSP_BIGIP_BINDING_ADAPTOR_H

#include "call.h"
#include "model.h"
#include "secret.h"
#include "transport.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Adaptor layer: reads of managed objects from an archive or a session, and the write of a
 * secret to one field.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** Saved configuration that is ready for reads. */
typedef struct bigip_archive bigip_archive;
/** Result of one object read. It does not depend on the archive or session that made it. */
typedef struct bigip_archive_read bigip_archive_read;
/** Value that belongs to its read result. */
typedef struct bigip_archive_value bigip_archive_value;

/** Format of an archive. Use BIGIP_ARCHIVE_SCF, BIGIP_ARCHIVE_UCS or BIGIP_ARCHIVE_QKVIEW. */
typedef uint32_t bigip_archive_format;
enum { BIGIP_ARCHIVE_SCF = 1, BIGIP_ARCHIVE_UCS, BIGIP_ARCHIVE_QKVIEW };

/** Type of a value in a read result. */
typedef uint32_t bigip_archive_value_type;
enum { BIGIP_VALUE_INVALID = 0, BIGIP_VALUE_NULL, BIGIP_VALUE_TEXT,
       BIGIP_VALUE_UNSIGNED, BIGIP_VALUE_LIST, BIGIP_VALUE_OBJECT };

/**
 * Opens an SCF, UCS or QKView file.
 * @param path Path of the file.
 * @param format Format of the file. The library does not guess it.
 * @param passphrase Passphrase of an encrypted UCS, or NULL.
 * @param error Optional output for a message.
 * @return Archive to free with bigip_archive_free(), or NULL.
 *
 * See the @ref c_archive_example "C archive example".
 */
const bigip_archive *bigip_archive_open(const char *path, bigip_archive_format format,
                                       const char *passphrase, char **error);

/** Frees an archive. Read results stay valid. NULL is safe. */
void bigip_archive_free(const bigip_archive *archive);

/**
 * @anchor archive_read_c
 * Reads fields of an object in an archive. The kind is in catalogue form, such as "ltm/pool".
 * The name must be a full path. If the archive cannot establish all the fields, the read
 * succeeds but has no value and no revision. Free the result with bigip_archive_read_free().
 */
const bigip_archive_read *bigip_archive_read_object(
    const bigip_archive *archive, const char *kind, const char *name,
    const char *const *fields, size_t field_count, char **error);

/**
 * @anchor tmsh_read_c
 * Reads fields of an object on a device. The kind is in catalogue form, such as "ltm/pool".
 * The name must be a full path. A read that succeeds can have the state BIGIP_READ_UNKNOWN,
 * thus examine bigip_read_state(). Free the result with bigip_archive_read_free().
 */
const bigip_archive_read *bigip_session_read_object(
    const bigip_session *session, const char *kind, const char *name,
    const char *const *fields, size_t field_count, char **error);

/** Configuration of a virtual server from one read. */
typedef struct bigip_virtual_read bigip_virtual_read;

/** Fields of a virtual server. They belong to the read result. */
typedef struct {
    const bigip_endpoint *destination; /**< @anchor virtual_destination_c Listener. Do not free it separately. */
    const char *pool; /**< @anchor virtual_pool_c Full path of the default pool, or NULL if there is none. */
    size_t rule_count; /**< Number of attached iRules. */
} bigip_virtual_configuration;

/**
 * @anchor virtual_configuration_c
 * Reads the listener, the default pool and the iRules with one revision. Free the result
 * with bigip_virtual_read_free(). See @ref c_virtual_configuration_example.
 */
const bigip_virtual_read *bigip_session_virtual_configuration(
    const bigip_session *session, const char *name, char **error);

/** Frees a virtual server read. NULL is safe. */
void bigip_virtual_read_free(const bigip_virtual_read *read);

/** Returns the state of the observation. */
bigip_read_status bigip_virtual_read_state(const bigip_virtual_read *read);

/** Returns the revision, or NULL if the state has none. */
const char *bigip_virtual_read_revision(const bigip_virtual_read *read);

/** Copies the fields. Returns false if the driver did not establish all of them. */
bool bigip_virtual_read_configuration(const bigip_virtual_read *read, bigip_virtual_configuration *configuration);

/**
 * @anchor virtual_rules_c
 * Returns the full path of one iRule, in attachment order.
 */
const char *bigip_virtual_read_rule_at(const bigip_virtual_read *read, size_t index);

/** Timing of a monitor from one read. */
typedef struct bigip_monitor_read bigip_monitor_read;

/** Configured timing of a monitor. */
typedef struct {
    uint64_t interval; /**< Time between probes, in seconds. */
    uint64_t timeout; /**< Time without a good reply before the monitor fails, in seconds. */
} bigip_monitor_timing;

/**
 * Reads the interval and the timeout of a monitor with one revision. The REST and tmsh
 * drivers read TCP monitors only. Free the result with bigip_monitor_read_free().
 * See @ref c_monitor_timing_example for a full program.
 */
const bigip_monitor_read *bigip_session_monitor_timing(
    const bigip_session *session, const char *name, char **error);

/** Frees a monitor read. NULL is safe. */
void bigip_monitor_read_free(const bigip_monitor_read *read);

/** Returns the state of the observation. */
bigip_read_status bigip_monitor_read_state(const bigip_monitor_read *read);

/** Returns the revision, or NULL if the state has none. */
const char *bigip_monitor_read_revision(const bigip_monitor_read *read);

/** Copies the timing. Returns false if the driver did not establish it. */
bool bigip_monitor_read_timing(const bigip_monitor_read *read, bigip_monitor_timing *timing);

/** Members of a pool from one read. */
typedef struct bigip_pool_members bigip_pool_members;

/** One configured member. Its fields belong to the read result. */
typedef struct {
    const char *name; /**< Full name of the member. */
    const bigip_endpoint *endpoint; /**< NULL if the driver cannot resolve the address. Do not free it separately. */
} bigip_pool_member;

/**
 * Reads the configured members of an LTM pool. Examine the state before you read the
 * members, because an unknown result has none. Free the result with
 * bigip_pool_members_free().
 * See @ref c_pool_members_example for a full program.
 */
const bigip_pool_members *bigip_session_pool_members(
    const bigip_session *session, const char *name, char **error);

/**
 * Reads the members and the monitor policy of a pool together. The members come in pages,
 * thus the REST driver reads the policy and the pool generation before the first page and
 * after the last page. If the pool changed, the state is BIGIP_READ_UNKNOWN. Free the
 * result with bigip_pool_members_free().
 */
const bigip_pool_members *bigip_session_pool_configuration(
    const bigip_session *session, const char *name, char **error);

/** How a monitor policy uses its monitors. */
typedef uint32_t bigip_monitor_mode;
enum { BIGIP_MONITOR_INHERIT = 1, BIGIP_MONITOR_DISABLED,
       BIGIP_MONITOR_ALL_OF, BIGIP_MONITOR_AT_LEAST };

/** Monitor policy of a pool. */
typedef struct {
    bigip_monitor_mode mode; /**< Use of the monitors. */
    size_t minimum; /**< Number of monitors that must succeed in mode BIGIP_MONITOR_AT_LEAST. Otherwise it is zero. */
    size_t monitor_count; /**< Number of monitors in the policy. */
} bigip_pool_policy;

/** Copies the monitor policy. Returns false if the read did not include or establish it. */
bool bigip_pool_monitor_policy(const bigip_pool_members *read, bigip_pool_policy *policy);

/** Returns the full path of one monitor. */
const char *bigip_pool_monitor_at(const bigip_pool_members *read, size_t index);

/** Frees a pool read. NULL is safe. */
void bigip_pool_members_free(const bigip_pool_members *read);

/** Returns the state of the observation. */
bigip_read_status bigip_pool_members_state(const bigip_pool_members *read);

/** Returns the revision, or NULL if the state has none. */
const char *bigip_pool_members_revision(const bigip_pool_members *read);

/**
 * Returns the number of members. If the state is BIGIP_READ_PRESENT, zero means that the
 * pool is empty.
 */
size_t bigip_pool_members_count(const bigip_pool_members *read);

/** Copies one member. */
bool bigip_pool_members_at(const bigip_pool_members *read, size_t index, bigip_pool_member *member);

/** Returns the state of the observation. */
bigip_read_status bigip_read_state(const bigip_archive_read *read);

/** Frees a read result and its values. NULL is safe. */
void bigip_archive_read_free(const bigip_archive_read *read);

/** Returns an object value with the fields, or NULL if the driver did not establish them. */
const bigip_archive_value *bigip_archive_read_value(const bigip_archive_read *read);

/** Returns the revision, or NULL if the state has none. */
const char *bigip_archive_read_revision(const bigip_archive_read *read);

/** Returns the type of a value, or BIGIP_VALUE_INVALID for NULL. */
bigip_archive_value_type bigip_archive_value_kind(const bigip_archive_value *value);

/** Returns the text of a value, or NULL for another type. */
const char *bigip_archive_value_text(const bigip_archive_value *value);

/** Copies an unsigned number. Returns false for another type. */
bool bigip_archive_value_unsigned(const bigip_archive_value *value, uint64_t *output);

/** Returns the size of a list or object, or zero for another type. */
size_t bigip_archive_value_size(const bigip_archive_value *value);

/** Returns one item of a list, or NULL for another type. */
const bigip_archive_value *bigip_archive_value_at(const bigip_archive_value *value, size_t index);

/** Returns one field of an object, or NULL if there is no such field. */
const bigip_archive_value *bigip_archive_value_field(const bigip_archive_value *value, const char *key);

/** Returns the name of one field of an object. The names are in lexical order. */
const char *bigip_archive_value_field_name(const bigip_archive_value *value, size_t index);

/** Field for a secret in an object that exists. All strings are necessary. */
typedef struct {
    const char *component; /**< Type of the object in tmsh, such as `ltm monitor http`. */
    const char *object; /**< Full path of the object, such as `/Common/probe`. */
    const char *field; /**< Name of the field in REST or in tmsh, such as `password`. */
} bigip_secret_field;

/**
 * @anchor write_secret_c
 * Writes a secret to one field, and makes sure that the device encrypted it. The writer gets the
 * value from its resolver immediately before it sends the change, and then overwrites it. The same
 * device must answer before and after the write. This does not save the configuration.
 * @param writer Connection.
 * @param field Field to change. The function refuses a field that is not for a secret.
 * @param token Secret. Do not put the value in it.
 * @param reason Optional output for the reason of a failure. It is BIGIP_SECRET_OK after a success.
 * @param error Optional output for a message. It never has the value or the error of your resolver.
 * @return A BIGIP_SECRET_STATE_* constant, or zero.
 *
 * See @ref c_write_secret_example for a full program.
 */
bigip_secret_state bigip_write_secret(const bigip_writer *writer, const bigip_secret_field *field,
                                      const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

#ifdef __cplusplus
}
#endif
#endif

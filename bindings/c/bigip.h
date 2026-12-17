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

/** Frees an endpoint and its strings. NULL is safe. */
void bigip_endpoint_free(const bigip_endpoint *endpoint);

/** Frees a message from an `error` output. NULL is safe. */
void bigip_parse_error_free(char *error);

/** Saved configuration that is ready for reads. */
typedef struct bigip_archive bigip_archive;
/** Result of one object read. It does not depend on the archive or session that made it. */
typedef struct bigip_archive_read bigip_archive_read;
/** Value that belongs to its read result. */
typedef struct bigip_archive_value bigip_archive_value;

/** Format of an archive. Use BIGIP_ARCHIVE_SCF, BIGIP_ARCHIVE_UCS or BIGIP_ARCHIVE_QKVIEW. */
typedef uint32_t bigip_archive_format;
enum { BIGIP_ARCHIVE_SCF = 1, BIGIP_ARCHIVE_UCS, BIGIP_ARCHIVE_QKVIEW };

/**
 * Kind of a managed object. Use a BIGIP_OBJECT_* constant. A read accepts the first six
 * kinds. The other kinds occur only in an estate.
 */
typedef uint32_t bigip_object_kind;
enum { BIGIP_OBJECT_VIRTUAL = 1, BIGIP_OBJECT_POOL, BIGIP_OBJECT_MONITOR,
       BIGIP_OBJECT_RULE, BIGIP_OBJECT_DNS_POOL, BIGIP_OBJECT_WIDE_IP,
       BIGIP_OBJECT_DNS_SERVER_VIRTUAL, BIGIP_OBJECT_PROFILE,
       BIGIP_OBJECT_FIREWALL_POLICY, BIGIP_OBJECT_WAF_POLICY };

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
 * Reads fields of an object in an archive. The name must be a full path. If the archive
 * cannot establish all the fields, the read succeeds but has no value and no revision. Free
 * the result with bigip_archive_read_free().
 */
const bigip_archive_read *bigip_archive_read_object(
    const bigip_archive *archive, bigip_object_kind kind, const char *name,
    const char *const *fields, size_t field_count, char **error);

/** Read-only connection to a device. */
typedef struct bigip_session bigip_session;

/** Connection settings for SSH. All strings are necessary. */
typedef struct {
    const char *host; /**< Management address or DNS name. */
    const char *username; /**< SSH account. */
    const char *password; /**< SSH password. */
    const char *known_hosts; /**< Path of an OpenSSH known-hosts file. It must contain the host key. */
    uint16_t port; /**< Zero selects 22. */
} bigip_ssh_options;

/**
 * Makes a read-only tmsh session over SSH. The connection opens at the first read. The
 * library copies the options. Free the session with bigip_session_free().
 * See @ref c_tmsh_example for a full program.
 */
const bigip_session *bigip_session_open_ssh(const bigip_ssh_options *options, char **error);

/** Connection settings for HTTPS. Each request has a time limit of 30 seconds. */
typedef struct {
    const char *host; /**< Management address or DNS name. */
    const char *username; /**< BIG-IP account. */
    const char *password; /**< Account password. */
    uint16_t port; /**< Zero selects 443. */
    bool insecure; /**< True disables the validation of the server certificate. */
} bigip_rest_options;

/**
 * Opens a read-only iControl REST session and reads the identity of the device. Free the
 * session with bigip_session_free().
 */
const bigip_session *bigip_session_open_rest(const bigip_rest_options *options, char **error);

/**
 * @anchor tmsh_over_https_c
 * Opens a read-only session that runs tmsh through iControl REST. Free the session with
 * bigip_session_free(). See @ref c_tmsh_example.
 */
const bigip_session *bigip_session_open_tmsh_rest(const bigip_rest_options *options, char **error);

/** HTTP method for a route. Only methods that read are available. */
typedef uint32_t bigip_rest_method;
enum { BIGIP_REST_GET = 1, BIGIP_REST_HEAD, BIGIP_REST_OPTIONS };

/** One query parameter. */
typedef struct {
    const char *name; /**< Parameter name. */
    const char *value; /**< Value without URL encoding. */
} bigip_rest_query;

/** Request for a route in the v21 catalogue. An array can be NULL if its count is zero. */
typedef struct {
    const char *route; /**< Template of the route. */
    const char *const *parameters; /**< Values for the template segments, in path order and without URL encoding. */
    size_t parameter_count; /**< Number of values. */
    const bigip_rest_query *query; /**< Query parameters, in request order. */
    size_t query_count; /**< Number of query parameters. */
    bigip_rest_method method; /**< A BIGIP_REST_* constant. */
} bigip_rest_request;

/**
 * Returns the encoded path and query of a request. It does not connect to a device, and it
 * ignores the method. Free the target with bigip_parse_error_free().
 * See @ref c_rest_target_example for a full program.
 */
char *bigip_rest_request_target(const bigip_rest_request *request, char **error);

/** Bytes that belong to another object. */
typedef struct {
    const uint8_t *data; /**< NULL if the length is zero. */
    size_t length; /**< Number of bytes. */
} bigip_bytes;

/** Plan of a release. */
typedef struct bigip_release_plan bigip_release_plan;

/** Names and number of stages of a release plan. */
typedef struct {
    bigip_bytes application; /**< Application name. */
    bigip_bytes blue_revision; /**< Revision that serves traffic before the release. */
    bigip_bytes green_revision; /**< Revision that serves traffic after the release. */
    size_t stage_count; /**< Number of stages. */
} bigip_release_info;

/** Identity of an object in an estate. */
typedef struct {
    bigip_bytes authority; /**< Authority that owns the object. */
    bigip_bytes partition; /**< Partition that the authority recorded. */
    bigip_object_kind kind; /**< Object kind. */
    bigip_bytes name; /**< Name that the authority recorded. It is usually a full path. */
} bigip_plan_object;

/** One stage of a release plan. */
typedef struct {
    size_t number; /**< Number of the stage. The first is 1. */
    bool promotion; /**< True if the stage completes the change to green. */
    bigip_bytes estate_revision; /**< Revision of the estate after the stage. */
    size_t allocation_count; /**< Number of sites whose traffic changes. */
    size_t step_count; /**< Number of steps. */
} bigip_release_stage;

/** Change of traffic at one site. */
typedef struct {
    bigip_bytes site; /**< Site name. */
    bigip_plan_object ingress; /**< Listener whose traffic changes. */
    size_t before_count; /**< Targets before the stage. */
    size_t after_count; /**< Targets after the stage. */
} bigip_release_allocation;

/** Target and its share of traffic. */
typedef struct {
    bigip_plan_object object; /**< Traffic target. */
    uint16_t basis_points; /**< Share of traffic. 10,000 is all the traffic. */
} bigip_release_target;

/** One step of a stage. */
typedef struct {
    bigip_plan_object object; /**< Object to change. */
    bool activation; /**< True if the step sends traffic to the object. */
    size_t requires_count; /**< Number of objects that must be ready first. */
} bigip_release_step;

/**
 * @anchor plan_release_c
 * Plans a canary or blue/green release from a release document in JSON. It does not connect
 * to a device. Free the plan with bigip_release_plan_free().
 * See @ref c_rollout_example for a full program.
 */
const bigip_release_plan *bigip_plan_release(bigip_bytes document, char **error);

/** Frees a plan and its text. NULL is safe. */
void bigip_release_plan_free(const bigip_release_plan *plan);

/** Copies the names and the number of stages. */
bool bigip_release_plan_info(const bigip_release_plan *plan, bigip_release_info *output);

/** Copies one stage. The first index is 0. */
bool bigip_release_stage_at(const bigip_release_plan *plan, size_t stage_index, bigip_release_stage *output);

/** Copies the traffic change of one site. The sites are in name order. */
bool bigip_release_allocation_at(const bigip_release_plan *plan, size_t stage_index, size_t allocation_index,
                                 bigip_release_allocation *output);

/**
 * Copies one target of a traffic change. If `after` is false, it is a target from before
 * the stage.
 */
bool bigip_release_target_at(const bigip_release_plan *plan, size_t stage_index, size_t allocation_index,
                             bool after, size_t target_index, bigip_release_target *output);

/** Copies one step. Each step comes after the objects that it depends on. */
bool bigip_release_step_at(const bigip_release_plan *plan, size_t stage_index, size_t step_index,
                           bigip_release_step *output);

/** Copies the identity of one object that a step depends on. */
bool bigip_release_dependency_at(const bigip_release_plan *plan, size_t stage_index, size_t step_index,
                                 size_t dependency_index, bigip_plan_object *output);

/** Timing counters of one iRule. */
typedef struct bigip_rule_timing bigip_rule_timing;
/** Timing counters and the device that they came from. */
typedef struct bigip_timing_sample bigip_timing_sample;

/**
 * Result of a timing, connection or application read from a device.
 * BIGIP_READ_UNAUTHENTICATED means that the password of the account has expired. Only
 * bigip_apply_declared() has the result BIGIP_READ_BLOCKED. The same type name also holds the
 * state of an observation, which has its own BIGIP_READ_* constants.
 */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_OK = 0, BIGIP_READ_DRIVER_ERROR, BIGIP_READ_DENIED,
       BIGIP_READ_UNAUTHENTICATED, BIGIP_READ_WRONG_DEVICE, BIGIP_READ_BLOCKED };

/** Result of a timing read. */
typedef bigip_read_status bigip_timing_status;
enum { BIGIP_TIMING_OK = BIGIP_READ_OK, BIGIP_TIMING_DRIVER_ERROR = BIGIP_READ_DRIVER_ERROR,
       BIGIP_TIMING_DENIED = BIGIP_READ_DENIED, BIGIP_TIMING_UNAUTHENTICATED = BIGIP_READ_UNAUTHENTICATED,
       BIGIP_TIMING_WRONG_DEVICE = BIGIP_READ_WRONG_DEVICE };

/** Identity of a device. Its text belongs to the sample. */
typedef struct {
    bigip_bytes member; /**< Identity of the device. A manifest uses the same text for the writer. */
    bigip_bytes version; /**< Software version. */
    bigip_bytes build; /**< Software build. */
} bigip_read_device;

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
/** Frees a sample and its text. NULL is safe. */
void bigip_connection_sample_free(const bigip_connection_sample *sample);
/** Copies the device, the listener port and the number of connections. */
bool bigip_connection_sample_info(const bigip_connection_sample *sample, bigip_connection_info *output);
/** Copies one connection. */
bool bigip_connection_sample_row(
    const bigip_connection_sample *sample, size_t index, bigip_connection_row *output);

/**
 * One object of an application. The properties are a JSON object with the `name` of the
 * object, without a path, and its other REST properties. A field for a secret, such as
 * `password`, contains a token such as `{"secret": "name"}` and not a value.
 */
typedef struct {
    const char *kind; /**< REST kind, such as `tm:ltm:pool`. */
    const char *properties; /**< JSON object. */
    const char *settings; /**< JSON object with `fromData` or `serviceDiscovery`, or NULL. */
} bigip_declared_resource;

/** All the objects of one application of the Declarative API. */
typedef struct {
    const char *application; /**< Path of the application, such as `/Common/shop`. */
    const bigip_declared_resource *resources; /**< Objects. A new application needs at least one. */
    size_t resource_count; /**< Number of objects. */
    const char *settings; /**< JSON object with other fields of the application, or NULL. */
} bigip_declaration;

/** Request that a plan makes. BIGIP_DECLARED_UNCHANGED sends no request. */
typedef uint32_t bigip_declared_action;
enum { BIGIP_DECLARED_CREATE = 1, BIGIP_DECLARED_REPLACE, BIGIP_DECLARED_DELETE, BIGIP_DECLARED_UNCHANGED };

/** What a plan does to one object. */
typedef uint32_t bigip_declared_change_action;
enum { BIGIP_DECLARED_ADD = 1, BIGIP_DECLARED_UPDATE, BIGIP_DECLARED_REMOVE, BIGIP_DECLARED_KEEP };

/** Difference between two declarations of one application. */
typedef struct bigip_declared_plan bigip_declared_plan;

/** Application and request of a plan. */
typedef struct {
    bigip_bytes application; /**< Path of the application. */
    bigip_declared_action action; /**< Request that the plan makes. */
    size_t change_count; /**< Number of objects in the two declarations. */
} bigip_declared_plan_view;

/** Kind and name of an object in an application. */
typedef struct {
    bigip_bytes kind; /**< REST kind. */
    bigip_bytes name; /**< Name without a path. */
} bigip_declared_member;

/** What a plan does to one object. */
typedef struct {
    bigip_declared_member resource; /**< Object. */
    bigip_declared_change_action action; /**< What the plan does. */
    size_t property_count; /**< Number of properties that an update changes. */
} bigip_declared_change;

/** Fields of an error from a function for declared applications. */
typedef struct bigip_declared_failure bigip_declared_failure;

/**
 * Plans a creation (no previous declaration), a replacement, or a deletion (no desired
 * declaration). The previous declaration must be the one that made the application. The
 * function copies the declarations and does not connect to a device. Free the plan with
 * bigip_declared_plan_free(). The `failure` output is optional. It becomes NULL if there is no
 * error or the error has no fields. Free it with bigip_declared_failure_free(). See
 * @ref c_declared_example.
 */
const bigip_declared_plan *bigip_declared_plan_new(
    const bigip_declaration *previous, const bigip_declaration *desired, char **error,
    const bigip_declared_failure **failure);
/**
 * Returns the plan that goes back to the previous declaration. Free it with
 * bigip_declared_plan_free(). It is NULL if the plan deletes an application without objects,
 * because the device cannot create it again.
 */
const bigip_declared_plan *bigip_declared_plan_inverse(const bigip_declared_plan *plan);
/** Frees a plan. NULL is safe. */
void bigip_declared_plan_free(const bigip_declared_plan *plan);
/** Copies the application and the request. */
bool bigip_declared_plan_info(const bigip_declared_plan *plan, bigip_declared_plan_view *output);
/** Copies one change. The desired objects come first, and then the objects to remove. */
bool bigip_declared_plan_change(const bigip_declared_plan *plan, size_t index, bigip_declared_change *output);
/** Copies the name of one property that a change updates. */
bool bigip_declared_plan_property(const bigip_declared_plan *plan, size_t change_index, size_t property_index,
                                  bigip_bytes *output);

/** Paths of the applications on a device. */
typedef struct bigip_declared_list bigip_declared_list;

/** Device and number of applications of a list. */
typedef struct {
    bigip_read_device device; /**< Device that reported the applications. */
    size_t count; /**< Number of applications. */
} bigip_declared_list_view;

/**
 * Reads the path of each application of the Declarative API through an iControl REST
 * session. If the device changes during the read, the read fails. The result stays valid
 * after you free the session. Free it with bigip_declared_list_free(). The `status` output
 * is optional.
 */
const bigip_declared_list *bigip_session_declared_applications(
    const bigip_session *session, bigip_read_status *status, char **error);
/** Frees a list. NULL is safe. */
void bigip_declared_list_free(const bigip_declared_list *list);
/** Copies the device and the number of applications. */
bool bigip_declared_list_info(const bigip_declared_list *list, bigip_declared_list_view *output);
/** Copies the path of one application. */
bool bigip_declared_list_path(const bigip_declared_list *list, size_t index, bigip_bytes *output);

/** One application as a device reports it now. */
typedef struct bigip_declared_read bigip_declared_read;

/** Application of a read. It is not the declaration that made the application. */
typedef struct {
    bigip_read_device device; /**< Device that reported the application. */
    bigip_bytes application; /**< Path of the application. */
    bigip_bytes settings; /**< JSON object with the other fields, or empty if the application does not exist. */
    size_t resource_count; /**< Number of objects. They can include objects that the device made. */
    bool exists; /**< False if the device does not have the application. */
    bool incomplete; /**< The device could not list the objects. The driver read only the declared objects. */
} bigip_declared_read_view;

/** Object that the device reports. */
typedef struct {
    bigip_bytes kind; /**< REST kind. */
    bigip_bytes path; /**< Full path. */
    bigip_bytes properties; /**< JSON object. It includes defaults and read-only fields. */
} bigip_declared_object;

/**
 * Reads one application through an iControl REST session. The read succeeds also if the
 * application does not exist. Free the result with bigip_declared_read_free(). The `status`
 * output is optional.
 */
const bigip_declared_read *bigip_session_declared_application(
    const bigip_session *session, const char *application, bigip_read_status *status, char **error);
/** Frees a read. NULL is safe. */
void bigip_declared_read_free(const bigip_declared_read *read);
/** Copies the state of the application. */
bool bigip_declared_read_info(const bigip_declared_read *read, bigip_declared_read_view *output);
/** Copies one object. */
bool bigip_declared_read_resource(const bigip_declared_read *read, size_t index, bigip_declared_object *output);

/** Difference between a declaration and what a device reports. */
typedef struct bigip_declared_comparison bigip_declared_comparison;

/**
 * Number of rows in each part of a comparison. If all are zero and `incomplete` is false, the
 * read confirmed the declaration.
 */
typedef struct {
    size_t missing; /**< Declared objects that the device does not report. */
    size_t unexpected; /**< Reported objects that are not in the declaration. */
    size_t unconfirmed; /**< Declared properties that the read did not confirm. */
    bool incomplete; /**< The device could not list the objects. Thus `unexpected` is zero, but other objects can exist. */
} bigip_declared_comparison_view;

/**
 * Why a read did not confirm a property. The device ignores a property that it does not
 * know, and then the property is not reported. BIGIP_DECLARED_ADDITIONAL means that the read
 * has all the declared entries and also other entries. BIGIP_DECLARED_KEPT means that the
 * replacement omits the property, and the read still has the previous value.
 */
typedef uint32_t bigip_declared_doubt;
enum { BIGIP_DECLARED_NOT_REPORTED = 1, BIGIP_DECLARED_DIFFERENT, BIGIP_DECLARED_ADDITIONAL,
       BIGIP_DECLARED_KEPT };

/** Declared property that a read did not confirm. */
typedef struct {
    bigip_declared_member resource; /**< Object. */
    bigip_bytes property; /**< Name of the property. */
    bigip_declared_doubt doubt; /**< Reason. */
} bigip_declared_unconfirmed;

/** Copies the number of rows. */
bool bigip_declared_comparison_counts(const bigip_declared_comparison *comparison,
                                      bigip_declared_comparison_view *output);
/** Copies one missing object. */
bool bigip_declared_comparison_missing(const bigip_declared_comparison *comparison, size_t index,
                                       bigip_declared_member *output);
/** Copies one unexpected object. */
bool bigip_declared_comparison_unexpected(const bigip_declared_comparison *comparison, size_t index,
                                          bigip_declared_member *output);
/** Copies one unconfirmed property. */
bool bigip_declared_comparison_unconfirmed(const bigip_declared_comparison *comparison, size_t index,
                                           bigip_declared_unconfirmed *output);

/** What prevents a plan on a device. */
typedef struct bigip_declared_check bigip_declared_check;

/** Device and result of a check. */
typedef struct {
    bigip_read_device device; /**< Device that the check read. */
    size_t blocker_count; /**< Number of blockers. */
    bool ready; /**< True if nothing prevents the plan. */
} bigip_declared_check_view;

/**
 * Why a plan cannot run now. BIGIP_DECLARED_UNQUALIFIED means that no test has proved a
 * write on this device and build. BIGIP_DECLARED_MISSING_PARTITION means that the device
 * would make the partition, and keep it after a deletion. BIGIP_DECLARED_SECRET means that
 * an object uses a secret, and the driver cannot get its value. BIGIP_DECLARED_OTHER_WRITERS
 * means that the caller did not set `only_writer`. Zero is another reason.
 */
typedef uint32_t bigip_declared_reason;
enum { BIGIP_DECLARED_UNQUALIFIED = 1, BIGIP_DECLARED_EXISTS, BIGIP_DECLARED_ABSENT,
       BIGIP_DECLARED_MISSING_PARTITION, BIGIP_DECLARED_MISSING_RESOURCE, BIGIP_DECLARED_SECRET,
       BIGIP_DECLARED_OTHER_WRITERS };

/** Reason that prevents a plan. */
typedef struct {
    bigip_bytes message; /**< Message for a person. */
    bigip_bytes partition; /**< Partition, for BIGIP_DECLARED_MISSING_PARTITION. */
    bigip_declared_member resource; /**< Object, for a missing resource or a secret. */
    bigip_declared_reason reason; /**< Reason. */
} bigip_declared_blocker;

/**
 * Finds what prevents a plan, through an iControl REST session. It changes nothing. Free the
 * result with bigip_declared_check_free(). The `status` output is optional.
 */
const bigip_declared_check *bigip_session_check_declared(
    const bigip_session *session, const bigip_declared_plan *plan, bigip_read_status *status, char **error);
/** Frees a check and its comparison. NULL is safe. */
void bigip_declared_check_free(const bigip_declared_check *check);
/** Copies the device and the result. */
bool bigip_declared_check_info(const bigip_declared_check *check, bigip_declared_check_view *output);
/** Copies one blocker. */
bool bigip_declared_check_blocker(const bigip_declared_check *check, size_t index, bigip_declared_blocker *output);
/**
 * Returns the comparison of the previous declaration with the current application. It is
 * NULL if there is no previous declaration or the application does not exist. Do not free
 * it separately.
 */
const bigip_declared_comparison *bigip_declared_check_comparison(const bigip_declared_check *check);

/** Change that a device accepted. */
typedef struct bigip_declared_result bigip_declared_result;

/** Device, application and request of a change. */
typedef struct {
    bigip_read_device device; /**< Device that accepted the change. */
    bigip_bytes application; /**< Path of the application. */
    bigip_declared_action action; /**< Request that the device accepted. */
} bigip_declared_result_view;

/**
 * Checks a plan, sends its request, and compares the result with the declaration. A session
 * can only read, so this function makes its own connection. Set `only_writer` to true only if
 * nothing else changes the application or its objects until this function returns. No device is
 * qualified for a write yet. Thus a plan that needs a request always fails with the status
 * BIGIP_READ_BLOCKED, and sends nothing. Free the result with bigip_declared_result_free().
 * The `status` and `failure` outputs are optional. Free the failure with
 * bigip_declared_failure_free().
 */
const bigip_declared_result *bigip_apply_declared(
    const bigip_rest_options *options, const bigip_declared_plan *plan, bool only_writer,
    bigip_read_status *status, char **error, const bigip_declared_failure **failure);

/**
 * What goes wrong in a rehearsal. With BIGIP_DECLARED_REFUSE the device refuses the change. With
 * BIGIP_DECLARED_LOSE_RESPONSE it makes the change, and its response does not arrive.
 */
typedef uint32_t bigip_declared_fault;
enum { BIGIP_DECLARED_NO_FAULT = 0, BIGIP_DECLARED_REFUSE, BIGIP_DECLARED_LOSE_RESPONSE };

/**
 * Runs a plan on a device in memory, with the requests and checks of a real one. It does not
 * connect to a device. The device has the current declaration, or the previous declaration of the
 * plan if it is NULL. It accepts every declaration, so this does not prove that a BIG-IP device
 * does the same. The outputs are the same as those of bigip_apply_declared().
 */
const bigip_declared_result *bigip_declared_rehearse(
    const bigip_declared_plan *plan, const bigip_declaration *current, bigip_declared_fault fault,
    bigip_read_status *status, char **error, const bigip_declared_failure **failure);
/** Frees a result and its comparison. NULL is safe. */
void bigip_declared_result_free(const bigip_declared_result *result);
/** Copies the device, the application and the request. */
bool bigip_declared_result_info(const bigip_declared_result *result, bigip_declared_result_view *output);
/**
 * Returns the comparison of the desired declaration with the application after the request.
 * It is NULL after a deletion. Do not free it separately.
 */
const bigip_declared_comparison *bigip_declared_result_comparison(const bigip_declared_result *result);

/** Application from a saved response, and its difference from a declaration. */
typedef struct bigip_declared_compared bigip_declared_compared;

/**
 * Compares a declaration with the JSON body of a response that you saved. It does not connect to
 * a device. Free the result with bigip_declared_compared_free(). The `failure` output is
 * optional.
 */
const bigip_declared_compared *bigip_declared_compare(
    const bigip_declaration *declaration, bigip_bytes response, char **error,
    const bigip_declared_failure **failure);
/** Frees a compared application. NULL is safe. */
void bigip_declared_compared_free(const bigip_declared_compared *compared);
/** Returns the application. Its device is empty. Do not free it separately. */
const bigip_declared_read *bigip_declared_compared_application(const bigip_declared_compared *compared);
/** Returns the comparison. Do not free it separately. */
const bigip_declared_comparison *bigip_declared_compared_comparison(const bigip_declared_compared *compared);

/** Why a declaration or a plan is not valid. Zero means that the failure is for a change. */
typedef uint32_t bigip_declaration_reason;
enum { BIGIP_DECLARATION_PATH = 1, BIGIP_DECLARATION_KIND, BIGIP_DECLARATION_RESPONSE_KIND,
       BIGIP_DECLARATION_PROPERTIES, BIGIP_DECLARATION_NAME, BIGIP_DECLARATION_READ_ONLY,
       BIGIP_DECLARATION_PARTITION, BIGIP_DECLARATION_SECRET, BIGIP_DECLARATION_DUPLICATE,
       BIGIP_DECLARATION_SETTING, BIGIP_DECLARATION_NO_DECLARATION, BIGIP_DECLARATION_APPLICATIONS,
       BIGIP_DECLARATION_SETTINGS, BIGIP_DECLARATION_NO_RESOURCES };

/**
 * What a failed change did. BIGIP_DECLARED_REFUSED means that a read shows the same application.
 * After BIGIP_DECLARED_UNCERTAIN, read the application before you do anything else. Zero means
 * that the failure is for a declaration.
 */
typedef uint32_t bigip_declared_outcome;
enum { BIGIP_DECLARED_BLOCKED = 1, BIGIP_DECLARED_REFUSED, BIGIP_DECLARED_UNCERTAIN, BIGIP_DECLARED_NOT_SENT };

/** How far the request of a failed change came. Zero means that the failure is for a declaration. */
typedef uint32_t bigip_declared_delivery;
enum { BIGIP_DELIVERY_NOT_SENT = 1, BIGIP_DELIVERY_MAYBE_DELIVERED, BIGIP_DELIVERY_ANSWERED };

/** Fields of an error. */
typedef struct {
    bigip_bytes application; /**< Path of the application of a change, or empty if nothing was sent. */
    size_t field_count; /**< Number of fields of a declaration error. */
    size_t blocker_count; /**< Number of blockers, for BIGIP_DECLARED_BLOCKED. */
    bigip_declaration_reason reason; /**< Reason for a declaration error. */
    bigip_declared_outcome outcome; /**< Outcome of a change. */
    bigip_declared_delivery delivery; /**< How far the request came. */
} bigip_declared_failure_view;

/** Value that the reason refers to, such as `kind`, `name` or `property`. It is never a secret. */
typedef struct {
    bigip_bytes name; /**< Name of the field. */
    bigip_bytes value; /**< Value of the field. */
} bigip_declared_field;

/** Frees a failure. NULL is safe. */
void bigip_declared_failure_free(const bigip_declared_failure *failure);
/** Copies the reason or the outcome. */
bool bigip_declared_failure_info(const bigip_declared_failure *failure, bigip_declared_failure_view *output);
/** Copies one field of a declaration error. */
bool bigip_declared_failure_field(const bigip_declared_failure *failure, size_t index, bigip_declared_field *output);
/** Copies one reason that prevented a change. */
bool bigip_declared_failure_blocker(const bigip_declared_failure *failure, size_t index,
                                    bigip_declared_blocker *output);
/**
 * Returns the application after BIGIP_DECLARED_UNCERTAIN. It is NULL if the application does not
 * exist or the read failed. Its device is empty. Do not free it separately.
 */
const bigip_declared_read *bigip_declared_failure_observed(const bigip_declared_failure *failure);

/** One HTTP header. Its bytes belong to the response. */
typedef struct {
    bigip_bytes name; /**< Header name. */
    bigip_bytes value; /**< Value of the header, as the device sent it. */
} bigip_rest_header;

/** HTTP reply from a device. */
typedef struct bigip_rest_response bigip_rest_response;

/**
 * @anchor inspect_rest_c
 * Sends a read-only request to a route in the catalogue. An HTTP error status is also a
 * response. The function returns NULL if the request is not valid, the transport fails or
 * the device has the wrong identity. Free the response with bigip_rest_response_free().
 * See @ref c_rest_example for a full program.
 */
const bigip_rest_response *bigip_session_inspect_rest(
    const bigip_session *session, const bigip_rest_request *request, char **error);

/** Frees a response and its bytes. NULL is safe. */
void bigip_rest_response_free(const bigip_rest_response *response);

/** Returns the HTTP status, or zero for NULL. */
uint16_t bigip_rest_response_status(const bigip_rest_response *response);

/** Returns the original bytes of the body. */
bigip_bytes bigip_rest_response_body(const bigip_rest_response *response);

/** Returns the number of headers. A name that occurs more than once counts each time. */
size_t bigip_rest_response_header_count(const bigip_rest_response *response);

/** Copies one header. */
bool bigip_rest_response_header(const bigip_rest_response *response, size_t index, bigip_rest_header *header);

/** Closes a session. Read results and samples stay valid. NULL is safe. */
void bigip_session_free(const bigip_session *session);

/**
 * @anchor tmsh_read_c
 * Reads fields of an object on a device. The name must be a full path. A read that succeeds
 * can have the state BIGIP_READ_UNKNOWN, thus examine bigip_read_state(). Free the result
 * with bigip_archive_read_free().
 */
const bigip_archive_read *bigip_session_read_object(
    const bigip_session *session, bigip_object_kind kind, const char *name,
    const char *const *fields, size_t field_count, char **error);

/**
 * State of an observation. BIGIP_READ_VERSIONED_ABSENT is absence with a revision from the
 * authority. No driver reports absence: if it does not find an object, the state is
 * BIGIP_READ_UNKNOWN or the read fails. BIGIP_READ_INVALID is the state of a NULL result.
 */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_INVALID = 0, BIGIP_READ_UNKNOWN, BIGIP_READ_PRESENT,
       BIGIP_READ_ABSENT, BIGIP_READ_VERSIONED_ABSENT };

/** Estate preview. */
typedef struct bigip_estate_preview bigip_estate_preview;

/** Action that a step must do to the observed object. */
typedef uint32_t bigip_preview_action;
enum { BIGIP_PREVIEW_CREATE = 1, BIGIP_PREVIEW_UPDATE, BIGIP_PREVIEW_ALREADY_SATISFIED, BIGIP_PREVIEW_BLOCKED };

/** One step of an estate preview. */
typedef struct {
    bigip_plan_object object; /**< Object to change. */
    bigip_preview_action action; /**< Action that is necessary. */
    bool activation; /**< True if the step sends traffic to the object. */
    size_t requires_count; /**< Number of objects that must be ready first. */
    bigip_bytes reason; /**< Reason why the step is blocked, or empty. */
} bigip_preview_step;

/**
 * @anchor fixture_preview_c
 * Compares the manifest and the observations of a fixture document in JSON. It does not
 * connect to a device. Free the preview with bigip_fixture_preview_free(). See
 * @ref c_estate_example.
 */
const bigip_estate_preview *bigip_fixture_preview(bigip_bytes document, char **error);

/** Reader for one authority. Set the session or the archive, but not the two. */
typedef struct {
    bigip_bytes authority; /**< Name of the authority in the manifest. */
    const bigip_session *session; /**< Open session, or NULL. */
    const bigip_archive *archive; /**< Open archive, or NULL. */
} bigip_estate_reader;

/** Read that failed during a preview. */
typedef struct {
    bigip_plan_object object; /**< Object that the library did not read. */
    bigip_bytes message; /**< Failure, as text for people. */
    bigip_bytes classification; /**< Class of the reply from the device, or empty. */
    bigip_bytes delivery; /**< What is known about the delivery of the request, or empty. */
} bigip_preview_diagnostic;

/**
 * @anchor estate_preview_readers_c
 * Compares an estate manifest in JSON with the readers of its authorities. No reader reports
 * an owner or proves absence. Thus an object that differs or does not exist is blocked.
 * Keep the readers open during the call. The preview stays valid after you free them. Free it with
 * bigip_fixture_preview_free(). See @ref c_estate_readers_example.
 */
const bigip_estate_preview *bigip_estate_preview_readers(bigip_bytes manifest,
    const bigip_estate_reader *readers, size_t count, char **error);

/** Copies the number of reads that failed. */
bool bigip_estate_preview_diagnostic_count(const bigip_estate_preview *preview, size_t *output);

/** Copies one failed read. The first index is 0. */
bool bigip_estate_preview_diagnostic_at(const bigip_estate_preview *preview, size_t index,
                                      bigip_preview_diagnostic *output);

/** Frees a preview and its text. NULL is safe. */
void bigip_fixture_preview_free(const bigip_estate_preview *preview);

/** Copies the number of steps. */
bool bigip_fixture_preview_count(const bigip_estate_preview *preview, size_t *output);

/** Copies one step. Each step comes after the objects that it depends on. */
bool bigip_fixture_preview_at(const bigip_estate_preview *preview, size_t index, bigip_preview_step *output);

/** Copies the identity of one object that a step depends on. */
bool bigip_fixture_preview_dependency_at(const bigip_estate_preview *preview, size_t index,
                                          size_t dependency, bigip_plan_object *output);

/** Result of the checks before a fixture deployment. */
typedef struct bigip_fixture_check bigip_fixture_check;
/** Result of a fixture deployment. */
typedef struct bigip_fixture_outcome bigip_fixture_outcome;

/** One reason why a deployment is not safe. */
typedef struct {
    bigip_plan_object object; /**< Object with the problem, if has_object is true. */
    bool has_object; /**< False if the reason applies to the full estate. */
    bigip_bytes reason; /**< Reason, as text for people. */
} bigip_fixture_blocker;

/**
 * Phase that the transaction reached. BIGIP_FIXTURE_ROLLBACK means that the rollback is not
 * complete.
 */
typedef uint32_t bigip_fixture_mode;
enum { BIGIP_FIXTURE_APPLY = 1, BIGIP_FIXTURE_ROLLBACK, BIGIP_FIXTURE_COMPLETE, BIGIP_FIXTURE_ROLLED_BACK };

/** Phase, failure and number of records of a fixture deployment. */
typedef struct {
    bigip_fixture_mode mode; /**< Phase that the transaction reached. */
    bigip_bytes failure; /**< Failure, or empty. */
    size_t write_count; /**< Number of writes that the transaction tried. */
    size_t pending_count; /**< Number of objects that the rollback did not put back. */
    size_t observation_count; /**< Number of final observations. */
} bigip_fixture_info;

/** One write that the transaction tried. */
typedef struct {
    bigip_plan_object object; /**< Object to change. */
    bool restoring; /**< True if the write puts back an earlier state. */
    bool applied; /**< False if the fixture refused the write. */
} bigip_fixture_receipt;

/** Final state of one object in the fixture. */
typedef struct {
    bigip_plan_object object; /**< Object. */
    bigip_read_status state; /**< State of the observation. See BIGIP_READ_UNKNOWN. */
    bigip_bytes revision; /**< Revision, or empty. */
    bigip_bytes owner; /**< Owner, if has_owner is true. */
    bool has_owner; /**< True if the observation names an owner. */
    bool restorable; /**< True if the configuration is sufficient to put the object back. */
    bigip_bytes configuration_json; /**< JSON configuration of an object that is present. */
} bigip_fixture_observation;

/**
 * @anchor fixture_preflight_c
 * Examines each change of a fixture and its inverse. It does not apply them. A check with
 * blockers is also a success. Free the check with bigip_fixture_check_free().
 * See @ref c_estate_example for a full program.
 */
const bigip_fixture_check *bigip_fixture_preflight(bigip_bytes document, char **error);

/** Frees a check and its text. NULL is safe. */
void bigip_fixture_check_free(const bigip_fixture_check *check);

/** Copies the number of blockers. Zero means that the deployment can run. */
bool bigip_fixture_blocker_count(const bigip_fixture_check *check, size_t *output);

/** Copies one blocker. */
bool bigip_fixture_blocker_at(const bigip_fixture_check *check, size_t index, bigip_fixture_blocker *output);

/**
 * @anchor fixture_rehearse_c
 * Runs a deployment in memory, and its rollback after a failure. It returns NULL if the
 * document is not valid. If the checks find a blocker, the outcome has the mode
 * BIGIP_FIXTURE_ROLLED_BACK, a failure and no writes. Free the outcome with
 * bigip_fixture_outcome_free().
 * See @ref c_estate_example for a full program.
 */
const bigip_fixture_outcome *bigip_fixture_rehearse(bigip_bytes document, char **error);

/** Frees an outcome and its text. NULL is safe. */
void bigip_fixture_outcome_free(const bigip_fixture_outcome *outcome);

/** Copies the phase, the failure and the number of records. */
bool bigip_fixture_outcome_info(const bigip_fixture_outcome *outcome, bigip_fixture_info *output);

/** Copies one write, in the order that the transaction tried them. */
bool bigip_fixture_write_at(const bigip_fixture_outcome *outcome, size_t index, bigip_fixture_receipt *output);

/** Copies the identity of one object that the rollback did not put back. */
bool bigip_fixture_pending_at(const bigip_fixture_outcome *outcome, size_t index, bigip_plan_object *output);

/** Copies the final state of one object. */
bool bigip_fixture_observation_at(const bigip_fixture_outcome *outcome, size_t index, bigip_fixture_observation *output);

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

/**
 * Says which secret a field uses, without its value. In the JSON of a manifest, write
 * `{"secret": "checkout-probe"}` in place of the value. The other fields have the same names.
 */
typedef struct {
    const char *secret; /**< Name of the secret, or its location if there is a source. */
    const char *source; /**< Name of the source with the location, or NULL. */
    const char *version; /**< Version of the secret. NULL lets the store select it. */
} bigip_secret_token;

/** Why a secret is not available, or why it is not on the device. */
typedef uint32_t bigip_secret_reason;
enum {
    BIGIP_SECRET_OK = 0, /**< The function succeeded. */
    BIGIP_SECRET_UNKNOWN, /**< The map has no secret with this name. */
    BIGIP_SECRET_UNKNOWN_SOURCE, /**< The map has no source with this name. */
    BIGIP_SECRET_NOT_ALLOWED, /**< The source does not permit this application to use this location. */
    BIGIP_SECRET_INVALID_LOCATION, /**< The location has an empty, `.` or `..` part. */
    BIGIP_SECRET_INVALID_TOKEN, /**< The token has text that is not permitted. */
    BIGIP_SECRET_NO_RESOLVER, /**< The writer has no resolver, or the agent has none for the kind of the source. */
    BIGIP_SECRET_NOT_FOUND, /**< The resolver does not have the secret. */
    BIGIP_SECRET_RESOLVER_FAILED, /**< The resolver failed. */
    BIGIP_SECRET_INVALID_VALUE, /**< The value is empty, is not text or starts with `$M$`. */
    BIGIP_SECRET_NOT_WRITTEN, /**< The writer did not send the change, for example because there is no such object. */
    BIGIP_SECRET_REFUSED, /**< The device refused the change. */
    BIGIP_SECRET_UNCERTAIN, /**< The device possibly has the value. Read the object before you write again. */
    BIGIP_SECRET_UNCONFIRMED, /**< The device accepted the value, but the read after the write failed. */
    BIGIP_SECRET_NOT_ENCRYPTED, /**< The device shows the value as clear text. Replace the secret at its source. */
    BIGIP_SECRET_INVALID_ARGUMENT /**< An argument is NULL or is not correct. */
};

/** Returns the name of a reason, such as `not_allowed`, or NULL. Do not free it. */
const char *bigip_secret_reason_name(bigip_secret_reason reason);

/** Value of one secret. */
typedef struct bigip_secret_value bigip_secret_value;

/** Returns the bytes of a secret. They have no NUL byte at the end. */
bigip_bytes bigip_secret_value_bytes(const bigip_secret_value *value);

/** Overwrites the secret and frees its memory. NULL is safe. */
void bigip_secret_value_free(const bigip_secret_value *value);

/** Setting of a source, such as its address or its role. */
typedef struct {
    const char *name; /**< Name of the field in the map. */
    const char *value; /**< Value as text. */
} bigip_secret_setting;

/**
 * What a resolver needs to get one secret. Without a map, the location is the text of the token,
 * and the kind, the application and the settings are empty.
 */
typedef struct {
    const char *source; /**< Name of the source in the token or in the map, or empty text. */
    const char *kind; /**< Kind of the source in the map, such as `vault`. */
    const char *location; /**< Where the secret is, such as its path in a store or its name. */
    const char *version; /**< Version to get. NULL lets the store select it. */
    const char *application; /**< Application that uses the secret. */
    const bigip_secret_setting *settings; /**< Other fields of the source, in lexical order. */
    size_t setting_count; /**< Number of settings. */
} bigip_secret_lookup;

/** Returns the value of a setting, or NULL if the source does not have it. */
const char *bigip_secret_lookup_setting(const bigip_secret_lookup *lookup, const char *name);

/**
 * Gets secrets from one place, such as a store or a file. Give it to a writer, an agent or a
 * chain. They share the resolver, so you can free your pointer immediately after the call. If
 * more than one thread uses a resolver from bigip_secret_resolver_new(), its function must permit
 * this.
 */
typedef struct bigip_secret_resolver bigip_secret_resolver;

/** Place for the value that a function gives. It is valid only during the call of the function. */
typedef struct bigip_secret_answer bigip_secret_answer;

/**
 * Copies a secret into memory that the library overwrites before it frees it. Overwrite your
 * own copy. Returns false if an argument is not correct.
 */
bool bigip_secret_answer_set(bigip_secret_answer *answer, const void *data, size_t length);

/**
 * Gets one secret from your store. There are three answers:
 *
 * - The store has the secret: give the value to bigip_secret_answer_set(), and return true.
 * - The store does not have the secret: return true, and set no value. A chain then asks the next
 *   resolver.
 * - The store cannot answer: return false.
 *
 * The library calls the function one time for each secret, in the thread that asks for it. The
 * lookup is valid only during the call. Use a time limit for each request to the store. A C++
 * exception or longjmp() must not leave the function.
 */
typedef bool (*bigip_secret_resolver_function)(void *context, const bigip_secret_lookup *lookup,
                                               bigip_secret_answer *answer);

/**
 * @anchor secret_resolver_c
 * Makes a resolver from your function.
 * @param resolve Gets one secret.
 * @param context First argument of the function. It can be NULL.
 * @param release Frees the context after its last use, or NULL. The library calls it when you
 *     free the resolver and each object that shares it, in the thread that frees the last one.
 * @param error Optional output for a message.
 * @return Resolver to free with bigip_secret_resolver_free(), or NULL. After a failure, the
 *     context is still yours.
 *
 * See @ref c_write_secret_example for a full program.
 */
const bigip_secret_resolver *bigip_secret_resolver_new(bigip_secret_resolver_function resolve, void *context,
                                                       void (*release)(void *context), char **error);

/**
 * Makes a resolver for the environment variables of the program. The secret `checkout-probe` is in
 * `CHECKOUT_PROBE`, and `kv/shop/api#key` is in `KV_SHOP_API_KEY`. The prefix, such as `SHOP_`,
 * goes in front of each name, and can be NULL. Use one if a person that you do not trust can
 * write the tokens. Free the resolver with bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_resolver_env(const char *prefix, char **error);

/**
 * Makes a resolver for a `.env` file, with the same names as bigip_secret_resolver_env(). It reads
 * the file for each secret. Make sure that only your account can read the file. Free the resolver
 * with bigip_secret_resolver_free().
 *
 * A line is `NAME=value`, also after `export`. A `#` starts a comment at the start of a line or
 * after a space. Text between single quotes is used as it is. Text between double quotes can have
 * a backslash before `n`, `r`, `t`, `$`, a double quote or a backslash. A `$` has no special
 * meaning, and a value is always on one line. The last line with a name wins.
 */
const bigip_secret_resolver *bigip_secret_resolver_dotenv(const char *path, const char *prefix, char **error);

/**
 * Makes a resolver for a file with one `name=value` on each line. The name is the exact text of
 * the token. The value is all the text after the first `=`, without the spaces at its start and
 * end. Quotes have no special meaning. The last line with a name wins. The resolver reads the file
 * for each secret. Make sure that only your account can read it. Free the resolver with
 * bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_resolver_key_value(const char *path, char **error);

/**
 * Makes a resolver for the arguments of main(). It copies the secrets and ignores `argv[0]`. An
 * argument is `--secret NAME=VALUE` or `--secret=NAME=VALUE`, and the name is the exact text of
 * the token. The last argument with a name wins, and `--` ends the arguments that this reads. Free
 * the resolver with bigip_secret_resolver_free().
 *
 * Other users of the computer can see the arguments of a program, so use this only for a test.
 */
const bigip_secret_resolver *bigip_secret_resolver_arguments(int argc, char *const *argv, char **error);

/**
 * Makes a resolver that asks other resolvers in order, and gives the first value. It asks the next
 * one only if a resolver does not have the secret. A resolver that fails stops the search, because
 * the next one can have an old value. Free the chain with bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_resolver_chain(const bigip_secret_resolver *const *resolvers,
                                                         size_t count, char **error);

/** Frees a resolver. An object that shares it can continue to use it. NULL is safe. */
void bigip_secret_resolver_free(const bigip_secret_resolver *resolver);

/**
 * Asks a resolver for one secret, and returns its answer without a check of the value. The reason
 * is optional. If a built-in resolver fails, the message has its cause, such as the number of an
 * incorrect line. Use this in your own resolver. Free the value with bigip_secret_value_free().
 */
const bigip_secret_value *bigip_secret_resolver_resolve(const bigip_secret_resolver *resolver,
    const bigip_secret_lookup *lookup, bigip_secret_reason *reason, char **error);

/**
 * Gets the value of a token as a writer does. It refuses a value that BIG-IP would not read as a
 * secret. Use this if your program sends secrets to the device itself. The reason is optional.
 * Free the value with bigip_secret_value_free() immediately after the request.
 */
const bigip_secret_value *bigip_secret_resolver_get(const bigip_secret_resolver *resolver,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/**
 * Connection that can change a device. It is not a bigip_session, which can only read. Only the
 * writer has the secret resolver.
 */
typedef struct bigip_writer bigip_writer;

/**
 * Opens an iControl REST connection that can write, and reads the identity of the device. The
 * library copies the options.
 * @param options Connection settings. The value of a secret goes to the device in the body of an
 *     HTTPS request, so use `insecure` only for a test.
 * @param secrets Resolver for the secrets that this connection writes, or NULL.
 * @param error Optional output for a message.
 * @return Writer to free with bigip_writer_free(), or NULL.
 */
const bigip_writer *bigip_writer_open_rest(const bigip_rest_options *options,
                                           const bigip_secret_resolver *secrets, char **error);

/**
 * Makes a writer that runs tmsh over SSH. The connection opens at the first write. The value of a
 * secret goes to the standard input of tmsh, and never in a command.
 * @param options Connection settings. The library copies them.
 * @param secrets Resolver for the secrets that this connection writes, or NULL.
 * @param error Optional output for a message.
 * @return Writer to free with bigip_writer_free(), or NULL.
 */
const bigip_writer *bigip_writer_open_ssh(const bigip_ssh_options *options,
                                          const bigip_secret_resolver *secrets, char **error);

/**
 * iControl REST request that your driver sends. It is valid only during the call of the function.
 * The body can contain the value of a secret, so do not write it to a log.
 */
typedef struct {
    const char *method; /**< HTTP method, such as `GET`. */
    const char *target; /**< Path and query, without the host. */
    const bigip_rest_header *headers; /**< Headers. They have no credentials. */
    size_t header_count; /**< Number of headers. */
    bigip_bytes body; /**< Body. It is empty for a read. */
} bigip_rest_message;

/** Place for the answer that a driver gives. It is valid only during the call of the function. */
typedef struct bigip_rest_answer bigip_rest_answer;

/** Sets the HTTP status, which is necessary. Returns false if it is not from 100 to 999. */
bool bigip_rest_answer_set_status(bigip_rest_answer *answer, uint16_t status);

/** Copies one header. A name can occur more than once. Returns false if the header is not valid. */
bool bigip_rest_answer_add_header(bigip_rest_answer *answer, const char *name, const char *value);

/** Copies bytes to the end of the body. Returns false if an argument is not correct. */
bool bigip_rest_answer_add_body(bigip_rest_answer *answer, const void *data, size_t length);

/**
 * Sends one request one time with your HTTP client, and gives the answer. There are two results:
 *
 * - The device answered, with any status: give the answer to the functions above, and return true.
 * - There is no answer: return false. The library then reports that the result is not known.
 *
 * Add the credentials and a time limit, and do not follow a redirect. The library calls the function
 * in the thread that uses the session or the writer. A C++ exception or longjmp() must not leave the
 * function.
 */
typedef bool (*bigip_rest_driver_function)(void *context, const bigip_rest_message *request,
                                           bigip_rest_answer *answer);

/**
 * iControl REST driver that you write. Give it to a session or a writer. They share the driver, so
 * you can free your pointer immediately after the call. If more than one thread uses them, the
 * function must permit this.
 */
typedef struct bigip_rest_driver bigip_rest_driver;

/**
 * @anchor rest_driver_c
 * Makes a driver from your function. The library makes each request, and decodes and checks each
 * answer.
 * @param send Sends one request.
 * @param context First argument of the function. It can be NULL.
 * @param release Frees the context after its last use, or NULL. The library calls it when you
 *     free the driver and each object that shares it, in the thread that frees the last one.
 * @param error Optional output for a message.
 * @return Driver to free with bigip_rest_driver_free(), or NULL. After a failure, the context is
 *     still yours.
 *
 * See @ref c_driver_example for a full program.
 */
const bigip_rest_driver *bigip_rest_driver_new(bigip_rest_driver_function send, void *context,
                                               void (*release)(void *context), char **error);

/** Frees a driver. An object that shares it can continue to use it. NULL is safe. */
void bigip_rest_driver_free(const bigip_rest_driver *driver);

/**
 * Records whether your function verifies the certificate of the appliance. The library sends a
 * request with a secret only through a driver that does, because another host could read it. A new
 * driver does not. NULL is safe.
 * @param driver Driver.
 * @param verifies True if your function verifies the certificate, or the appliance is in this process.
 */
void bigip_rest_driver_set_verifies_tls(const bigip_rest_driver *driver, bool verifies);

/**
 * Runs one request of the binding protocol over your driver, in this process. It is for a binding in
 * another language, which already has its own types for the reply.
 * @param driver Driver.
 * @param request JSON request, as for bigip_invoke(), but the `input` has no `driver`. The operation
 *     must be for one device. `declared_apply` and the operations of an estate need a driver of the
 *     library. The request can contain the value of a secret, so overwrite it after the call.
 * @return JSON reply, which also has each error. Free it with bigip_parse_error_free(). NULL if an
 *     argument is NULL or the library has a fault.
 */
char *bigip_rest_driver_invoke(const bigip_rest_driver *driver, const char *request);

/**
 * Opens a read-only session that uses your driver, and reads the identity of the device. Free the
 * session with bigip_session_free().
 */
const bigip_session *bigip_session_open_driver(const bigip_rest_driver *driver, char **error);

/**
 * Opens a writer that uses your driver, and reads the identity of the device.
 * @param driver Driver.
 * @param secrets Resolver for the secrets that this connection writes, or NULL. The library puts the
 *     value in the body of the request.
 * @param error Optional output for a message.
 * @return Writer to free with bigip_writer_free(), or NULL.
 */
const bigip_writer *bigip_writer_open_driver(const bigip_rest_driver *driver,
                                             const bigip_secret_resolver *secrets, char **error);

/** Frees a writer. NULL is safe. */
void bigip_writer_free(const bigip_writer *writer);

/** Field for a secret in an object that exists. All strings are necessary. */
typedef struct {
    const char *component; /**< Type of the object in tmsh, such as `ltm monitor http`. */
    const char *object; /**< Full path of the object, such as `/Common/probe`. */
    const char *field; /**< Name of the field in REST or in tmsh, such as `password`. */
} bigip_secret_field;

/**
 * How a device shows a field after the write. BIGIP_SECRET_STATE_ENCRYPTED means that it shows
 * text that it encrypted with its master key. BIGIP_SECRET_STATE_NOT_SHOWN means that it accepted
 * the change, but does not show the field. REST also ignores a field that the object does not
 * have, so examine the name of the field. Zero means that the write failed.
 */
typedef uint32_t bigip_secret_state;
enum { BIGIP_SECRET_STATE_ENCRYPTED = 1, BIGIP_SECRET_STATE_NOT_SHOWN };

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

/**
 * Kind of an argument. An argument in a block is between a BIGIP_TMSH_BEGIN and a
 * BIGIP_TMSH_END, which tmsh writes as braces.
 */
typedef uint32_t bigip_tmsh_argument_kind;
enum { BIGIP_TMSH_WORD = 1, BIGIP_TMSH_BEGIN, BIGIP_TMSH_END, BIGIP_TMSH_SECRET };

/**
 * One part of a tmsh request after the component and the name. The library puts the necessary
 * quotes around a word, so a word is always one value, also if it contains a space or a brace.
 */
typedef struct {
    bigip_tmsh_argument_kind kind; /**< Kind of the argument. */
    const char *word; /**< Name, option or value, for BIGIP_TMSH_WORD. */
    const bigip_secret_token *token; /**< Secret after an option such as `password`, for BIGIP_TMSH_SECRET. */
} bigip_tmsh_argument;

/** What a query reads: the configuration, the state or the manual page of a component. */
typedef uint32_t bigip_tmsh_action;
enum { BIGIP_TMSH_LIST = 1, BIGIP_TMSH_SHOW, BIGIP_TMSH_HELP };

/**
 * Read of one tmsh component. Without a name and a pattern, it reads the objects in all folders.
 * If `name` has `*`, `?`, `[` or `]`, the library refuses it. Use `pattern` for that.
 */
typedef struct {
    bigip_tmsh_action action; /**< What to read. */
    const char *component; /**< Component such as `ltm pool`, a module such as `ltm`, or `/` for all modules. */
    const char *folder; /**< Full path of the folder to read, with the folders below it. NULL means all folders. */
    const char *name; /**< Name or full path of one object, or NULL. */
    const char *pattern; /**< Pattern for names, such as `/Common/web*`, or NULL. */
    const bigip_tmsh_argument *arguments; /**< Arguments, such as a property, or NULL if the count is zero. */
    size_t argument_count; /**< Number of arguments. */
    bool without_defaults; /**< Leave out each setting that has its default value. */
} bigip_tmsh_query;

/** Verb that changes a device. The device decides if a component accepts it. */
typedef uint32_t bigip_tmsh_verb;
enum { BIGIP_TMSH_CP = 1, BIGIP_TMSH_CREATE, BIGIP_TMSH_DELETE, BIGIP_TMSH_GENERATE, BIGIP_TMSH_INSTALL,
       BIGIP_TMSH_LOAD, BIGIP_TMSH_MODIFY, BIGIP_TMSH_MV, BIGIP_TMSH_PUBLISH, BIGIP_TMSH_RESET_STATS,
       BIGIP_TMSH_RESTART, BIGIP_TMSH_REVOKE, BIGIP_TMSH_RUN, BIGIP_TMSH_SAVE, BIGIP_TMSH_SEND_MAIL,
       BIGIP_TMSH_START, BIGIP_TMSH_STOP, BIGIP_TMSH_UNINSTALL,
       BIGIP_TMSH_REBOOT, /**< Restarts the device. It has no component. */
       BIGIP_TMSH_SHUTDOWN, /**< Stops the device. It has no component. */
       BIGIP_TMSH_SAVE_TO_FILE /**< Writes the output of `query` to `file` on the device. It has no component. */ };

/** One tmsh command that can change a device. Set the members that a verb does not use to NULL. */
typedef struct {
    bigip_tmsh_verb verb; /**< Verb. */
    const char *component; /**< Component, such as `ltm pool`. */
    const char *name; /**< Name or full path of one object, or NULL. */
    const char *pattern; /**< Pattern for the names of **all** the objects to change, or NULL. */
    const bigip_tmsh_argument *arguments; /**< Arguments, or NULL if the count is zero. */
    size_t argument_count; /**< Number of arguments. */
    const bigip_tmsh_query *query; /**< Read for BIGIP_TMSH_SAVE_TO_FILE. */
    const char *file; /**< Name of a new file in `/shared`, for BIGIP_TMSH_SAVE_TO_FILE. */
} bigip_tmsh_command;

/** Output of tmsh. */
typedef struct bigip_tmsh_output bigip_tmsh_output;

/** Parts of an output. */
typedef struct {
    bigip_bytes text; /**< Text as tmsh wrote it. After a query, it has no warnings. */
    size_t warning_count; /**< Number of warnings, for example that a component is deprecated. */
    size_t option_count; /**< Number of options that the library added and the component accepted. */
    size_t entry_count; /**< Number of objects. */
    bool has_entries; /**< False if the text is a table or other text, and not a list of objects. */
} bigip_tmsh_output_view;

/** One object in an output. */
typedef struct {
    bigip_bytes header; /**< Text before the brace, such as `ltm pool web`. */
    bigip_bytes name; /**< Name with its folder. It is empty if the object has no name. */
    bigip_bytes body; /**< Text in the braces. For an iRule, this is its source. */
    size_t setting_count; /**< Number of settings in the body. The source of an iRule has no settings. */
} bigip_tmsh_entry;

/** One setting of an object, as tmsh writes it. */
typedef struct {
    bigip_bytes name; /**< Name of the setting. */
    bigip_bytes value; /**< Value. A list or a group has its braces. */
} bigip_tmsh_setting;

/**
 * Reads any tmsh component: its configuration, its state or its manual page. The session can use
 * SSH, iControl REST or your own driver. An archive has no tmsh.
 * See the @ref c_tmsh_change_example "C tmsh example".
 * @param session Open session.
 * @param query What to read. It cannot have a secret.
 * @param error Optional output for a message.
 * @return Output to free with bigip_tmsh_output_free(), or NULL.
 */
const bigip_tmsh_output *bigip_session_tmsh(const bigip_session *session, const bigip_tmsh_query *query,
                                            char **error);
/**
 * Reads through a connection that can also change the device. See bigip_session_tmsh().
 * @param writer Connection.
 * @param query What to read.
 * @param error Optional output for a message.
 * @return Output to free with bigip_tmsh_output_free(), or NULL.
 */
const bigip_tmsh_output *bigip_writer_tmsh(const bigip_writer *writer, const bigip_tmsh_query *query,
                                           char **error);
/** Frees an output. NULL is safe. */
void bigip_tmsh_output_free(const bigip_tmsh_output *output);
/** Copies the text and the counts of an output. */
bool bigip_tmsh_output_info(const bigip_tmsh_output *output, bigip_tmsh_output_view *view);
/** Copies one warning. */
bool bigip_tmsh_output_warning(const bigip_tmsh_output *output, size_t index, bigip_bytes *warning);
/** Copies one option that the library added. Without `raw`, tmsh can round a number. */
bool bigip_tmsh_output_option(const bigip_tmsh_output *output, size_t index, bigip_bytes *option);
/** Copies one object. */
bool bigip_tmsh_output_entry(const bigip_tmsh_output *output, size_t index, bigip_tmsh_entry *entry);
/** Copies one setting of the object at index `entry`. */
bool bigip_tmsh_output_setting(const bigip_tmsh_output *output, size_t entry, size_t index,
                               bigip_tmsh_setting *setting);

/**
 * How far a change came: zero after a success, BIGIP_DELIVERY_NOT_SENT, BIGIP_DELIVERY_ANSWERED if
 * the device refused it, or BIGIP_DELIVERY_MAYBE_DELIVERED if the result is not known. Then read
 * the objects before you send another change.
 */
typedef uint32_t bigip_tmsh_delivery;

/** What the device does with a transaction or a configuration: find the errors, or make all the changes. */
typedef uint32_t bigip_tmsh_mode;
enum { BIGIP_TMSH_VALIDATE = 1, BIGIP_TMSH_APPLY };

/**
 * Runs one tmsh command one time. It does not read the objects before or after, and it does not
 * save the configuration. To save it, run BIGIP_TMSH_SAVE with the component `sys config`.
 *
 * Only SSH permits a command with a secret, because iControl REST would show the value in the
 * process list of the device. The resolver of the writer gives the value of a token.
 * @param writer Connection.
 * @param command Command to run.
 * @param limit_seconds Longest time for the command, or zero for 30 seconds. Over iControl REST, a
 *     request also has the limit of its connection.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return Output to free with bigip_tmsh_output_free(), which has only text, or NULL.
 */
const bigip_tmsh_output *bigip_tmsh_run(const bigip_writer *writer, const bigip_tmsh_command *command,
                                        double limit_seconds, bigip_tmsh_delivery *delivery, char **error);
/**
 * Runs commands in one transaction. Each one must create, modify or delete one object. If the
 * device refuses the transaction, nothing changed.
 * @param writer Connection.
 * @param commands Array with one command or more.
 * @param count Number of commands.
 * @param mode Only find the errors, or make the changes.
 * @param limit_seconds Longest time, or zero for 30 seconds.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return True if the device accepted the transaction.
 */
bool bigip_tmsh_transaction(const bigip_writer *writer, const bigip_tmsh_command *commands, size_t count,
                            bigip_tmsh_mode mode, double limit_seconds, bigip_tmsh_delivery *delivery,
                            char **error);
/**
 * Merges configuration text, such as the stanzas of an SCF, into the running configuration. This is
 * the way to send an iRule. To change the text of one object, use bigip_tmsh_edit().
 *
 * Over iControl REST, and for an account whose login shell is tmsh, the text is also in the process
 * list of the device for a short time. Do not send a secret there.
 * @param writer Connection.
 * @param configuration UTF-8 text.
 * @param mode Only find the errors, or make the changes.
 * @param limit_seconds Longest time, or zero for 30 seconds.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return True if the device accepted the text.
 */
bool bigip_tmsh_merge(const bigip_writer *writer, bigip_bytes configuration, bigip_tmsh_mode mode,
                      double limit_seconds, bigip_tmsh_delivery *delivery, char **error);

/** Place for the new text of an object. It is valid only during the call of the edit function. */
typedef struct bigip_tmsh_new_text bigip_tmsh_new_text;

/** Copies the new text, which is UTF-8. Returns false if an argument is not correct. */
bool bigip_tmsh_new_text_set(bigip_tmsh_new_text *result, const void *data, size_t length);

/**
 * Changes the text of one object. There are three answers:
 *
 * - Change the object: give the full new text to bigip_tmsh_new_text_set(), and return true.
 * - Change nothing: return true, and set no text.
 * - Stop with an error: return false.
 *
 * The text is valid only during the call. A C++ exception or longjmp() must not leave the function.
 */
typedef bool (*bigip_tmsh_edit_function)(void *context, bigip_bytes text, bigip_tmsh_new_text *result);

/**
 * Changes the text of one object, as the `edit` command of tmsh does. It reads the object without
 * the default values, calls your function one time, and merges the new text. If the text is the
 * same, it sends nothing. A merge does not remove a member of a list. Another user can change the
 * object between the read and the merge. The rule of bigip_tmsh_merge() for a secret applies.
 * @param writer Connection.
 * @param component Component, such as `ltm pool`.
 * @param name Name of one object.
 * @param mode Only find the errors, or make the changes.
 * @param function Function that gives the new text.
 * @param context Pointer for the function.
 * @param limit_seconds Longest time for the merge, or zero for 30 seconds.
 * @param changed Optional output: true if the library sent a new text and the device accepted it.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return True after a success, also if there was nothing to change.
 */
bool bigip_tmsh_edit(const bigip_writer *writer, const char *component, const char *name, bigip_tmsh_mode mode,
                     bigip_tmsh_edit_function function, void *context, double limit_seconds, bool *changed,
                     bigip_tmsh_delivery *delivery, char **error);

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map
 * on the agent. It has no secret value.
 */
typedef struct bigip_secret_map bigip_secret_map;

/**
 * @anchor secret_map_c
 * Reads a secret map from TOML text. An error does not repeat the text, because the text can
 * have a secret in the wrong place. Free the map with bigip_secret_map_free().
 * See @ref c_secrets_example for a full program.
 */
const bigip_secret_map *bigip_secret_map_parse(const char *text, char **error);

/** Frees a map and its text. NULL is safe. */
void bigip_secret_map_free(const bigip_secret_map *map);

/** Source in a secret map. */
typedef struct {
    const char *name; /**< Name that a token uses. */
    const char *kind; /**< Kind, such as `vault`. It selects the resolver of the agent. */
} bigip_secret_map_source;

/** Copies one source. The first index is 0. */
bool bigip_secret_map_source_at(const bigip_secret_map *map, size_t index, bigip_secret_map_source *output);

/** Returns a name that a token can use without a source, or NULL after the last name. */
const char *bigip_secret_map_name_at(const bigip_secret_map *map, size_t index);

/**
 * Returns the map as a JSON object. Put it in the `agents` object of a fixture document, with
 * the name of its authority. The checks then refuse a secret that this agent does not supply.
 */
const char *bigip_secret_map_json(const bigip_secret_map *map);

/**
 * Finds the source and the location of a token. It does not connect to the source. The reason
 * is optional. Free the lookup with bigip_secret_lookup_free().
 */
const bigip_secret_lookup *bigip_secret_map_lookup(const bigip_secret_map *map, const char *application,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/** Frees a lookup from bigip_secret_map_lookup(), and its strings. NULL is safe. */
void bigip_secret_lookup_free(const bigip_secret_lookup *lookup);

/** Resolver of an agent for one kind of source. */
typedef struct {
    const char *kind; /**< Kind in the map, such as `vault`. */
    const bigip_secret_resolver *resolver; /**< Resolver for the sources of this kind. */
} bigip_secret_agent_resolver;

/**
 * Secret map with a resolver for each kind of source. Use it in a program that writes for more
 * than one application.
 */
typedef struct bigip_secret_agent bigip_secret_agent;

/**
 * @anchor secret_agent_c
 * Makes an agent. It copies the map and the array, so you can free them. Free the agent with
 * bigip_secret_agent_free(). See @ref c_secrets_example for a full program.
 */
const bigip_secret_agent *bigip_secret_agent_new(const bigip_secret_map *map,
    const bigip_secret_agent_resolver *resolvers, size_t count, char **error);

/** Frees an agent. Its resolvers for an application stay valid. NULL is safe. */
void bigip_secret_agent_free(const bigip_secret_agent *agent);

/**
 * Makes the resolver for a writer that writes for one application. If the agent refuses a secret,
 * bigip_write_secret() gives the reason of the agent. In a chain, the next resolver gets the request
 * only if the source does not have the secret. Free the resolver with bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_agent_for_application(const bigip_secret_agent *agent,
                                                                const char *application, char **error);

/**
 * Gets the value of a secret. A writer with a resolver from bigip_secret_agent_for_application()
 * does this itself. The reason is optional. Free the value with bigip_secret_value_free().
 */
const bigip_secret_value *bigip_secret_agent_get(const bigip_secret_agent *agent, const char *application,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/**
 * Makes sure that the agent can supply a secret now. It gets the value and discards it, because
 * only a read shows that the source gives the secret. The reason is optional.
 */
bool bigip_secret_agent_check(const bigip_secret_agent *agent, const char *application,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/** Secrets that the agents of an estate must supply. */
typedef struct bigip_estate_secrets bigip_estate_secrets;

/** Secret that the agent of one authority must supply. */
typedef struct {
    const char *authority; /**< Authority that owns the object with the secret. */
    bigip_secret_token token; /**< Secret. */
} bigip_estate_secret;

/**
 * @anchor estate_secrets_c
 * Finds the secrets in an estate manifest in JSON. It does not connect to a device. Before a
 * deployment, call bigip_secret_agent_check() for each of them. Free the result with
 * bigip_estate_secrets_free(). See @ref c_secrets_example for a full program.
 */
const bigip_estate_secrets *bigip_estate_secrets_new(bigip_bytes manifest, char **error);

/** Frees the result and its strings. NULL is safe. */
void bigip_estate_secrets_free(const bigip_estate_secrets *secrets);

/** Returns the application of the manifest. */
const char *bigip_estate_secrets_application(const bigip_estate_secrets *secrets);

/** Copies one secret. The first index is 0. */
bool bigip_estate_secret_at(const bigip_estate_secrets *secrets, size_t index, bigip_estate_secret *output);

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

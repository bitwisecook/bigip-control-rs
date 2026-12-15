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

/** Release a native parser or driver error. NULL is accepted. */
void bigip_parse_error_free(char *error);

/** Indexed, read-only snapshot. */
typedef struct bigip_archive bigip_archive;
/** Owned result of one object read. */
typedef struct bigip_archive_read bigip_archive_read;
/** Value borrowed from its read result. */
typedef struct bigip_archive_value bigip_archive_value;

/** Use one of BIGIP_ARCHIVE_SCF, BIGIP_ARCHIVE_UCS or BIGIP_ARCHIVE_QKVIEW. */
typedef uint32_t bigip_archive_format;
enum { BIGIP_ARCHIVE_SCF = 1, BIGIP_ARCHIVE_UCS, BIGIP_ARCHIVE_QKVIEW };

/** Use one of the BIGIP_OBJECT_* constants to select the object kind. */
typedef uint32_t bigip_object_kind;
enum { BIGIP_OBJECT_VIRTUAL = 1, BIGIP_OBJECT_POOL, BIGIP_OBJECT_MONITOR,
       BIGIP_OBJECT_RULE, BIGIP_OBJECT_DNS_POOL, BIGIP_OBJECT_WIDE_IP,
       BIGIP_OBJECT_DNS_SERVER_VIRTUAL, BIGIP_OBJECT_PROFILE,
       BIGIP_OBJECT_FIREWALL_POLICY, BIGIP_OBJECT_WAF_POLICY };

/** Native representation of a projected managed value. */
typedef uint32_t bigip_archive_value_type;
enum { BIGIP_VALUE_INVALID = 0, BIGIP_VALUE_NULL, BIGIP_VALUE_TEXT,
       BIGIP_VALUE_UNSIGNED, BIGIP_VALUE_LIST, BIGIP_VALUE_OBJECT };

/**
 * Index an SCF, UCS or QKView snapshot.
 * @param path UTF-8 filesystem path.
 * @param format Explicit snapshot format.
 * @param passphrase Optional UTF-8 UCS passphrase, or NULL.
 * @param error Optional allocated error output, released with bigip_parse_error_free().
 * @return Owned archive on success, NULL on error. Release with bigip_archive_free().
 * See the complete @ref c_archive_example "C archive example".
 */
const bigip_archive *bigip_archive_open(const char *path, bigip_archive_format format,
                                       const char *passphrase, char **error);

/** Release an archive. Existing read results retain their values. NULL is accepted. */
void bigip_archive_free(const bigip_archive *archive);

/**
 * @anchor archive_read_c
 * Read managed fields of a partition-qualified object.
 * The object name and field names are UTF-8. A successful read with unknown
 * fields has no value or revision. Release a successful read with
 * bigip_archive_read_free(), or an allocated error with bigip_parse_error_free().
 */
const bigip_archive_read *bigip_archive_read_object(
    const bigip_archive *archive, bigip_object_kind kind, const char *name,
    const char *const *fields, size_t field_count, char **error);

/** Read-only management session. */
typedef struct bigip_session bigip_session;

/** SSH management options. Each string is required and uses UTF-8. */
typedef struct {
    const char *host; /**< Management address or hostname. */
    const char *username; /**< SSH account. */
    const char *password; /**< SSH password. */
    const char *known_hosts; /**< Path to an OpenSSH known-hosts file. */
    uint16_t port; /**< SSH port. Zero selects 22. */
} bigip_ssh_options;

/**
 * Bind a read-only tmsh session over SSH. The library copies the options.
 * The connection opens on a read. Release the session with bigip_session_free().
 * On failure, returns NULL and supplies an optional allocated error.
 * See @ref c_tmsh_example for a complete program.
 */
const bigip_session *bigip_session_open_ssh(const bigip_ssh_options *options, char **error);

/** HTTPS connection options. Host, username and password are UTF-8. */
typedef struct {
    const char *host; /**< Management address or hostname. */
    const char *username; /**< HTTPS account. */
    const char *password; /**< HTTPS password. */
    uint16_t port; /**< Zero selects 443. */
    bool insecure; /**< Explicitly disable certificate verification. */
} bigip_rest_options;

/** Open a read-only iControl REST session and establish the device identity. */
const bigip_session *bigip_session_open_rest(const bigip_rest_options *options, char **error);

/**
 * @anchor tmsh_over_https_c
 * Open a read-only tmsh session over HTTPS using the REST connection settings.
 * Release the session with bigip_session_free() and any returned error with
 * bigip_parse_error_free(). See @ref c_tmsh_example.
 */
const bigip_session *bigip_session_open_tmsh_rest(const bigip_rest_options *options, char **error);

/** Read-only inspection methods. */
typedef uint32_t bigip_rest_method;
enum { BIGIP_REST_GET = 1, BIGIP_REST_HEAD, BIGIP_REST_OPTIONS };

/** A UTF-8 query parameter. */
typedef struct {
    const char *name; /**< Query key. */
    const char *value; /**< Unescaped query value. */
} bigip_rest_query;

/** A v21 catalogue request. A zero count permits a NULL array. */
typedef struct {
    const char *route; /**< Catalogue template. */
    const char *const *parameters; /**< Unescaped template parameters in path order. */
    size_t parameter_count; /**< Number of template parameters. */
    const bigip_rest_query *query; /**< Query pairs in request order. */
    size_t query_count; /**< Number of query pairs. */
    bigip_rest_method method; /**< One of the BIGIP_REST_* inspection methods. */
} bigip_rest_request;

/**
 * Bind an encoded origin-relative REST request target without a session.
 * The request method is ignored. Release the target or optional error
 * with bigip_parse_error_free(). Returns NULL on failure.
 * See @ref c_rest_target_example for a complete program.
 */
char *bigip_rest_request_target(const bigip_rest_request *request, char **error);

/** Borrowed bytes. Empty buffers have length zero. */
typedef struct {
    const uint8_t *data; /**< Data pointer, NULL for an empty buffer. */
    size_t length; /**< Number of bytes. */
} bigip_bytes;

/** Owned, offline release plan. */
typedef struct bigip_release_plan bigip_release_plan;

/** Release identities and count of planned stages. All text is UTF-8. */
typedef struct {
    bigip_bytes application; /**< Application name. */
    bigip_bytes blue_revision; /**< Original revision. */
    bigip_bytes green_revision; /**< Candidate revision. */
    size_t stage_count; /**< Number of stages. */
} bigip_release_info;

/** A dependency-ordered object identity within one configuration authority. */
typedef struct {
    bigip_bytes authority; /**< Configuration authority. */
    bigip_bytes partition; /**< Partition reported by the authority. */
    bigip_object_kind kind; /**< Configuration object kind. */
    bigip_bytes name; /**< Original object name, qualified when available. */
} bigip_plan_object;

/** One planned release stage. */
typedef struct {
    size_t number; /**< One-based stage number. */
    bool promotion; /**< True when this stage completes promotion. */
    bigip_bytes estate_revision; /**< Estate revision for this stage. */
    size_t allocation_count; /**< Number of sites changing allocation. */
    size_t step_count; /**< Number of ordered estate steps. */
} bigip_release_stage;

/** Planned before and after traffic allocation at one ingress. */
typedef struct {
    bigip_bytes site; /**< Site identifier. */
    bigip_plan_object ingress; /**< Listener whose allocation changes. */
    size_t before_count; /**< Target count before this stage. */
    size_t after_count; /**< Target count after this stage. */
} bigip_release_allocation;

/** A candidate and its traffic weight. */
typedef struct {
    bigip_plan_object object; /**< Reference to the candidate object. */
    uint16_t basis_points; /**< Share of traffic. 10,000 is 100 percent. */
} bigip_release_target;

/** An estate step and its prerequisite count. */
typedef struct {
    bigip_plan_object object; /**< Object to prepare or activate. */
    bool activation; /**< True when the step activates traffic. */
    size_t requires_count; /**< Number of prerequisite objects. */
} bigip_release_step;

/**
 * @anchor plan_release_c
 * Plan an offline canary or blue/green release from a UTF-8 release document.
 * Returns an owned plan or NULL. Release any error with bigip_parse_error_free().
 * Text from the accessors is borrowed until bigip_release_plan_free().
 * See @ref c_rollout_example for a complete program.
 */
const bigip_release_plan *bigip_plan_release(bigip_bytes document, char **error);

/** Release an owned plan and invalidate its borrowed text. NULL is accepted. */
void bigip_release_plan_free(const bigip_release_plan *plan);

/** Read plan metadata. Returns false if the plan or output is NULL. */
bool bigip_release_plan_info(const bigip_release_plan *plan, bigip_release_info *output);

/** Read a stage by zero-based index. Returns false for a missing stage or output. */
bool bigip_release_stage_at(const bigip_release_plan *plan, size_t stage_index, bigip_release_stage *output);

/** Read a site's allocation. Sites are ordered by name. */
bool bigip_release_allocation_at(const bigip_release_plan *plan, size_t stage_index, size_t allocation_index,
                                 bigip_release_allocation *output);

/** Read a target in the before allocation, or the after allocation when after is true. */
bool bigip_release_target_at(const bigip_release_plan *plan, size_t stage_index, size_t allocation_index,
                             bool after, size_t target_index, bigip_release_target *output);

/** Read a dependency-ordered estate step. */
bool bigip_release_step_at(const bigip_release_plan *plan, size_t stage_index, size_t step_index,
                           bigip_release_step *output);

/** Read one prerequisite of an estate step. Returns false for an invalid index or output. */
bool bigip_release_dependency_at(const bigip_release_plan *plan, size_t stage_index, size_t step_index,
                                 size_t dependency_index, bigip_plan_object *output);

/** Counters from rule statistics. */
typedef struct bigip_rule_timing bigip_rule_timing;
/** Owned timing sample from one verified session read. */
typedef struct bigip_timing_sample bigip_timing_sample;

/** Classified outcome of a connected statistics read. */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_OK = 0, BIGIP_READ_DRIVER_ERROR, BIGIP_READ_DENIED,
       BIGIP_READ_UNAUTHENTICATED, BIGIP_READ_WRONG_DEVICE };

/** Result of sampling rule timing through a session. */
typedef bigip_read_status bigip_timing_status;
enum { BIGIP_TIMING_OK = BIGIP_READ_OK, BIGIP_TIMING_DRIVER_ERROR = BIGIP_READ_DRIVER_ERROR,
       BIGIP_TIMING_DENIED = BIGIP_READ_DENIED, BIGIP_TIMING_UNAUTHENTICATED = BIGIP_READ_UNAUTHENTICATED,
       BIGIP_TIMING_WRONG_DEVICE = BIGIP_READ_WRONG_DEVICE };

/** Device identity borrowed from a connected sample. */
typedef struct {
    bigip_bytes member; /**< Verified local appliance member. */
    bigip_bytes version; /**< Running software version. */
    bigip_bytes build; /**< Running software build. */
} bigip_read_device;

/** Device identity borrowed from a connected timing sample. */
typedef bigip_read_device bigip_timing_device;

/** An optional full-width unsigned counter. */
typedef struct {
    uint64_t value; /**< Counter value when present is true. */
    bool present; /**< Distinguishes a missing counter from zero. */
} bigip_optional_counter;

/** Counters for one event and priority. The event name borrows the timing result. */
typedef struct {
    bigip_bytes event; /**< UTF-8 event name. */
    bigip_optional_counter priority; /**< Handler priority. */
    bigip_optional_counter executions; /**< Total invocations. */
    bigip_optional_counter failures; /**< Failure count. */
    bigip_optional_counter aborts; /**< Abort count. */
    bigip_optional_counter min_cycles; /**< Reported minimum CPU cycles. */
    bigip_optional_counter avg_cycles; /**< Reported average CPU cycles. */
    bigip_optional_counter max_cycles; /**< Reported maximum CPU cycles. */
} bigip_timing_event;

/**
 * Decode the original UTF-8 stats JSON for a qualified rule without a connection.
 * Returns an owned result or NULL with an optional error. The input is used
 * only during the call. Release the result with bigip_rule_timing_free()
 * and errors with bigip_parse_error_free(). See @ref c_rule_timing_example.
 */
const bigip_rule_timing *bigip_parse_rule_timing(const char *rule, bigip_bytes document, char **error);
/** Release an owned timing result from bigip_parse_rule_timing(). NULL is accepted. */
void bigip_rule_timing_free(const bigip_rule_timing *timing);
/** Return the qualified path borrowed from a timing result. */
bigip_bytes bigip_rule_timing_path(const bigip_rule_timing *timing);
/** Return the optional configuration generation. */
bigip_optional_counter bigip_rule_timing_generation(const bigip_rule_timing *timing);
/** Copy a borrowed warning into output. Returns false if the warning or output is absent. */
bool bigip_rule_timing_warning(const bigip_rule_timing *timing, bigip_bytes *output);
/** Return the number of event rows. */
size_t bigip_rule_timing_event_count(const bigip_rule_timing *timing);
/** Copy the selected event row into output. Returns false if the row or output is absent. */
bool bigip_rule_timing_event(const bigip_rule_timing *timing, size_t index, bigip_timing_event *output);

/**
 * Read timing through an open iControl REST session and verify its device identity.
 * The sample owns its data and survives session closure. Returns NULL on failure.
 * Status and allocated error outputs are optional. Release the sample with
 * bigip_timing_sample_free() and the error with bigip_parse_error_free().
 * See @ref c_sample_timing_example.
 */
const bigip_timing_sample *bigip_session_sample_rule_timing(
    const bigip_session *session, const char *rule, bigip_timing_status *status, char **error);
/** Release a sample and all borrowed data. NULL is accepted. */
void bigip_timing_sample_free(const bigip_timing_sample *sample);
/** Borrow rule counters until the sample is released. */
const bigip_rule_timing *bigip_timing_sample_rule(const bigip_timing_sample *sample);
/** Borrow device identity fields until the sample is released. */
bool bigip_timing_sample_device(const bigip_timing_sample *sample, bigip_timing_device *output);

/** Owned snapshot of connections to a listener port. */
typedef struct bigip_connection_sample bigip_connection_sample;

/** The verified member, filter and row count. Text borrows the sample. */
typedef struct {
    bigip_read_device device; /**< Device verified around the read. */
    uint16_t listener_port; /**< Client-side listener port. */
    size_t count; /**< Number of connection rows. */
    bigip_bytes warning; /**< Optional appliance warning. */
    bool has_warning; /**< Distinguishes an empty warning from an absent warning. */
} bigip_connection_info;

/** A network-order endpoint with an optional scope and port. */
typedef struct {
    uint8_t ip_bytes[16]; /**< Four IPv4 or sixteen IPv6 bytes. */
    uint32_t route_domain; /**< Route domain when has_route_domain is true. */
    uint16_t port; /**< Port when has_port is true. */
    uint8_t family; /**< 4 for IPv4, 6 for IPv6, or 0 for an absent endpoint. */
    bool has_route_domain; /**< Whether the route domain was reported. */
    bool has_port; /**< Whether the port was reported. */
} bigip_connection_endpoint;

/** Counters relative to the appliance on one leg. */
typedef struct {
    bigip_optional_counter bytes_received; /**< Incoming bytes. */
    bigip_optional_counter bytes_sent; /**< Outgoing bytes. */
    bigip_optional_counter packets_received; /**< Incoming packets. */
    bigip_optional_counter packets_sent; /**< Outgoing packets. */
} bigip_leg_counters;

/** A client and optional origin leg. The slot text borrows the sample. */
typedef struct {
    bigip_connection_endpoint client; /**< External client. */
    bigip_connection_endpoint listener; /**< Listener on the appliance. */
    bigip_connection_endpoint appliance; /**< Appliance source on the origin leg. */
    bigip_connection_endpoint origin; /**< Backend endpoint. */
    bigip_leg_counters client_leg; /**< Client-facing counters. */
    bigip_leg_counters origin_leg; /**< Origin-facing counters. */
    bigip_optional_counter ip_protocol; /**< IP protocol number. */
    bigip_optional_counter idle_seconds; /**< Idle time in seconds. */
    bigip_optional_counter tmm; /**< Traffic management microkernel index. */
    bigip_bytes slot; /**< Appliance slot when present. */
    bool has_slot; /**< Whether the slot was reported. */
} bigip_connection_row;

/**
 * Read both legs of connections to a listener port through native REST.
 * The sample owns its data and survives session closure. Returns NULL on
 * failure. Status and allocated error outputs are optional. Free the
 * error with bigip_parse_error_free(). See @ref c_sample_connections_example.
 */
const bigip_connection_sample *bigip_session_sample_connections(
    const bigip_session *session, uint16_t listener_port, bigip_read_status *status, char **error);
/** Release the sample and borrowed data. NULL is accepted. */
void bigip_connection_sample_free(const bigip_connection_sample *sample);
/** Copy sample metadata. Returns false if either pointer is NULL. */
bool bigip_connection_sample_info(const bigip_connection_sample *sample, bigip_connection_info *output);
/** Copy an indexed row. Returns false if either pointer is NULL or the index is outside the sample. */
bool bigip_connection_sample_row(
    const bigip_connection_sample *sample, size_t index, bigip_connection_row *output);

/** A borrowed native HTTP header entry. */
typedef struct {
    bigip_bytes name; /**< Header name. */
    bigip_bytes value; /**< Header value. */
} bigip_rest_header;

/** Owned response from a catalogue request. */
typedef struct bigip_rest_response bigip_rest_response;

/**
 * @anchor inspect_rest_c
 * Inspect a catalogued REST route. HTTP error statuses return a response.
 * A local, transport or peer-identity failure returns NULL and supplies an
 * optional message released with bigip_parse_error_free().
 * See @ref c_rest_example for a complete program.
 */
const bigip_rest_response *bigip_session_inspect_rest(
    const bigip_session *session, const bigip_rest_request *request, char **error);

/** Release an owned HTTP response. NULL is accepted. */
void bigip_rest_response_free(const bigip_rest_response *response);

/** Return the native HTTP status, or zero for NULL. */
uint16_t bigip_rest_response_status(const bigip_rest_response *response);

/** Borrow the original response bytes until the response is released. */
bigip_bytes bigip_rest_response_body(const bigip_rest_response *response);

/** Return the number of HTTP header entries, including repeats. */
size_t bigip_rest_response_header_count(const bigip_rest_response *response);

/** Borrow one header entry. Returns false if the index or output is invalid. */
bool bigip_rest_response_header(const bigip_rest_response *response, size_t index, bigip_rest_header *header);

/** Release a session. Existing read results retain their values. NULL is accepted. */
void bigip_session_free(const bigip_session *session);

/**
 * @anchor tmsh_read_c
 * Read managed fields of a partition-qualified object. The object name and
 * the field names use UTF-8. A successful read may carry an unknown state.
 * Release the result with bigip_archive_read_free(), or an allocated error
 * with bigip_parse_error_free().
 */
const bigip_archive_read *bigip_session_read_object(
    const bigip_session *session, bigip_object_kind kind, const char *name,
    const char *const *fields, size_t field_count, char **error);

/** Availability established by a managed read. */
typedef uint32_t bigip_read_status;
enum { BIGIP_READ_INVALID = 0, BIGIP_READ_UNKNOWN, BIGIP_READ_PRESENT,
       BIGIP_READ_ABSENT, BIGIP_READ_VERSIONED_ABSENT };

/** Owned preview comparing an estate to its observations. */
typedef struct bigip_estate_preview bigip_estate_preview;

/** Proposed operation in a fixture preview. */
typedef uint32_t bigip_preview_action;
enum { BIGIP_PREVIEW_CREATE = 1, BIGIP_PREVIEW_UPDATE, BIGIP_PREVIEW_ALREADY_SATISFIED, BIGIP_PREVIEW_BLOCKED };

/** Dependency-ordered preview step. */
typedef struct {
    bigip_plan_object object; /**< Affected object. */
    bigip_preview_action action; /**< Proposed operation. */
    bool activation; /**< True when the object activates traffic. */
    size_t requires_count; /**< Number of prerequisites. */
    bigip_bytes reason; /**< Explanation when the operation is blocked. */
} bigip_preview_step;

/**
 * @anchor fixture_preview_c
 * Preview an estate using the manifest and observations in a fixture document.
 * Returns an owned preview or NULL for invalid input. Release an error
 * with bigip_parse_error_free(). See @ref c_estate_example for an example.
 */
const bigip_estate_preview *bigip_fixture_preview(bigip_bytes document, char **error);

/** Bind one existing reader to a configuration authority. */
typedef struct {
    bigip_bytes authority; /**< UTF-8 authority name. */
    const bigip_session *session; /**< Open session, or NULL when using an archive. */
    const bigip_archive *archive; /**< Open archive, or NULL when using a session. */
} bigip_estate_reader;

/** Failed observation, with response details when available. */
typedef struct {
    bigip_plan_object object; /**< Affected object. */
    bigip_bytes message; /**< Diagnostic text. */
    bigip_bytes classification; /**< Response class, empty when unavailable. */
    bigip_bytes delivery; /**< Delivery state, empty when unavailable. */
} bigip_preview_diagnostic;

/**
 * @anchor estate_preview_readers_c
 * Preview a UTF-8 estate manifest against readers keyed by authority.
 * Supply exactly one handle per binding. Keep readers open during this call.
 * The result owns its data. Release it with bigip_fixture_preview_free().
 * See @ref c_estate_readers_example.
 */
const bigip_estate_preview *bigip_estate_preview_readers(bigip_bytes manifest,
    const bigip_estate_reader *readers, size_t count, char **error);

/** Read the number of failed observations. */
bool bigip_estate_preview_diagnostic_count(const bigip_estate_preview *preview, size_t *output);

/** Read a diagnostic by zero-based index. Its text is borrowed from the preview. */
bool bigip_estate_preview_diagnostic_at(const bigip_estate_preview *preview, size_t index,
                                      bigip_preview_diagnostic *output);

/** Release an owned preview and invalidate its borrowed text. NULL is accepted. */
void bigip_fixture_preview_free(const bigip_estate_preview *preview);

/** Read the number of ordered steps. */
bool bigip_fixture_preview_count(const bigip_estate_preview *preview, size_t *output);

/** Read a preview step by zero-based index. Its text is borrowed from the preview. */
bool bigip_fixture_preview_at(const bigip_estate_preview *preview, size_t index, bigip_preview_step *output);

/** Read a prerequisite by zero-based index. Returns false if the step, dependency or output is missing. */
bool bigip_fixture_preview_dependency_at(const bigip_estate_preview *preview, size_t index,
                                          size_t dependency, bigip_plan_object *output);

/** Owned result of fixture preflight. */
typedef struct bigip_fixture_check bigip_fixture_check;
/** Owned result of an isolated fixture transaction. */
typedef struct bigip_fixture_outcome bigip_fixture_outcome;

/** A failed qualification and its optional object identity. */
typedef struct {
    bigip_plan_object object; /**< Affected object when has_object is true. */
    bool has_object; /**< True when the diagnostic identifies an object. */
    bigip_bytes reason; /**< UTF-8 diagnostic. */
} bigip_fixture_blocker;

/** Transaction state after rehearsal. */
typedef uint32_t bigip_fixture_mode;
enum { BIGIP_FIXTURE_APPLY = 1, BIGIP_FIXTURE_ROLLBACK, BIGIP_FIXTURE_COMPLETE, BIGIP_FIXTURE_ROLLED_BACK };

/** Transaction mode, diagnostic and counts of retained records. */
typedef struct {
    bigip_fixture_mode mode; /**< Current transaction phase. */
    bigip_bytes failure; /**< Failure diagnostic, empty after a successful operation. */
    size_t write_count; /**< Number of attempted writes. */
    size_t pending_count; /**< Number of unresolved compensation operations. */
    size_t observation_count; /**< Number of final observations retained. */
} bigip_fixture_info;

/** A write attempt in forward or compensation order. */
typedef struct {
    bigip_plan_object object; /**< Object targeted by the write. */
    bool restoring; /**< True for a compensation attempt. */
    bool applied; /**< True when the fixture accepted the change. */
} bigip_fixture_receipt;

/** Final state of one object in the fixture. */
typedef struct {
    bigip_plan_object object; /**< Identity associated with the observation. */
    bigip_read_status state; /**< Availability of the observed configuration. */
    bigip_bytes revision; /**< Revision when available, otherwise empty. */
    bigip_bytes owner; /**< Recorded owner when has_owner is true. */
    bool has_owner; /**< True when the observation carries an owner. */
    bool restorable; /**< True for a configuration that can be restored. */
    bigip_bytes configuration_json; /**< Kind-specific configuration for a present object. */
} bigip_fixture_observation;

/**
 * @anchor fixture_preflight_c
 * Check the proposed fixture changes and inverses without applying them.
 * Returns an owned check, including any blockers, or NULL for an invalid document.
 * Release the check with bigip_fixture_check_free() and an error with bigip_parse_error_free().
 * See @ref c_estate_example for a complete program.
 */
const bigip_fixture_check *bigip_fixture_preflight(bigip_bytes document, char **error);

/** Release an owned preflight result and invalidate its borrowed text. NULL is accepted. */
void bigip_fixture_check_free(const bigip_fixture_check *check);

/** Read the blocker count. A count of zero means preflight is ready. */
bool bigip_fixture_blocker_count(const bigip_fixture_check *check, size_t *output);

/** Read one blocker by zero-based index. Its text is borrowed from the check. */
bool bigip_fixture_blocker_at(const bigip_fixture_check *check, size_t index, bigip_fixture_blocker *output);

/**
 * @anchor fixture_rehearse_c
 * Rehearse a deployment over isolated observations, including compensation on failure.
 * Returns an owned outcome or NULL on invalid input or preflight failure.
 * Release the outcome with bigip_fixture_outcome_free() and an error with bigip_parse_error_free().
 * See @ref c_estate_example for a complete program.
 */
const bigip_fixture_outcome *bigip_fixture_rehearse(bigip_bytes document, char **error);

/** Release an owned fixture outcome and invalidate its borrowed text. NULL is accepted. */
void bigip_fixture_outcome_free(const bigip_fixture_outcome *outcome);

/** Read the outcome and the counts used to iterate its receipts, pending objects and observations. */
bool bigip_fixture_outcome_info(const bigip_fixture_outcome *outcome, bigip_fixture_info *output);

/** Read a write receipt by zero-based index. Text is borrowed from the outcome. */
bool bigip_fixture_write_at(const bigip_fixture_outcome *outcome, size_t index, bigip_fixture_receipt *output);

/** Read an unresolved compensation target by zero-based index. Text is borrowed from the outcome. */
bool bigip_fixture_pending_at(const bigip_fixture_outcome *outcome, size_t index, bigip_plan_object *output);

/** Read a final observation by zero-based index. Text is borrowed from the outcome. */
bool bigip_fixture_observation_at(const bigip_fixture_outcome *outcome, size_t index, bigip_fixture_observation *output);

/** Owned virtual-server configuration observation. */
typedef struct bigip_virtual_read bigip_virtual_read;

/** Borrowed configuration from an established observation. */
typedef struct {
    const bigip_endpoint *destination; /**< @anchor virtual_destination_c Listener. Do not free it separately. */
    const char *pool; /**< @anchor virtual_pool_c Qualified default pool path, or NULL when unset. */
    size_t rule_count; /**< Number of ordered iRule links. */
} bigip_virtual_configuration;

/**
 * @anchor virtual_configuration_c
 * Read the listener, default pool and iRules with one revision.
 * Release the result with bigip_virtual_read_free() and an allocated error
 * with bigip_parse_error_free(). See @ref c_virtual_configuration_example.
 */
const bigip_virtual_read *bigip_session_virtual_configuration(
    const bigip_session *session, const char *name, char **error);

/** Release an owned virtual configuration observation. NULL is accepted. */
void bigip_virtual_read_free(const bigip_virtual_read *read);

/** Return the established read state. NULL yields BIGIP_READ_INVALID. */
bigip_read_status bigip_virtual_read_state(const bigip_virtual_read *read);

/** Borrow the revision of a present or versioned absent observation. */
const char *bigip_virtual_read_revision(const bigip_virtual_read *read);

/** Borrow the configuration fields. Returns false if they are unavailable. */
bool bigip_virtual_read_configuration(const bigip_virtual_read *read, bigip_virtual_configuration *configuration);

/** @anchor virtual_rules_c Borrow a qualified iRule path by attachment index, or NULL for an invalid index. */
const char *bigip_virtual_read_rule_at(const bigip_virtual_read *read, size_t index);

/** Owned TCP monitor timing observation. */
typedef struct bigip_monitor_read bigip_monitor_read;

/** Configured monitor probe timing. */
typedef struct {
    uint64_t interval; /**< Probe interval in seconds. */
    uint64_t timeout; /**< Failure timeout in seconds. */
} bigip_monitor_timing;

/**
 * Read the interval and timeout of a qualified monitor together.
 * The REST and tmsh drivers support TCP monitors. Release the result with
 * bigip_monitor_read_free() and an allocated error with bigip_parse_error_free().
 * See @ref c_monitor_timing_example for a complete program.
 */
const bigip_monitor_read *bigip_session_monitor_timing(
    const bigip_session *session, const char *name, char **error);

/** Release an owned monitor observation. NULL is accepted. */
void bigip_monitor_read_free(const bigip_monitor_read *read);

/** Return the established read state. NULL yields BIGIP_READ_INVALID. */
bigip_read_status bigip_monitor_read_state(const bigip_monitor_read *read);

/** Borrow the revision of a present or versioned absent monitor observation. */
const char *bigip_monitor_read_revision(const bigip_monitor_read *read);

/** Copy the timing values when present. Returns false if timing is unavailable. */
bool bigip_monitor_read_timing(const bigip_monitor_read *read, bigip_monitor_timing *timing);

/** Owned managed pool member result. */
typedef struct bigip_pool_members bigip_pool_members;

/** A configured member. Both fields are borrowed from the result. */
typedef struct {
    const char *name; /**< Fully qualified member name. */
    const bigip_endpoint *endpoint; /**< Resolved endpoint, or NULL. Do not free it separately. */
} bigip_pool_member;

/**
 * Read the configured members of a qualified LTM pool. Release a successful
 * result with bigip_pool_members_free(), or an allocated error with
 * bigip_parse_error_free(). Inspect the result state before reading entries.
 * See @ref c_pool_members_example for a complete program.
 */
const bigip_pool_members *bigip_session_pool_members(
    const bigip_session *session, const char *name, char **error);

/**
 * Read configured pool members and monitor policy together. The REST driver
 * rechecks the pool generation and policy around the paged members read.
 * Inspect the state and release the result with bigip_pool_members_free().
 */
const bigip_pool_members *bigip_session_pool_configuration(
    const bigip_session *session, const char *name, char **error);

/** Configured mode of a pool monitor policy. */
typedef uint32_t bigip_monitor_mode;
enum { BIGIP_MONITOR_INHERIT = 1, BIGIP_MONITOR_DISABLED,
       BIGIP_MONITOR_ALL_OF, BIGIP_MONITOR_AT_LEAST };

/** Monitor policy of an established combined pool read. */
typedef struct {
    bigip_monitor_mode mode; /**< How the policy selects monitors. */
    size_t minimum; /**< Quorum for BIGIP_MONITOR_AT_LEAST, zero otherwise. */
    size_t monitor_count; /**< Number of qualified monitor paths. */
} bigip_pool_policy;

/** Copy the policy summary. Returns false if the result has no confirmed policy. */
bool bigip_pool_monitor_policy(const bigip_pool_members *read, bigip_pool_policy *policy);

/** Borrow a qualified monitor path, or NULL if the index is unavailable. */
const char *bigip_pool_monitor_at(const bigip_pool_members *read, size_t index);

/** Release an owned member result. NULL is accepted. */
void bigip_pool_members_free(const bigip_pool_members *read);

/** Return the established read state. NULL yields BIGIP_READ_INVALID. */
bigip_read_status bigip_pool_members_state(const bigip_pool_members *read);

/** Borrow the revision of a present or versioned absent result. */
const char *bigip_pool_members_revision(const bigip_pool_members *read);

/** Return the number of entries. A present result with zero entries is empty. */
size_t bigip_pool_members_count(const bigip_pool_members *read);

/** Borrow the indexed member. Return false for an invalid index or output. */
bool bigip_pool_members_at(const bigip_pool_members *read, size_t index, bigip_pool_member *member);

/** Read the explicit state. NULL yields BIGIP_READ_INVALID. */
bigip_read_status bigip_read_state(const bigip_archive_read *read);

/** Release a read and its values. NULL is accepted. */
void bigip_archive_read_free(const bigip_archive_read *read);

/** Borrow the read's object value, or NULL when the requested fields are unknown. */
const bigip_archive_value *bigip_archive_read_value(const bigip_archive_read *read);

/** Borrow the revision of a present or versioned absent result. Otherwise return NULL. */
const char *bigip_archive_read_revision(const bigip_archive_read *read);

/** Return the native value type. NULL yields BIGIP_VALUE_INVALID. */
bigip_archive_value_type bigip_archive_value_kind(const bigip_archive_value *value);

/** Borrow a string value. Return NULL for any other type. */
const char *bigip_archive_value_text(const bigip_archive_value *value);

/** Write the number to output and return true when the input is unsigned. */
bool bigip_archive_value_unsigned(const bigip_archive_value *value, uint64_t *output);

/** Return the size of a list or object, or zero for any other type. */
size_t bigip_archive_value_size(const bigip_archive_value *value);

/** Borrow a list item. Return NULL for a missing item or a non-list value. */
const bigip_archive_value *bigip_archive_value_at(const bigip_archive_value *value, size_t index);

/** Borrow an object field by name. Return NULL for a missing field or a non-object value. */
const bigip_archive_value *bigip_archive_value_field(const bigip_archive_value *value, const char *key);

/** Borrow an object field name by index in lexical order, or NULL outside the object. */
const char *bigip_archive_value_field_name(const bigip_archive_value *value, size_t index);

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

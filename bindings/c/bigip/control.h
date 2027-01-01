// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_CONTROL_H
#define TCL_LSP_BIGIP_BINDING_CONTROL_H

#include "call.h"
#include "driver.h"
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
 * The front door: open an adaptor, get the device of an authority, load objects into a view,
 * and change them through a transaction, which gives a durable run and its outcome.
 *
 * Rules for every function here:
 *
 * - A function that can fail returns BIGIP_SUCCEEDED or BIGIP_FAILED. After a failure, the last
 *   parameter gets a bigip_error, which the caller frees with bigip_error_free(). The error
 *   parameter can be NULL.
 * - A handle that a function gives belongs to the caller, who frees it with the function of its
 *   type. Each free function accepts NULL.
 * - A text or a struct that a handle lends stays valid until that handle is freed.
 * - Each function that does I/O takes a `const bigip_call *call`. With NULL, the work runs on the
 *   thread of the caller and has no limit. With a call, the work runs on a thread of the library,
 *   so a driver function can be called on that thread, and the wait ends when the work ends, when
 *   another thread calls bigip_call_cancel(), or when the limit of the call passes. Then the wait
 *   fails with the class `cancelled` and the code `bigip.wait.cancelled` or `bigip.wait.timeout`,
 *   never the class `deadline`: work before the admission ends, and a run that was admitted
 *   continues. bigip_error_run() and bigip_transaction_run() then give the run.
 * - C is sync only.
 */

/** A new call. Its limit counts from now, for each wait that uses it; 0 has no limit. */
bigip_call *bigip_call_new(uint32_t timeout_ms);
/** Ends each wait that uses the call, now and later. Any thread can call it. */
void bigip_call_cancel(const bigip_call *call);
/** True after bigip_call_cancel(). */
bool bigip_call_cancelled(const bigip_call *call);
/** Number of the call in this process, or 0 for NULL. No other call gets it, also after the free. */
uint64_t bigip_call_id(const bigip_call *call);
/**
 * Number of the call whose work runs on this thread, or 0. An exchange, a resolver or a credentials
 * function uses it to find the call that it serves, for example to keep the cause of a failure. It is
 * 0 when that call has no bigip_call.
 */
uint64_t bigip_call_current(void);
/** Frees a call, after each wait that uses it has returned. */
void bigip_call_free(bigip_call *call);

/** Kind: `error`, `in-doubt`, `lost-race` or `partial`. */
const char *bigip_error_kind(const bigip_error *error);
/** Stable code with a namespace, such as `bigip.preview.changed`. */
const char *bigip_error_code(const bigip_error *error);
/** Class of the taxonomy, such as `stale` or `unavailable`. */
const char *bigip_error_class(const bigip_error *error);
/** Message for people. It never has the value of a secret. */
const char *bigip_error_message(const bigip_error *error);
/** Advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
const char *bigip_error_retry(const bigip_error *error);
/** Delivery that the transport reported, such as `not-sent` or `maybe-delivered`. */
const char *bigip_error_delivery(const bigip_error *error);
/** The one retry question: true if the same call can run again. */
bool bigip_error_retryable(const bigip_error *error);
/**
 * Run ID from an uncertain result or an ended wait, or NULL when the error has no ID.
 * This string belongs to the error. Copy the ID before calling bigip_error_free().
 * Reopen it in the same journal with @ref bigip_adaptor_run "bigip_adaptor_run()".
 * See @ref c_checked_run_lookup "the checked-run example".
 */
const char *bigip_error_run(const bigip_error *error);
/** Attempt of an error in doubt, or NULL. */
const char *bigip_error_attempt(const bigip_error *error);
/** Object or field that the error is about, or NULL. */
const char *bigip_error_target(const bigip_error *error);
/** Run that won a lost race, or NULL. */
const char *bigip_error_winner(const bigip_error *error);
/** HTTP status of the device, or 0. */
uint16_t bigip_error_native_status(const bigip_error *error);
/** Name of the operation, such as `adaptor.commit`, or NULL. */
const char *bigip_error_operation(const bigip_error *error);
/** Authority of the device, or NULL. */
const char *bigip_error_device(const bigip_error *error);
/** Layer and driver, such as `driver:rest`, or NULL. */
const char *bigip_error_source(const bigip_error *error);
/** Native step that the device refused, or NULL. */
const char *bigip_error_step(const bigip_error *error);
/** Delay in seconds of `after-delay` advice, or 0. */
uint64_t bigip_error_retry_after(const bigip_error *error);
/** Number of failed tries of the exchange. */
size_t bigip_error_attempts(const bigip_error *error);
/** Error of the layer below, which the error lends, or NULL. */
const bigip_error *bigip_error_cause(const bigip_error *error);
/** Number of items of a partial error, such as the participants of an estate, or 0. */
size_t bigip_error_outcome_count(const bigip_error *error);
/** Name of an item of a partial error, or NULL after the last one. */
const char *bigip_error_outcome_name(const bigip_error *error, size_t index);
/** Error of an item, which the partial error lends, or NULL if the item succeeded. */
const bigip_error *bigip_error_outcome_error(const bigip_error *error, size_t index);
/** True for an error in doubt: an effect was possibly applied. Never send again. */
bool bigip_error_is_in_doubt(const bigip_error *error);
/** `errno` of the meaning of the class, such as `ECONNREFUSED`, or 0. */
int bigip_error_errno(const bigip_error *error);
/** Whole record as JSON, with the outcomes of a partial error. */
const char *bigip_error_record(const bigip_error *error);
/** Error of a record from bigip_error_record(), or NULL if the text is not a record. Free it. */
bigip_error *bigip_error_from_record(const char *record);
/** Frees an error. */
void bigip_error_free(bigip_error *error);
/** A copy of an error that another handle lends. Free it with bigip_error_free(). NULL gives NULL. */
bigip_error *bigip_error_copy(const bigip_error *error);

/** A list of errors, such as the problems of bigip_transaction_check(). */
typedef struct bigip_errors bigip_errors;
size_t bigip_errors_count(const bigip_errors *errors);
/** Error that the list lends, or NULL. */
const bigip_error *bigip_errors_at(const bigip_errors *errors, size_t index);
void bigip_errors_free(bigip_errors *errors);

/** Frees a text that the library gave, such as a stored preview. */
void bigip_text_free(char *text);

/** Type of a value. As input, NONE is a null, and an address or an endpoint is text. */
typedef uint32_t bigip_data_type;
enum {
    BIGIP_DATA_NONE = 0,
    BIGIP_DATA_TEXT,
    BIGIP_DATA_INTEGER,
    BIGIP_DATA_FLAG,
    BIGIP_DATA_ADDRESS,
    BIGIP_DATA_ENDPOINT,
    BIGIP_DATA_LIST
};

/**
 * A tagged value. As input, only the members of its type are read. A value that the library gives
 * also has its text form, except NONE.
 */
typedef struct bigip_data {
    bigip_data_type type;
    bool flag; /**< FLAG. */
    int64_t integer; /**< INTEGER. */
    const char *text; /**< TEXT, ADDRESS and ENDPOINT. */
    const struct bigip_data *items; /**< LIST: the items. */
    size_t count; /**< LIST: the number of items. */
} bigip_data;

/**
 * A connection: the transport to one authority. It holds no password: at each login it asks the
 * credentials function of the providers, from bigip_providers_set_credentials(). A driver that
 * uses a connection keeps it, so you can free yours.
 */
typedef struct bigip_connection bigip_connection;
/**
 * Whom an HTTPS connection trusts. Set all members to zero for the default: the certificate of the
 * device must come from a public certificate authority. ca_file or ca_pem gives your own authorities,
 * such as that of your company, as a PEM file or PEM text with one or more certificates. Then only
 * those are trusted. The error code is `bigip.connection.ca` if you set both, or one of them with
 * insecure_skip_verify, or if there is no certificate.
 *
 * The device must have a certificate with the name or the address that you connect to in its subject
 * alternative name. The certificate that a new BIG-IP makes for itself normally does not have it, so
 * it fails also when ca_file has that certificate.
 */
typedef struct bigip_tls_options {
    bool insecure_skip_verify; /**< Only for a lab. The connection then carries no secret. */
    const char *ca_file; /**< Path of a PEM file, or NULL. */
    const char *ca_pem; /**< PEM text, or NULL. */
} bigip_tls_options;
/**
 * HTTPS to a management authority, such as `bigip.example:443`, for one account. NULL options are the
 * default. A certificate that is not trusted fails the first call, with the code
 * `bigip.transport.certificate`, before the request is sent.
 */
bigip_result bigip_connection_https(const char *authority, const char *account, const bigip_tls_options *tls,
                                    bigip_connection **connection, bigip_error **error);
/**
 * SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with an
 * OpenSSH known-hosts file. The first connection to a new host records its key; a changed key
 * fails.
 */
bigip_result bigip_connection_ssh(const char *authority, const char *account, const char *known_hosts,
                                  bigip_connection **connection, bigip_error **error);
/** Derives a tmsh-over-Bash connection from native SSH without I/O.
 * It retains the account and host-key checks. A tmsh-only login is refused on use.
 * Pass it to bigip_driver_tmsh() and release it with bigip_connection_free().
 */
bigip_result bigip_connection_tmsh_over_bash(const bigip_connection *ssh, bigip_connection **connection,
                                              bigip_error **error);

/** A Bash capability driver. It does not register with an adaptor. */
typedef struct bigip_bash_driver bigip_bash_driver;

/** Retains an SSH connection and selects its Bash login without I/O. */
bigip_result bigip_bash_driver_new(const bigip_connection *ssh, bigip_bash_driver **bash,
                                   bigip_error **error);
/** Contacts the device to verify its Bash login and read capabilities.
 * The JSON object has version, protected_input and protected_replies.
 * Free the reply with bigip_text_free(). NULL providers supply no new credentials.
 */
bigip_result bigip_bash_driver_capabilities(const bigip_bash_driver *bash, const bigip_providers *providers,
                                            const bigip_call *call, char **reply, bigip_error **error);
/** Releases the caller's Bash capability handle. NULL is safe. */
void bigip_bash_driver_free(bigip_bash_driver *bash);

/** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
bigip_result bigip_connection_shell_over_rest(const bigip_connection *https, bigip_connection **connection,
                                              bigip_error **error);
/** The `/mgmt/tm/asm` routes through the device shell of a connection. See bigip_driver_set_asm(). */
bigip_result bigip_connection_asm_shell(const bigip_connection *shell, bigip_connection **connection,
                                        bigip_error **error);
/** A local file, such as a UCS or an SCF. It is read when a driver asks. */
bigip_result bigip_connection_file(const char *path, bigip_connection **connection, bigip_error **error);
/** Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy. */
bigip_result bigip_connection_bytes(const char *name, bigip_bytes content, bigip_connection **connection,
                                    bigip_error **error);
typedef struct bigip_fixture_device bigip_fixture_device;
/** The fixture device, for tests: iControl REST and tmsh. */
bigip_result bigip_connection_fixture(const bigip_fixture_device *device, bigip_connection **connection,
                                      bigip_error **error);
/** iControl REST through your driver. Preserve any supplied Authorization header. The connection keeps its own copy. */
bigip_result bigip_connection_exchange(const bigip_exchange *driver, bigip_connection **connection,
                                     bigip_error **error);
/**
 * A copy of the connection for another account. A driver reads the roles of the account at the
 * first qualify, and refuses what they do not permit. HTTPS and SSH log in as it.
 */
bigip_result bigip_connection_with_account(const bigip_connection *connection, const char *account,
                                           bigip_connection **copy, bigip_error **error);
/**
 * Frees a connection. The free of its last user gives the token of an iControl REST login back to the
 * device: another copy, a driver, an adaptor, or what an adaptor gave. It does not wait for the device.
 */
void bigip_connection_free(bigip_connection *connection);
/**
 * Waits for the logouts of the frees before it, for about 2 seconds at most.
 */
void bigip_logout_wait(void);
/**
 * Gives back the token of each iControl REST login that is left, and waits as bigip_logout_wait(). On
 * POSIX systems exit() does it. Call it before an end of the process that runs no atexit() function.
 */
void bigip_logout_all(void);

/** The iControl REST driver, for reads and writes. */
bigip_result bigip_driver_rest(const bigip_connection *connection, bigip_driver **driver, bigip_error **error);
/** The tmsh driver, for reads and writes. */
bigip_result bigip_driver_tmsh(const bigip_connection *connection, bigip_driver **driver, bigip_error **error);
/** tmctl over a shell connection. Use with a REST or tmsh configuration driver. */
bigip_result bigip_driver_tmctl(const bigip_connection *connection, bigip_driver **driver,
                                bigip_error **error);
/** The archive driver (UCS, SCF or QKView): read-only. */
bigip_result bigip_driver_archive(const bigip_connection *connection, bigip_driver **driver,
                                  bigip_error **error);
/**
 * @anchor archive_driver_c
 * A read-only archive driver with optional format and protected passphrase.
 * NULL format infers the format. Explicit formats are scf, ucs and qkview.
 * The driver copies the token. The adaptor resolves it only for an encrypted
 * UCS read that requires a passphrase.
 */
bigip_result bigip_driver_archive_with_options(const bigip_connection *connection, const char *format,
                                               const bigip_secret_token *passphrase,
                                               bigip_driver **driver, bigip_error **error);
/** The driver that suits a connection: iControl REST for HTTPS, tmsh for a shell and the archive
 *  driver for a file. */
bigip_result bigip_driver_of(const bigip_connection *connection, bigip_driver **driver, bigip_error **error);
/** The tmui driver over an HTTPS connection. Use it with bigip_driver_routed() or bigip_driver_set_tmui(). */
bigip_result bigip_driver_tmui(const bigip_connection *connection, bigip_driver **driver, bigip_error **error);
/** How a driver list routes reads and writes. */
typedef uint32_t bigip_list_rule;
enum {
    /** Read fallback only after no send. Writes use the first driver that can carry the whole
     * change. If only ordered groups can carry it, the transaction must accept them. */
    BIGIP_LIST_ORDERED = 0
};

/** Makes an ordered composition without I/O. Pass a non-empty array of driver handles.
 * The composition retains the children in array order. Free them or reuse them after this call.
 * The caller releases the result with bigip_driver_free(). Configure leaf options before wrapping.
 * The result is for bigip_adaptor_open() through bigip_drivers_add(). */
bigip_result bigip_driver_list(const bigip_driver *const *children, size_t count, bigip_list_rule rule,
                               bigip_driver **driver, bigip_error **error);

/** Composes a bare REST or tmsh driver with at least one named route without I/O.
 * Give NULL for each unused route. The TMUI driver shares the primary HTTPS
 * connection or its tmsh-over-REST origin. ASM requires bigip_connection_asm_shell()
 * from the primary tmsh connection. The ZoneRunner shell uses that primary connection.
 * The result retains its inputs. Free it with bigip_driver_free(). Use it in an adaptor,
 * list or cache. */
bigip_result bigip_driver_routed(const bigip_driver *primary, const bigip_driver *tmui,
                                 const bigip_connection *asm_shell, const bigip_connection *zonerunner_shell,
                                 bigip_driver **driver, bigip_error **error);

/** Limits for a driver's observation cache. */
typedef struct {
    uint64_t max_age_ms; /**< Maximum age in milliseconds. Use zero to require fresh answers. */
    size_t max_bytes; /**< Approximate byte limit. Use zero to keep no answers. */
} bigip_cache_options;

/** Makes a cache over a driver without I/O. Pass readable options and a driver.
 * The result retains the child and copies the options. Free it with bigip_driver_free().
 * bigip_device_load_kept() can reuse a recent answer. Transactions, readback and recovery use fresh evidence.
 * Register the result with bigip_drivers_add() for bigip_adaptor_open(). */
bigip_result bigip_driver_cached(const bigip_driver *driver, const bigip_cache_options *options,
                                 bigip_driver **cached, bigip_error **error);
/**
 * Gives a REST, tmsh, tmctl or archive driver another name before you wrap it. Views give the name as
 * the source, and errors and the journal have it. The default is `rest`, `tmsh`, `tmctl` or
 * `archive`. Two drivers of a device need two names. A recovery needs the driver with the name that
 * the run had.
 */
bigip_result bigip_driver_set_name(bigip_driver *driver, const char *name, bigip_error **error);

/**
 * Gives a REST or tmsh driver the tmui driver of the same device, for the items that only the
 * Configuration utility writes. The tmui driver stays yours.
 */
bigip_result bigip_driver_set_tmui(bigip_driver *driver, const bigip_driver *tmui, bigip_error **error);
/** Gives a tmsh driver a carrier of the `/mgmt/tm/asm` routes, such as bigip_connection_asm_shell(). */
bigip_result bigip_driver_set_asm(bigip_driver *driver, const bigip_connection *carrier, bigip_error **error);
/** Gives a tmsh driver a shell of the same device, for ZoneRunner. */
bigip_result bigip_driver_set_shell(bigip_driver *driver, const bigip_connection *shell, bigip_error **error);
/** Releases the caller's driver handle. A composition or registration that retained it stays usable. */
void bigip_driver_free(bigip_driver *driver);

/** Creates an empty authority map. Add a driver for each authority and open an adaptor. */
bigip_drivers *bigip_drivers_new(void);
/** Adds a driver for an authority and retains it. Pass one leaf or composition for each authority.
 * Repeated additions for an authority still form an ordered list. */
bigip_result bigip_drivers_add(bigip_drivers *drivers, const char *authority, const bigip_driver *driver,
                               bigip_error **error);
/** Releases an authority map. An adaptor already opened with it keeps its own drivers. */
void bigip_drivers_free(bigip_drivers *drivers);

/** A journal in memory, which ends with the process. */
bigip_providers *bigip_providers_in_memory(void);
/** A durable journal in a directory. */
bigip_result bigip_providers_journal(const char *directory, bigip_providers **providers,
                                     bigip_error **error);
/** Gives the providers a resolver. The driver calls it just before the send. */
bool bigip_providers_set_secrets(bigip_providers *providers,
                                 const bigip_secret_resolver *resolver);
/**
 * Gives the password of an account at each login. Give the password to bigip_secret_answer_set(),
 * and return true. Return false if you do not have it: the login fails with the class
 * `unauthenticated` and the code `bigip.credentials.failed`. The library calls the function in the
 * thread that logs in, with texts that are valid only during the call, and clears the bytes of the
 * answer after the login. A C++ exception or longjmp() must not leave the function.
 */
typedef bool (*bigip_credentials_function)(void *context, const char *authority, const char *account,
                                           bigip_secret_answer *answer);
/**
 * Gives the providers the credentials function. When the adaptor opens, each connection gets it. A
 * connection that another open adaptor uses with other providers is an error, with the code
 * `bigip.credentials.shared`. `release` frees the context after its last use, or is NULL. Returns false if an
 * argument is missing: the context is then still yours.
 */
bool bigip_providers_set_credentials(bigip_providers *providers, bigip_credentials_function function,
                                     void *context, void (*release)(void *context));
void bigip_providers_free(bigip_providers *providers);

/**
 * Runs one request of the binding protocol on the connection of a driver, in this process. It is
 * the raw layer: a write has no preview, journal or outcome. It is for a binding in another
 * language, which already has its own types for the reply.
 * @param driver REST or tmsh driver, or NULL for an operation that needs no device.
 * @param providers The credentials function gives the password of the account. NULL if the
 *     connection needs none.
 * @param request JSON with `version`, `operation` and `input`. The library overwrites its own copy,
 *     which can contain the value of a secret.
 * @param call Limit and cancellation of the wait, or NULL. After its end, the operation starts no
 *     other exchange. A change that was sent can still occur.
 * @param reply JSON reply, which also has each error of the operation. Free it with
 *     bigip_text_free().
 * @param error An argument that is not correct, or the end of the call.
 */
bigip_result bigip_driver_invoke(const bigip_driver *driver, const bigip_providers *providers,
                                 const char *request, const bigip_call *call, char **reply,
                                 bigip_error **error);
/**
 * Runs one offline protocol request in this process, without a driver or transport.
 * @param request Readable bytes. NULL is permitted when length is zero.
 * @param length The number of bytes, with no terminator. The protocol limits a request to 16 MiB.
 * @param reply JSON result or error envelope. Free it with @ref bigip_text_free "bigip_text_free()".
 * @param error Optional error for a bad input pointer or failure to produce a reply.
 * @return BIGIP_SUCCEEDED also for a rejected protocol request. Inspect the JSON reply.
 */
bigip_result bigip_protocol_invoke(const uint8_t *request, size_t length, char **reply,
                                   bigip_error **error);

/**
 * Runs the request `estate_preview_drivers` of the binding protocol, as bigip_driver_invoke() does.
 * Each authority has one REST, tmsh or archive driver in the set. The request only reads. After the
 * end of the call, a read that started can continue until its own limit.
 */
bigip_result bigip_drivers_invoke(const bigip_drivers *drivers, const bigip_providers *providers,
                                  const char *request, const bigip_call *call, char **reply,
                                  bigip_error **error);

/** An open adaptor. */
typedef struct bigip_adaptor bigip_adaptor;
/** A device of an adaptor. */
typedef struct bigip_device bigip_device;
/** The key of an object: its catalogue kind and its full name. The key of a part also has the key
 * of its object. */
typedef struct bigip_key bigip_key;
/** A loaded view. It never changes, and access does no I/O. */
typedef struct bigip_view bigip_view;
/** The facts about one object from one source. A view lends it. */
typedef struct bigip_observation bigip_observation;
/** One bounded REST configuration projection. It owns the observations that it lends. */
typedef struct bigip_rest_inventory bigip_rest_inventory;

/** Project one concrete REST collection in one partition. */
typedef struct {
    const char *authority; /**< Caller-selected configuration authority. */
    const char *kind; /**< Catalogue kind such as `ltm/pool`. */
    const char *partition; /**< Exact partition name without a slash. */
    const char *const *fields; /**< Catalogue field names. NULL is legal for zero fields. */
    size_t field_count; /**< Zero requests identity and generation only. */
    size_t page_size; /**< Positive row limit per REST exchange, up to 500. */
    size_t max_rows; /**< Positive total row budget. An over-budget result fails. */
} bigip_rest_inventory_request;

/** Reads a projected running inventory for discovery through a native REST driver.
 * The result preserves selected fields and object generations. It does not prove absence.
 * Providers and call are optional. Free the result with bigip_rest_inventory_free().
 */
bigip_result bigip_driver_inventory_rest(const bigip_driver *driver, const bigip_providers *providers,
                                          const bigip_rest_inventory_request *request, const bigip_call *call,
                                          bigip_rest_inventory **inventory, bigip_error **error);
void bigip_rest_inventory_free(const bigip_rest_inventory *inventory);
const char *bigip_rest_inventory_authority(const bigip_rest_inventory *inventory);
const char *bigip_rest_inventory_member(const bigip_rest_inventory *inventory);
const char *bigip_rest_inventory_version(const bigip_rest_inventory *inventory);
const char *bigip_rest_inventory_build(const bigip_rest_inventory *inventory);
/** Time at which this read started, in Unix milliseconds. Zero for NULL. */
uint64_t bigip_rest_inventory_read_at_ms(const bigip_rest_inventory *inventory);
size_t bigip_rest_inventory_count(const bigip_rest_inventory *inventory);
/** A borrowed observation, valid while the inventory is alive, or NULL. */
const bigip_observation *bigip_rest_inventory_at(const bigip_rest_inventory *inventory, size_t index);
/** An immutable discovery snapshot assembled from projected REST captures. */
typedef struct bigip_inventory_snapshot bigip_inventory_snapshot;
typedef struct bigip_inventory_set bigip_inventory_set;

/** An exact collection in the set's original plan. */
typedef struct {
    const char *kind;
    const char *partition;
} bigip_inventory_scope;

/** Captures distinct collections from one REST member and retains the connection.
 * The driver and providers can be freed once this call returns. Free the set with
 * bigip_inventory_set_free(). Existing snapshots and projections own their evidence.
 */
bigip_result bigip_driver_inventory_set(const bigip_driver *driver, const bigip_providers *providers,
                                        const bigip_rest_inventory_request *requests, size_t count,
                                        const bigip_call *call, bigip_inventory_set **set, bigip_error **error);
void bigip_inventory_set_free(const bigip_inventory_set *set);

/** Refreshes exactly the named scopes. Repeated scopes are read once.
 * An empty input does no I/O. Failed or cancelled refreshes leave the prior revision
 * intact. Overlapping calls on a busy set fail. Keep the set alive during every call.
 */
bigip_result bigip_inventory_set_refresh(const bigip_inventory_set *set, const bigip_inventory_scope *scopes,
                                         size_t count, const bigip_call *call, bigip_error **error);

/** Returns an owned immutable snapshot of the current revision without device I/O. */
bigip_result bigip_inventory_set_snapshot(const bigip_inventory_set *set, const bigip_call *call,
                                          bigip_inventory_snapshot **snapshot, bigip_error **error);

/** Returns an owned copy of one retained collection without device I/O. */
bigip_result bigip_inventory_set_projection(const bigip_inventory_set *set, const bigip_inventory_scope *scope,
                                            bigip_rest_inventory **inventory, bigip_error **error);


/** Assemble captures from one authority and one physical member/build, without I/O.
 * Captures keep their ownership. The snapshot can outlive every input.
 * A repeated object key or conflicting source is an error.
 */
bigip_result bigip_inventory_snapshot_new(const bigip_rest_inventory *const *captures, size_t count,
                                           const bigip_call *call, bigip_inventory_snapshot **snapshot,
                                           bigip_error **error);
/** Capture related projections in one cancellable wait. */
bigip_result bigip_driver_inventory_snapshot_rest(const bigip_driver *driver, const bigip_providers *providers,
                                                   const bigip_rest_inventory_request *requests, size_t count,
                                                   const bigip_call *call, bigip_inventory_snapshot **snapshot,
                                                   bigip_error **error);
void bigip_inventory_snapshot_free(const bigip_inventory_snapshot *snapshot);
const char *bigip_inventory_snapshot_member(const bigip_inventory_snapshot *snapshot);
const char *bigip_inventory_snapshot_version(const bigip_inventory_snapshot *snapshot);
const char *bigip_inventory_snapshot_build(const bigip_inventory_snapshot *snapshot);
/** Start of the oldest capture in Unix milliseconds. Zero for NULL. */
uint64_t bigip_inventory_snapshot_read_at_ms(const bigip_inventory_snapshot *snapshot);
/** A borrowed immutable view. Do not free it separately. The snapshot gives no coverage. */
const bigip_view *bigip_inventory_snapshot_view(const bigip_inventory_snapshot *snapshot);
typedef enum {
    BIGIP_INVENTORY_LINK_RESOLVED,
    BIGIP_INVENTORY_LINK_NOT_CONFIGURED,
    BIGIP_INVENTORY_LINK_NOT_FOUND,
    BIGIP_INVENTORY_LINK_NOT_LOADED,
} bigip_inventory_link;

/** Follow a direct catalogue field in the same snapshot, without I/O.
 * Both outputs are optional. A resolved observation borrows the snapshot.
 * An unresolved link succeeds with a reason and a NULL observation.
 */
bigip_result bigip_inventory_snapshot_link(const bigip_inventory_snapshot *snapshot,
                                            const bigip_key *source, const char *field,
                                            const bigip_observation **observation, bigip_inventory_link *reason,
                                            bigip_error **error);
/** One indexed query over a pinned inventory snapshot. */
typedef struct bigip_inventory_scan bigip_inventory_scan;
/** A batch of projected observations. */
typedef struct bigip_inventory_page bigip_inventory_page;
/** A continuation tied to exactly one scan. */
typedef struct bigip_inventory_cursor bigip_inventory_cursor;

typedef struct {
    const char *kind; /**< A concrete catalogue kind. */
    const char *partition; /**< NULL includes every observed partition. */
    const char *const *fields; /**< NULL is legal for zero fields. */
    size_t field_count;
    bool project_fields; /**< False keeps all fields. True with zero fields keeps identity and provenance. */
} bigip_inventory_query;

/** Index a local query. The resulting scan can outlive the snapshot. */
bigip_result bigip_inventory_snapshot_scan(const bigip_inventory_snapshot *snapshot,
                                            const bigip_inventory_query *request, const bigip_call *call,
                                            bigip_inventory_scan **scan, bigip_error **error);
/** One predicate in a native inventory search. */
typedef enum {
    BIGIP_INVENTORY_NAME,
    BIGIP_INVENTORY_FIELD_EQUALS,
    BIGIP_INVENTORY_FIELD_TEXT_CONTAINS,
    BIGIP_INVENTORY_FIELD_OPAQUE_CONTAINS,
    BIGIP_INVENTORY_FIELD_NULL,
    BIGIP_INVENTORY_FIELD_UNSET,
    BIGIP_INVENTORY_ADDRESS,
} bigip_inventory_criterion_type;

/** Compare the route domain as written, without assuming the partition default. */
typedef enum {
    BIGIP_INVENTORY_ANY_DOMAIN,
    BIGIP_INVENTORY_UNQUALIFIED_DOMAIN,
    BIGIP_INVENTORY_EXACT_DOMAIN,
} bigip_inventory_domain_match;

typedef struct {
    bigip_inventory_criterion_type type;
    const char *field; /**< Catalogue field for a field predicate. NULL searches all fields for an address. */
    const char *text; /**< Name, substring or IP address, according to type. */
    const bigip_data *value; /**< Typed comparison value for BIGIP_INVENTORY_FIELD_EQUALS. */
    uint8_t max_edits; /**< Allowed name edits, in addition to substring matches. */
    bigip_inventory_domain_match domain; /**< Route-domain selector for BIGIP_INVENTORY_ADDRESS. */
    uint32_t route_domain; /**< Domain number when the selector is BIGIP_INVENTORY_EXACT_DOMAIN. */
} bigip_inventory_criterion;

typedef struct {
    const char *kind; /**< NULL searches all observed kinds. */
    const char *partition; /**< NULL searches all observed partitions. */
    const bigip_inventory_criterion *criteria; /**< All predicates must match. */
    size_t criterion_count; /**< The number of readable search predicates, at least one. */
    const char *const *fields; /**< NULL is legal when field_count is zero. */
    size_t field_count;
    bool project_fields; /**< False keeps all fields. True with zero fields keeps identity and provenance. */
} bigip_inventory_search_query;

/** Search local evidence using typed predicates. The scan owns its continuation scope. */
bigip_result bigip_inventory_snapshot_search(const bigip_inventory_snapshot *snapshot,
                                             const bigip_inventory_search_query *query, const bigip_call *call,
                                             bigip_inventory_scan **scan, bigip_error **error);

/** Search locally using the SDK's tagged inventory query document.
 * The query has optional kind, partition and fields with required criteria. A
 * name criterion is {"type":"name","text":"checkout","max_edits":1}.
 * An address criterion can select a route domain with
 * {"type":"address","ip":"192.0.2.1","route_domain":{"mode":"exact","id":42}}.
 * The scan shares the snapshot revision and has an independent cursor.
 */
bigip_result bigip_inventory_snapshot_search_json(const bigip_inventory_snapshot *snapshot,
                                                  const char *query, const bigip_call *call,
                                                  bigip_inventory_scan **scan, bigip_error **error);
void bigip_inventory_scan_free(const bigip_inventory_scan *scan);
/** True when the source proved coverage of this query's collection. */
bool bigip_inventory_scan_has_coverage(const bigip_inventory_scan *scan);
/** The two scans share exactly the same pinned revision. */
bool bigip_inventory_scans_share_revision(const bigip_inventory_scan *first, const bigip_inventory_scan *second);

/** Read at most limit observations. NULL starts at the beginning.
 * A failed or cancelled page leaves the prior cursor usable.
 */
bigip_result bigip_inventory_scan_page(const bigip_inventory_scan *scan, size_t limit,
                                      const bigip_inventory_cursor *after, const bigip_call *call,
                                      bigip_inventory_page **page, bigip_error **error);
void bigip_inventory_page_free(const bigip_inventory_page *page);
size_t bigip_inventory_page_count(const bigip_inventory_page *page);
/** A borrowed observation valid while the page is alive. Query named parts separately. */
const bigip_observation *bigip_inventory_page_at(const bigip_inventory_page *page, size_t index);
/** A borrowed cursor valid while the page is alive, or NULL on exhaustion. */
const bigip_inventory_cursor *bigip_inventory_page_next(const bigip_inventory_page *page);
/** Copy a cursor to keep it after freeing its page. */
bigip_inventory_cursor *bigip_inventory_cursor_copy(const bigip_inventory_cursor *cursor);
void bigip_inventory_cursor_free(const bigip_inventory_cursor *cursor);
/** A transaction: a draft bound to a device and its journal. */
typedef struct bigip_transaction bigip_transaction;
/** A preview: the changes, the units and the blockers. */
typedef struct bigip_preview bigip_preview;
/** A durable run. */
typedef struct bigip_run bigip_run;
/** A transaction that ran each step before its switch and holds its locks. */
typedef struct bigip_prepared bigip_prepared;
/** The status of a run, from the journal. */
typedef struct bigip_run_status bigip_run_status;
/** The statuses of the runs that a recovery continued. */
typedef struct bigip_run_statuses bigip_run_statuses;
/** The outcome of a run. */
typedef struct bigip_outcome bigip_outcome;

/**
 * Opens a C adaptor for the drivers of each authority and the journal of their changes.
 *
 * Register each authority with @ref bigip_drivers_add "bigip_drivers_add()". The adaptor
 * retains its own drivers, so release the input driver list after the call. Use
 * @ref bigip_adaptor_device "bigip_adaptor_device()" to select the authority for reads and changes.
 *
 * The call waits synchronously. Pass NULL for an unlimited wait, or use
 * @ref bigip_call_new "bigip_call_new()" to set a limit. NULL providers keep the journal
 * in memory. Use @ref bigip_providers_journal "bigip_providers_journal()" and the same
 * authority setup when another process must reopen a run.
 *
 * Check for `BIGIP_SUCCEEDED` before using the owned adaptor in `*adaptor`. Release it with
 * @ref bigip_adaptor_free "bigip_adaptor_free()". On `BIGIP_FAILED`, read the available error
 * with @ref bigip_error_code "bigip_error_code()" and free it with
 * @ref bigip_error_free "bigip_error_free()". Pass NULL for `error` if you need only the status.
 *
 * @anchor c_adaptor_flow
 * <a href="../docs/design/api/adaptor.html#adaptor-flow-diagram">
 * <img src="../docs/guides/projection-flow.svg" alt="The adaptor reads through a driver and projects the result into a typed view">
 * </a>
 *
 * <a href="../python-api/glossary.html#term-Authority">Authority</a> ·
 * <a href="../python-api/glossary.html#term-Journal">Journal</a> ·
 * <a href="../docs/design/api/adaptor.html">Adaptor design</a>
 *
 * @anchor c_adaptor_fixture_open
 * The fixture registers a REST driver for `east-a`. The `check` helper reads and frees the
 * error on failure, then exits. The <a href="../bindings/c/docs/check-a-change.html#run-the-checked-change">
 * complete C example</a> then loads and checks a pool change.
 *
 * @snippet adaptor/checked_change.c open-adaptor
 */
bigip_result bigip_adaptor_open(const bigip_drivers *drivers, const bigip_providers *providers,
                                const bigip_call *call, bigip_adaptor **adaptor,
                                bigip_error **error);
/**
 * Frees an adaptor, and gives back the tokens of its iControl REST logins without a wait, see
 * bigip_logout_wait(). A device, a transaction or a run that it gave stays usable.
 */
void bigip_adaptor_free(bigip_adaptor *adaptor);
/**
 * Selects the device of a registered authority without contacting BIG-IP.
 * On `BIGIP_SUCCEEDED`, the caller owns `*device` and must release it with
 * @ref bigip_device_free "bigip_device_free()". It remains usable after the adaptor is freed.
 * An unknown authority returns `BIGIP_FAILED` with error code `bigip.adaptor.authority`.
 * Use @ref bigip_device_load "bigip_device_load()" to read that authority.
 */
bigip_result bigip_adaptor_device(const bigip_adaptor *adaptor, const char *authority,
                                  bigip_device **device, bigip_error **error);
/**
 * Opens an owned run handle by its run ID. Use the same durable journal and configured
 * authorities when reopening from another process. Free the handle with bigip_run_free().
 */
bigip_result bigip_adaptor_run(const bigip_adaptor *adaptor, const char *id,
                               const bigip_call *call, bigip_run **run, bigip_error **error);
/**
 * Opens the admitted run for a request ID in this adaptor's journal. Use bigip_adaptor_run()
 * when you have the run ID. Free the returned handle with bigip_run_free().
 */
bigip_result bigip_adaptor_run_for_request(const bigip_adaptor *adaptor, const char *request_id,
                                           const bigip_call *call, bigip_run **run, bigip_error **error);
/** Continues each run of the journal that has no final outcome. */
bigip_result bigip_adaptor_recover(const bigip_adaptor *adaptor, const bigip_call *call,
                                   bigip_run_statuses **statuses, bigip_error **error);
size_t bigip_run_statuses_count(const bigip_run_statuses *statuses);
const bigip_run_status *bigip_run_statuses_at(const bigip_run_statuses *statuses, size_t index);
void bigip_run_statuses_free(bigip_run_statuses *statuses);

/** Releases the caller's device handle returned by bigip_adaptor_device(). Accepts NULL. */
void bigip_device_free(bigip_device *device);
const char *bigip_device_authority(const bigip_device *device);
/** A reviewed encrypted UCS and the expected REST member. */
typedef struct {
    bigip_read_device device;
    const char *name; /**< NUL-terminated UCS basename in the catalogue area. */
    const char *sha256; /**< Reviewed NUL-terminated SHA-256 digest in hexadecimal. */
    uint64_t size; /**< Reviewed file length. */
} bigip_encrypted_ucs_request;

/** Caller-owned staging callbacks. Return false to stop; no receipt is returned.
 *  The write callback accepts the whole span on success. Its bytes are borrowed
 *  until it returns. Use flush to check completion of the staged output. */
typedef struct {
    void *context;
    bool (*write)(void *context, bigip_bytes part);
    bool (*flush)(void *context);
} bigip_ucs_writer;

/** Owns the evidence of a complete encrypted UCS download. */
typedef struct bigip_ucs_receipt bigip_ucs_receipt;

/** Borrowed receipt fields. Each span remains valid until receipt disposal. */
typedef struct {
    bigip_read_device device;
    uint64_t size;
    bigip_bytes sha256;
} bigip_ucs_receipt_info;

/**
 * Streams an existing encrypted UCS to private staging on the verified REST
 * session. The caller publishes only after getting a receipt, and discards
 * any unverified bytes on failure. The writer callbacks run synchronously
 * on the calling thread, even with a call budget. They must return and may
 * not unwind across this interface. The input spans, strings and context
 * remain live until the call returns. No callback or byte span is retained.
 */
bigip_result bigip_device_download_encrypted_ucs(const bigip_device *device,
    const bigip_encrypted_ucs_request *request, uint64_t max_bytes, const bigip_ucs_writer *writer,
    const bigip_call *call, bigip_ucs_receipt **out, bigip_error **error);

/** Lends the verified receipt fields. */
bool bigip_ucs_receipt_get_info(const bigip_ucs_receipt *receipt, bigip_ucs_receipt_info *out);
/** Frees the local receipt. */
void bigip_ucs_receipt_free(bigip_ucs_receipt *receipt);

/**
 * The key of an object of a catalogue kind, such as `ltm/pool`. The name of the only object of its
 * kind is empty. No I/O.
 */
bigip_result bigip_key_new(const char *kind, const char *name, bigip_key **key, bigip_error **error);
/** The same as bigip_key_new(), for a program that has a device. No I/O. */
bigip_result bigip_device_key(const bigip_device *device, const char *kind, const char *path,
                              bigip_key **key, bigip_error **error);
/**
 * The key of a part of the object, such as a member of a pool: `ltm/pool/members` and
 * `/Common/web1:80`. bigip_transaction_add() and bigip_transaction_delete() take it. The name is
 * the one of bigip_observation_part_name(). The key does not depend on `key`. No I/O.
 */
bigip_result bigip_key_part(const bigip_key *key, const char *kind, const char *name,
                            bigip_key **part, bigip_error **error);
/** A copy of a key that a view, a preview or a claim lends. Free it with bigip_key_free(). */
bigip_key *bigip_key_copy(const bigip_key *key);
/** The key of the object that has a part, lent until `key` is freed. NULL for a key of no part. */
const bigip_key *bigip_key_parent(const bigip_key *key);
const char *bigip_key_kind(const bigip_key *key);
const char *bigip_key_name(const bigip_key *key);
void bigip_key_free(bigip_key *key);

/** What a load reads. Give kinds, or keys, or both. */
typedef struct {
    const bigip_key *const *keys; /**< Objects by key. */
    size_t key_count; /**< Number of keys. */
    const char *const *follow; /**< Link paths to follow, such as `pool`. */
    size_t follow_count; /**< Number of link paths. */
    bool whole; /**< The account sees every partition, so a missing object is absent. */
    const bigip_call *call; /**< The call of the wait, or NULL. */
    const char *const *kinds; /**< Every object of each of these catalogue kinds. */
    size_t kind_count; /**< Number of kinds. */
    bool partial; /**< Keep the load if the device refuses a kind. See bigip_view_refused_at(). */
} bigip_load_options;

/**
 * @anchor device_load_c
 * Reads objects into an immutable view. The call waits synchronously.
 *
 * Select an authority with @ref bigip_adaptor_device "bigip_adaptor_device()". Set the kinds,
 * keys and paths to follow in @ref bigip_load_options. Keep the options and their inputs alive
 * until the call returns.
 *
 * On `BIGIP_SUCCEEDED`, the caller owns `*view`. Lookups in the view use the loaded evidence
 * without I/O. Observations from @ref bigip_view_get "bigip_view_get()" and their fields borrow
 * from the view. Keep the view alive until their last use, then call
 * @ref bigip_view_free "bigip_view_free()". On `BIGIP_FAILED`, inspect and free any returned
 * error with @ref bigip_error_code and @ref bigip_error_free.
 *
 * @anchor c_device_observation_flow
 * <a href="../docs/design/object-model.html#observation-flow-diagram">
 * <img src="../docs/guides/observation-flow.svg" alt="A device load returns evidence in a view">
 * </a>
 *
 * <a href="../python-api/glossary.html#term-Observation">Observation</a> ·
 * <a href="../python-api/glossary.html#term-View">View</a>
 *
 * @anchor c_device_archive_example
 * The <a href="../bindings/c/docs/read-a-snapshot.html#run-the-archive-example">complete C example</a>
 * opens a saved SCF. Its helper frees the adaptor after selecting the device. It then loads the
 * listener and follows the default pool, monitors and rules. The fixture shows
 * `/Tenant/App/backend`. The `check` helper reports and frees an error, then exits on failure.
 *
 * @snippet adaptor/archive.c c-archive-load
 */
bigip_result bigip_device_load(const bigip_device *device, const bigip_load_options *options,
                               bigip_view **view, bigip_error **error);
/** Uses the same selection and ownership as bigip_device_load(). That call reads fresh.
 * This call permits a cached answer if its age is below both `max_age_ms` and the driver's limit.
 * Use zero for fresh answers. A driver without a cache reads the source directly.
 * A kept answer describes an earlier observation. Transaction baselines and readback stay fresh. */
bigip_result bigip_device_load_kept(const bigip_device *device, const bigip_load_options *options,
                                    uint64_t max_age_ms, bigip_view **view, bigip_error **error);
/** The keys of the objects of a kind. */
typedef struct bigip_keys bigip_keys;
/** Reads the key of each object of a kind, such as `ltm/pool`, without its settings. The device
 *  answers. Free the keys with bigip_keys_free(). */
bigip_result bigip_device_names(const bigip_device *device, const char *kind, const bigip_call *call,
                                bigip_keys **keys, bigip_error **error);
/** As bigip_device_names(), and permits a cached answer by the rule of bigip_device_load_kept(). */
bigip_result bigip_device_names_kept(const bigip_device *device, const char *kind, uint64_t max_age_ms,
                                     const bigip_call *call, bigip_keys **keys, bigip_error **error);
size_t bigip_keys_count(const bigip_keys *keys);
/** A key, lent until you free the keys, or NULL. */
const bigip_key *bigip_keys_at(const bigip_keys *keys, size_t index);
void bigip_keys_free(bigip_keys *keys);

/** What a cache holds now. */
typedef struct {
    size_t entries; /**< Answers that it keeps. */
    size_t bytes; /**< Their approximate size. */
    uint64_t hits; /**< Answers that it gave. */
    uint64_t misses; /**< Questions that it asked the device. */
    size_t writes; /**< Writes that run or are in doubt. While there is one, the device answers. */
} bigip_cache_status;
/** The status of each cache in the driver of a device. */
typedef struct bigip_caches bigip_caches;
/** Gives the status of each cache, with an inner cache before the outer one. It does not ask the
 *  device. Free it with bigip_caches_free(). */
bigip_result bigip_device_caches(const bigip_device *device, bigip_caches **caches, bigip_error **error);
size_t bigip_caches_count(const bigip_caches *caches);
/** The status of a cache, lent until you free the statuses, or NULL. */
const bigip_cache_status *bigip_caches_at(const bigip_caches *caches, size_t index);
void bigip_caches_free(bigip_caches *caches);
/** Empties each cache of the device, for example after a change in the Configuration utility. */
bigip_result bigip_device_clear_caches(const bigip_device *device, bigip_error **error);

/** The software of a device. */
typedef struct {
    const char *version; /**< Version, such as `21.1.0`. */
    const char *build; /**< Build. */
} bigip_software;
/** Reads the software of a device. It is one small read, so it also shows if the device answers. An
 *  archive fails. Free it with bigip_software_free(). */
bigip_result bigip_software_read(const bigip_device *device, const bigip_call *call,
                                 const bigip_software **software, bigip_error **error);
void bigip_software_free(const bigip_software *software);

/** The role of an account in a partition. */
typedef struct {
    const char *partition; /**< Partition, or `all-partitions`. */
    const char *role; /**< Role, such as `operator`. */
} bigip_partition_role;
/** What an account can see. */
typedef struct {
    const char *account; /**< Name, or NULL for a device without an account, such as an archive. */
    const char *shell; /**< Shell, such as `tmsh`, or NULL. */
    const bigip_partition_role *roles; /**< Roles, by partition. */
    size_t role_count; /**< Number of roles. */
    bool sees_all_partitions; /**< The account sees every partition. */
} bigip_access;
/** Reads what the account of the first connection can see. Free it with bigip_access_free(). */
bigip_result bigip_access_read(const bigip_device *device, const bigip_call *call,
                               const bigip_access **access, bigip_error **error);
void bigip_access_free(const bigip_access *access);

/** Reads the version and the build as JSON. It is one small read, so it also shows if the device
 *  answers. An archive fails. Free the result with bigip_text_free(). */
bigip_result bigip_device_identity(const bigip_device *device, const bigip_call *call, char **json,
                                   bigip_error **error);
/** Reads what the account of the first connection can see, as JSON: account, shell, roles by
 *  partition and sees_all_partitions. It is `null` for a device without an account, such as an
 *  archive. Free the result with bigip_text_free(). */
bigip_result bigip_device_access(const bigip_device *device, const bigip_call *call, char **json,
                                 bigip_error **error);
/** Probes a bootstrap password token on the REST driver's configured account.
 *  JSON contains state (active, expired or unconfirmed) and http_status.
 *  Free the result with bigip_text_free(). */
bigip_result bigip_device_first_contact(const bigip_device *device,
                                        const bigip_secret_token *current, const bigip_call *call,
                                        char **json, bigip_error **error);
/** Reads local baseline readiness. Unknown MCP phase or flags are JSON null.
 *  Free the result with bigip_text_free(). */
bigip_result bigip_device_baseline_readiness(const bigip_device *device, const bigip_call *call,
                                             char **json, bigip_error **error);
/** Reads the running licence status as JSON with nullable fields. Free it with bigip_text_free(). */
bigip_result bigip_device_license_status(const bigip_device *device, const bigip_call *call,
                                         char **json, bigip_error **error);
/* Reads one ConfigSync group identified by its full path. Free the JSON with bigip_text_free. */
bigip_result bigip_device_config_sync_group(const bigip_device *device, const char *group,
    const bigip_call *call, char **out, bigip_error **error);

/** Reads management DNS or NTP through tmsh. Free the JSON with bigip_text_free(). */
bigip_result bigip_device_network_settings(const bigip_device *device, const char *service,
                                            const bigip_call *call, char **json, bigip_error **error);
/** Reads staged images and boot volume status through tmsh. Free the JSON with bigip_text_free(). */
bigip_result bigip_device_software_inventory(const bigip_device *device, const bigip_call *call,
                                             char **json, bigip_error **error);
/** Reads the installed Declarative Onboarding (DO) extension. JSON contains version,
 *  schema_current and schema_minimum. A device without DO gives a not-found error.
 *  Free the result with bigip_text_free(). */
bigip_result bigip_device_onboarding_extension(const bigip_device *device, const bigip_call *call,
                                               char **json, bigip_error **error);
/** An owned observation of the installed Declarative Onboarding extension. */
typedef struct bigip_onboarding_extension bigip_onboarding_extension;
/** Reads the installed extension. A device without DO gives a not-found error. */
bigip_result bigip_onboarding_extension_read(const bigip_device *device, const bigip_call *call,
                                              bigip_onboarding_extension **extension, bigip_error **error);
/** Frees the extension observation. NULL is safe. */
void bigip_onboarding_extension_free(bigip_onboarding_extension *extension);
/** Borrows the version until the extension is freed. NULL if the extension is NULL. */
const char *bigip_onboarding_extension_version(const bigip_onboarding_extension *extension);
/** Borrows the newest accepted schema version. NULL if the extension is NULL. */
const char *bigip_onboarding_extension_schema_current(const bigip_onboarding_extension *extension);
/** Borrows the oldest accepted schema version. NULL if the extension is NULL. */
const char *bigip_onboarding_extension_schema_minimum(const bigip_onboarding_extension *extension);

/** Shows what a deployment of the DO document would change, without a change of the device. The JSON
 *  has names and no values. bindings/c/docs/index.md has its members. Free it with bigip_text_free(). */
bigip_result bigip_device_onboarding_preview(const bigip_device *device, const char *document,
                                             const bigip_call *call, char **json, bigip_error **error);
/** Reads the objects that the DO document names, and gives the values of now and after for each native
 *  field that the document sets. It changes nothing. The JSON has no secret. bindings/c/docs/index.md
 *  has its members. Free it with bigip_text_free(). */
bigip_result bigip_device_onboarding_changes(const bigip_device *device, const char *document,
                                             const bigip_call *call, char **json, bigip_error **error);
/**
 * The copy that traffic uses in the place of a WAF policy or an access profile, after a change through
 * a copy, and the digest of its state, which changes with each change of the copy. Both are NULL when
 * traffic uses the object itself, or neither. Free the key with bigip_key_free() and the version with
 * bigip_text_free(). It fails with `bigip.copy.superseded` if the records of the SDK do not name the
 * one copy that traffic uses.
 */
bigip_result bigip_device_present_copy(const bigip_device *device, const bigip_key *original,
                                       const bigip_call *call, bigip_key **copy, char **version,
                                       bigip_error **error);
/** Reads the result of one DO task from its UUID. JSON contains id, state (running, succeeded, failed or
 *  unknown), result_code, rolled_back and message_id. Free the result with bigip_text_free(). */
bigip_result bigip_device_onboarding_task(const bigip_device *device, const char *id,
                                          const bigip_call *call, char **json, bigip_error **error);
/** An owned result of reading one Declarative Onboarding task. */
typedef struct bigip_onboarding_task bigip_onboarding_task;
/** Task states. The unknown state gives no evidence of success. */
typedef uint32_t bigip_onboarding_task_state;
enum {
    BIGIP_ONBOARDING_TASK_UNKNOWN = 0,
    BIGIP_ONBOARDING_TASK_RUNNING = 1,
    BIGIP_ONBOARDING_TASK_SUCCEEDED = 2,
    BIGIP_ONBOARDING_TASK_FAILED = 3,
};
/** Reads the result of one task from its UUID on this device. Does not start a task. */
bigip_result bigip_onboarding_task_read(const bigip_device *device, const char *id,
                                       const bigip_call *call, bigip_onboarding_task **task, bigip_error **error);
/** Frees the task observation. NULL is safe. */
void bigip_onboarding_task_free(bigip_onboarding_task *task);
/** Borrows the verified UUID until the task is freed. NULL if the task is NULL. */
const char *bigip_onboarding_task_id(const bigip_onboarding_task *task);
/** Returns the reported state, or BIGIP_ONBOARDING_TASK_UNKNOWN for NULL. */
bigip_onboarding_task_state bigip_onboarding_task_get_state(const bigip_onboarding_task *task);
/** Writes the task body result code when present. Returns false without writing for an absent code or NULL. */
bool bigip_onboarding_task_result_code(const bigip_onboarding_task *task, uint16_t *value);
/** True when the response reports rollback. The restore can be incomplete. */
bool bigip_onboarding_task_rolled_back(const bigip_onboarding_task *task);
/** Borrows the message identifier until the task is freed. NULL when absent. */
const char *bigip_onboarding_task_message_id(const bigip_onboarding_task *task);

/** Reads a scoped persistence count through protected tmsh.
 *  Query JSON has "by" (client, node or pool_member) and "address" with "ip"
 *  and optional "route_domain". Pool members also require "pool" and "port".
 *  The result contains device identity, query, read start time, and record
 *  count. Free it with bigip_text_free(). */
bigip_result bigip_device_persistence_count(const bigip_device *device, const char *query,
                                            const bigip_call *call, char **json, bigip_error **error);
/** Selects the persistence endpoint or exact pool member. */
typedef uint32_t bigip_persistence_scope;
enum {
    BIGIP_PERSISTENCE_CLIENT = 1,
    BIGIP_PERSISTENCE_NODE = 2,
    BIGIP_PERSISTENCE_POOL_MEMBER = 3,
};

/** Input to a scoped persistence count. */
typedef struct {
    const char *pool; /**< Fully qualified pool for a member. NULL otherwise. */
    bigip_persistence_scope by; /**< How to match the address. */
    uint32_t route_domain; /**< Valid if has_route_domain is true. */
    uint8_t ip_bytes[16]; /**< Network order. IPv4 uses the first 4 bytes. */
    uint16_t port; /**< Nonzero member port. Zero for client and node queries. */
    uint8_t family; /**< 4 for IPv4, 6 for IPv6. */
    bool has_route_domain; /**< Distinguishes an explicit zero from an omitted route domain. */
} bigip_persistence_query;

typedef struct bigip_persistence_count bigip_persistence_count;

/** Evidence borrowed from a typed count. */
typedef struct {
    bigip_read_device device; /**< Physical member verified before and after the read. */
    uint64_t read_started_seconds; /**< Host read-start time, in seconds since the Unix epoch. */
    uint32_t read_started_nanoseconds; /**< Fraction of a second. */
    uint64_t records; /**< Exact count. */
} bigip_persistence_info;

/** Reads a scoped persistence count through protected tmsh. Free the result with
 *  bigip_persistence_count_free(). A successful read exposes no native rows or keys. */
bigip_result bigip_device_read_persistence_count(const bigip_device *device,
                                                 const bigip_persistence_query *query,
                                                 const bigip_call *call,
                                                 bigip_persistence_count **count, bigip_error **error);
/** Frees a typed count. NULL is safe. */
void bigip_persistence_count_free(bigip_persistence_count *count);
/** Copies the borrowed view. Returns false without writing if either argument is NULL. */
bool bigip_persistence_count_info(const bigip_persistence_count *count, bigip_persistence_info *info);

/** Reads a statistics facet for a kind against a loaded view of this device.
 *  JSON contains authority, samples, unjoined rows and refused fields.
 *  Each sample includes a recursive object key, source, epoch, time_unix_ns
 *  (decimal text when known), and values by statistic ID as numbers or text.
 *  Free the result with bigip_text_free(). */
bigip_result bigip_device_statistics(const bigip_device *device, const bigip_view *view,
                                     const char *kind, const bigip_call *call,
                                     char **json, bigip_error **error);
/** Same facet with integer values encoded as {"integer":"decimal"} for JSON consumers with
 *  fixed-precision numbers. Free the result with bigip_text_free(). */
bigip_result bigip_device_statistics_tagged(const bigip_device *device, const bigip_view *view,
                                            const char *kind, const bigip_call *call,
                                            char **json, bigip_error **error);
/**
 * The view of a document of the Declarative API: each resource is an object of its native kind, with
 * its types and its links. No I/O, and no device. The document does not have to be one that the
 * device accepts.
 *
 * An object has its full name in the folder of the application. A short name of another object is
 * opaque, because only the device can tell which object it finds. A field that the document does not
 * give fails in bigip_view_check_field() with `bigip.view.not-provided`. A secret has no text.
 * @param authority Name for the objects, or NULL.
 * @param document JSON text of the document.
 * @param view View. Free it with bigip_view_free().
 * @param error Error if the text is not such a document. It has no value of the document.
 */
bigip_result bigip_declared_view(const char *authority, const char *document, bigip_view **view,
                                 bigip_error **error);
/**
 * The object of a resource, in a view from bigip_declared_view(). It fails for a resource that is no
 * object, such as one with an unknown kind, and for an index after the last resource.
 * @param view View of the document.
 * @param index Index of the resource in `resources` of the document.
 * @param key Object, lent until the view is freed.
 * @param error Error if the call fails.
 */
bigip_result bigip_view_declared(const bigip_view *view, size_t index, const bigip_key **key,
                                 bigip_error **error);
/**
 * The view of the native objects that an engine document sets, with their types and their links. No
 * I/O, and no device. The document does not have to be one that the engine accepts.
 *
 * A field that the document does not give is unread. A secret has no text, and an SNMP community has
 * a name such as `hidden-1`.
 * @param engine `do`, for Declarative Onboarding, or `declarative-api`.
 * @param authority Name for the objects, or NULL.
 * @param document JSON text of the document.
 * @param device Name of the object of the device itself, such as `/Common/bigip1.example.test`, or
 *   NULL. Without it, an object that is the device gives the error `bigip.document.device`.
 * @param view View. Free it with bigip_view_free().
 * @param error Error if the text is not JSON. It has no value of the document.
 */
bigip_result bigip_document_view(const char *engine, const char *authority, const char *document,
                                 const char *device, bigip_view **view, bigip_error **error);
/**
 * An object that a block sets, in a view from bigip_document_view(). An object without a name fails,
 * and does not hide the next one.
 * @param view View of the document.
 * @param pointer JSON pointer of the block, such as `/Common/internal`. A block whose name is a secret
 *   has a name such as `hidden-1`, by its place among them in the document.
 * @param index Index of the object. The main object of the block is the first one.
 * @param key Object, lent until the view is freed. NULL after the last one.
 * @param error Error if the call fails.
 */
bigip_result bigip_view_document_object(const bigip_view *view, const char *pointer, size_t index,
                                        const bigip_key **key, bigip_error **error);
/** Releases the view. Observations and other values borrowed from it become invalid. */
void bigip_view_free(bigip_view *view);
const char *bigip_view_authority(const bigip_view *view);
/** The time of the oldest answer in the view, in milliseconds after the start of 1970 in UTC. It is
 *  older than the load if a cache gave the answer. Returns false if the source does not tell it. */
bool bigip_view_read_at(const bigip_view *view, int64_t *unix_ms);
size_t bigip_view_count(const bigip_view *view);
/**
 * The view as JSON: each object with its values, its links and its parts, and what the view covers.
 * It is for a binding in another language, which makes its typed objects from it. Free it with
 * bigip_text_free().
 */
bigip_result bigip_view_json(const bigip_view *view, char **json, bigip_error **error);
/** Object by index, in key order, or NULL. */
const bigip_observation *bigip_view_at(const bigip_view *view, size_t index);
/** Object or part of a key, or NULL if the view does not have it. */
const bigip_observation *bigip_view_get(const bigip_view *view, const bigip_key *key);

/**
 * The object with a full path and one of some kinds, such as the target of a link in a document. It
 * fails with `bigip.view.not-loaded` if the load did not read a kind that the object can have, and
 * with `bigip.view.not-found` if the device does not have the object. No I/O.
 * @param view View of the device.
 * @param kinds Kinds that the object can have, such as `ltm/pool`. `ltm/monitor/` with a star at its
 *     end is each kind of monitor.
 * @param count Number of kinds. 0 is each kind.
 * @param path Full path of the object, such as `/Common/http`.
 * @param key Object, lent until the view is freed.
 * @param error Error if the call fails.
 */
bigip_result bigip_view_named(const bigip_view *view, const char *const *kinds, size_t count,
                              const char *path, const bigip_key **key, bigip_error **error);
/** Number of kinds that the device refused in a partial load. */
size_t bigip_view_refused_count(const bigip_view *view);
/** One kind that the device refused, or NULL. bigip_view_check_kind() gives its error. */
const char *bigip_view_refused_at(const bigip_view *view, size_t index);

/** The links of a field, or the users of an object. */
typedef struct bigip_links bigip_links;
/**
 * The links of a field of an object, in the order of the device. No I/O. It fails with the typed
 * error of bigip_view_check_field() when the field has no value to read. A link that leads to no
 * object has its own error, and does not hide the others.
 * @param view View of the object.
 * @param key Object, or a part of it.
 * @param field Catalogue name of the field, such as `default-pool` or `profiles`.
 * @param through Link field of each part, such as `profile`, if the field has parts that are links
 *     with settings. NULL if the field itself is the link.
 * @param kind Gives only the targets of this kind. A link that leads to no object is then in the
 *     list only if its target can have this kind. NULL gives each link.
 * @param links Links. Free them with bigip_links_free().
 * @param error Error if the call fails.
 */
bigip_result bigip_view_links(const bigip_view *view, const bigip_key *key, const char *field,
                              const char *through, const char *kind, bigip_links **links,
                              bigip_error **error);
/** Each object of the view that links to an object, with the field of its link. No I/O. */
bigip_result bigip_view_users(const bigip_view *view, const bigip_key *key, bigip_links **links,
                              bigip_error **error);
size_t bigip_links_count(const bigip_links *links);
/** Full path that the link gives, also for a link that leads to no object. NULL if it has none. */
const char *bigip_links_name_at(const bigip_links *links, size_t index);
/** Key of the target or of the user, or NULL for a link that leads to no object. */
const bigip_key *bigip_links_key_at(const bigip_links *links, size_t index);
/** Catalogue name of the field that has the link. */
const char *bigip_links_field_at(const bigip_links *links, size_t index);
/** Why the link leads to no object, or NULL. */
const bigip_error *bigip_links_error_at(const bigip_links *links, size_t index);
/** Short reason of a link that leads to no object: `not-configured`, `not-found` or `not-loaded`.
 *  NULL for a link to an object. */
const char *bigip_links_reason_at(const bigip_links *links, size_t index);
/** True if the load read every kind that can use the object, so the list has each user. */
bool bigip_links_complete(const bigip_links *links);
/** Frees the links with each name, key and error that they lent. */
void bigip_links_free(bigip_links *links);
/**
 * Why a field has no value to read: the load did not read it, the source does not give it, the
 * source cannot read it, or the account cannot see it. The error names the object, the field and
 * the source. It succeeds for a field that has a value or is not set. No I/O.
 */
bigip_result bigip_view_check_field(const bigip_view *view, const bigip_key *key, const char *field,
                                    bigip_error **error);
/**
 * Why a list of the parts of an object would mislead: the source did not give every part. The field
 * has the parts, such as `members`, and the kind is theirs, such as `ltm/pool/members`. The field can
 * have nested blocks too, such as `explicit-proxy`. It succeeds if
 * the list is right, also for an object with no part. No I/O.
 */
bigip_result bigip_view_check_parts(const bigip_view *view, const bigip_key *key, const char *field,
                                    const char *kind, bigip_error **error);
/**
 * Why a list of the objects of a kind in the view would mislead: the device refused the kind, or the
 * view has no such object and the load did not read the kind. A kind of parts is an error too: read the
 * parts from their object. It succeeds if the list is right, also for a kind with no object. Call it before you list the objects of a kind. No I/O.
 */
bigip_result bigip_view_check_kind(const bigip_view *view, const char *kind, bigip_error **error);
/**
 * Why the view cannot tell if an object exists: the device refused its kind, or the load did not read
 * the object. It succeeds for an object of the view, and for one that the device does not have. Use it
 * when bigip_view_get() gives NULL. Pass NULL as the name of the only object of its kind. No I/O.
 */
bigip_result bigip_view_check_object(const bigip_view *view, const char *kind, const char *name,
                                     bigip_error **error);
/**
 * Whether a certificate and a key have the same public key. It fails if a source does not give one
 * of the two public keys, such as for a key with a passphrase. No I/O.
 */
bigip_result bigip_view_is_pair(const bigip_view *certificate_view, const bigip_key *certificate,
                                const bigip_view *key_view, const bigip_key *key, bool *pair,
                                bigip_error **error);

/** A database variable (`sys/db`) in its own type. */
typedef struct bigip_variable bigip_variable;

/** Type of the value of a database variable. */
typedef uint32_t bigip_variable_type;
enum {
    BIGIP_VARIABLE_UNSET = 0, /**< No value: the device shows `<null>`. */
    BIGIP_VARIABLE_FLAG, /**< One of two opposite words, such as `enable` and `disable`. */
    BIGIP_VARIABLE_WORD, /**< One of the words of the range. */
    BIGIP_VARIABLE_NUMBER, /**< A whole number that `number` can have. */
    BIGIP_VARIABLE_LARGE_NUMBER, /**< A whole number above INT64_MAX, in `large_number`. */
    BIGIP_VARIABLE_ADDRESS, /**< An address, with its route domain if it has one. */
    BIGIP_VARIABLE_PORTS, /**< Ports, as the device writes them. */
    BIGIP_VARIABLE_TEXT, /**< Text, also for a range that the library does not know. */
    BIGIP_VARIABLE_OUTSIDE /**< A text that the device has and that its range does not permit. */
};

/** A value of a database variable. Only the members of its type are read. */
typedef struct {
    bigip_variable_type type; /**< Type. */
    bool flag; /**< FLAG. */
    int64_t number; /**< NUMBER. */
    uint64_t large_number; /**< LARGE_NUMBER. */
    const char *text; /**< The value as text for each type but UNSET. NULL for a limit of a range. */
} bigip_variable_value;

/** Type of the range of a database variable. */
typedef uint32_t bigip_variable_range_type;
enum {
    BIGIP_RANGE_OTHER = 0, /**< A range that the library does not know: read `text`. */
    BIGIP_RANGE_WORDS, /**< One of `words`. */
    BIGIP_RANGE_INTEGER, /**< A whole number from `min` to `max`. */
    BIGIP_RANGE_TEXT, /**< Text with `min` to `max` characters. */
    BIGIP_RANGE_ADDRESS, /**< An address. */
    BIGIP_RANGE_PORTS /**< Ports. */
};

/** The values that the device permits for a database variable. */
typedef struct {
    bigip_variable_range_type type; /**< Type. */
    bigip_variable_value min; /**< INTEGER and TEXT. UNSET if the device gives no limit. */
    bigip_variable_value max; /**< INTEGER and TEXT. UNSET if the device gives no limit. */
    const char *const *words; /**< WORDS. */
    size_t word_count; /**< Number of words. */
    const char *text; /**< The range as text, for a person. */
} bigip_variable_range;

/**
 * The value of a database variable in its type, from the range of the device. No I/O. It fails with
 * the typed error of bigip_view_check_field() if the source does not give the value or the range,
 * such as an SCF, and for the value of a secret.
 * @param view View of the variable.
 * @param key Variable, such as `ui.advisory.color` of the kind `sys/db`.
 * @param variable Value. Free it with bigip_variable_free().
 * @param error Error if the call fails.
 */
bigip_result bigip_view_variable(const bigip_view *view, const bigip_key *key,
                                 bigip_variable **variable, bigip_error **error);
/** The default of the device in its type, as bigip_view_variable() gives the value. */
bigip_result bigip_view_variable_default(const bigip_view *view, const bigip_key *key,
                                         bigip_variable **variable, bigip_error **error);
/** The range alone, also for a secret. bigip_variable_get() then gives BIGIP_VARIABLE_UNSET. */
bigip_result bigip_view_variable_range(const bigip_view *view, const bigip_key *key,
                                       bigip_variable **variable, bigip_error **error);
/** The value. It stays valid until bigip_variable_free(). */
const bigip_variable_value *bigip_variable_get(const bigip_variable *variable);
/** The values that the device permits. They stay valid until bigip_variable_free(). */
const bigip_variable_range *bigip_variable_permits(const bigip_variable *variable);
/** Frees the variable with everything that it lent. */
void bigip_variable_free(bigip_variable *variable);

/**
 * The same links as bigip_view_links() gives, but the view lends them until bigip_view_free(). So do
 * not free them. NULL if the call fails. The headers of the model use the functions with `lend`.
 */
const bigip_links *bigip_view_lend_links(const bigip_view *view, const bigip_key *key,
                                         const char *field, const char *through, const char *kind,
                                         bigip_error **error);
/** The same users as bigip_view_users() gives, lent by the view. NULL if the call fails. */
const bigip_links *bigip_view_lend_users(const bigip_view *view, const bigip_key *key,
                                         bigip_error **error);
/** Address of a text such as `10.0.0.1%5` or `any6`, lent by the view. NULL for another text. */
const bigip_endpoint *bigip_view_lend_address(const bigip_view *view, const char *text);
/** Address and port of a text, lent by the view. NULL for another text. */
const bigip_endpoint *bigip_view_lend_endpoint(const bigip_view *view, const char *text);
/** Network of a text, lent by the view. NULL for another text. */
const bigip_network *bigip_view_lend_network(const bigip_view *view, const char *text);
/** Destination of a monitor, such as `*:80`, lent by the view. NULL for another text. */
const bigip_probe_target *bigip_view_lend_probe_target(const bigip_view *view, const char *text);
/** Monitor policy of a text, lent by the view. NULL for another text. */
const bigip_monitor_policy *bigip_view_lend_monitor_policy(const bigip_view *view, const char *text);
/** The endpoint that bigip_pool_member_endpoint() gives, lent by the view. NULL if unresolved. */
const bigip_endpoint *bigip_view_lend_member_endpoint(const bigip_view *view, const char *name,
                                                      const char *address);
/** Always fails: the error of a text that does not fit a field, `bigip.view.not-recognised`. */
bigip_result bigip_view_misfit(const bigip_key *key, const char *field, const char *text,
                               bigip_error **error);

/** State of a field. */
typedef uint32_t bigip_field_state;
enum {
    BIGIP_FIELD_KNOWN = 0, /**< The field has a value. */
    BIGIP_FIELD_NULL, /**< The source gave an explicit null. */
    BIGIP_FIELD_UNSET, /**< The source proved that the field is not set. */
    BIGIP_FIELD_UNREAD, /**< The source did not give the field. */
    BIGIP_FIELD_OPAQUE /**< A value that the catalogue does not describe, as the source wrote it. */
};

/** One field of an observation. */
typedef struct {
    const char *name; /**< Catalogue name. */
    bigip_field_state state; /**< State. */
    bigip_data value; /**< Value of a KNOWN field, and the text of an OPAQUE one. */
} bigip_field;

const bigip_key *bigip_observation_key(const bigip_observation *observation);
/** Source of the facts, such as `rest` or `archive`. */
const char *bigip_observation_source(const bigip_observation *observation);
/** 1 if the object exists, 0 if a read proved that it does not, -1 if no source can tell. */
int32_t bigip_observation_presence(const bigip_observation *observation);
/** Revision of the object, if the source gives one. */
bool bigip_observation_revision(const bigip_observation *observation, uint64_t *revision);
/** Object classification from observed evidence. */
typedef uint32_t bigip_classification_kind;
enum {
    BIGIP_CLASSIFICATION_UNKNOWN = 0, /**< The evidence does not establish a class. */
    BIGIP_CLASSIFICATION_SYSTEM, /**< The marker identifies a system object. */
    BIGIP_CLASSIFICATION_USER /**< The marker identifies an object outside the system set. */
};

/** Classification and its evidence. Strings, when present, borrow the observation. */
typedef struct {
    bigip_classification_kind kind;
    const char *field; /**< Catalogue name of the marker, or NULL if unknown. */
    const char *source; /**< Source of the marker, or NULL if unknown. */
    uint64_t revision; /**< Observed marker revision, valid if has_revision is true. */
    bool has_revision;
} bigip_classification;

/** Classifies an observation without I/O. A NULL observation gives UNKNOWN. */
bigip_classification bigip_observation_classification(const bigip_observation *observation);
size_t bigip_observation_field_count(const bigip_observation *observation);
/** Field by index, in name order, or NULL. */
const bigip_field *bigip_observation_field_at(const bigip_observation *observation, size_t index);
/** Field by catalogue name, or NULL if the source did not give it. */
const bigip_field *bigip_observation_field(const bigip_observation *observation, const char *name);
/** Number of parts, such as the members of a pool. */
size_t bigip_observation_part_count(const bigip_observation *observation);
const bigip_observation *bigip_observation_part_at(const bigip_observation *observation,
                                                   size_t index);
const char *bigip_observation_part_name(const bigip_observation *observation, size_t index);
/**
 * Name of a field with nested blocks by index, in name order, or NULL after the last. An example is
 * `explicit-proxy` of an HTTP profile.
 */
const char *bigip_observation_block_field_at(const bigip_observation *observation, size_t index);
/**
 * Nested block of a field by index, in the order of the source, or NULL after the last. The block
 * has fields, and can have blocks too. Its key is a part of the object: the name is empty for a field
 * with one block, and the position from 0 for a list whose blocks have no name. When there is no
 * block, bigip_view_check_parts() tells if the source did not give the field.
 */
const bigip_observation *bigip_observation_block_at(const bigip_observation *observation,
                                                    const char *field, size_t index);
/**
 * The driver that gave a field: the source of the observation, or another driver of the device
 * when the first does not give the field.
 */
const char *bigip_observation_field_source(const bigip_observation *observation,
                                           const char *name);

/** One field that two drivers of a device give with different values. */
typedef struct {
    const bigip_key *key; /**< The object or the part. */
    const char *field; /**< Catalogue name. */
    const char *kept_source; /**< The first driver in the order of the drivers. */
    const bigip_field *kept; /**< The value that the view keeps, or NULL. */
    const char *source; /**< The other driver. */
    const bigip_field *other; /**< The value of the other driver. */
} bigip_difference;

/** Number of differences: one for each other driver of each field. */
size_t bigip_view_difference_count(const bigip_view *view);
/** Difference by index, lent until the view is freed, or NULL. */
const bigip_difference *bigip_view_difference_at(const bigip_view *view, size_t index);

/** A transaction on the device. `request_id` can be NULL. No I/O. */
bigip_result bigip_device_transaction(const bigip_device *device, const char *request_id,
                                      bigip_transaction **transaction, bigip_error **error);
/** A device baseline transaction for one module. No I/O. */
bigip_result bigip_device_provisioning(const bigip_device *device, const char *module,
                                      const char *level, const char *request_id,
                                      bigip_transaction **transaction, bigip_error **error);
/** Drafts a change to the management DNS or NTP lists in settings JSON. No I/O. */
bigip_result bigip_device_network_baseline(const bigip_device *device, const char *settings,
                                            const char *request_id, bigip_transaction **transaction,
                                            bigip_error **error);
/** Drafts installation of a staged ISO on an inactive boot volume. No I/O. */
bigip_result bigip_device_software_install(const bigip_device *device, const char *image,
                                           const char *sha256, const char *volume,
                                           const char *request_id, bigip_transaction **transaction,
                                           bigip_error **error);
/** Drafts an expired management password replacement from versioned tokens. No I/O. */
bigip_result bigip_device_first_contact_password(const bigip_device *device,
                                                const bigip_secret_token *current,
                                                const bigip_secret_token *replacement,
                                                const char *request_id,
                                                bigip_transaction **transaction, bigip_error **error);
/** Drafts Declarative Onboarding from reviewed JSON and a versioned document token. */
bigip_result bigip_device_onboarding(const bigip_device *device, const char *reviewed,
                                     const bigip_secret_token *token, const char *request_id,
                                     bigip_transaction **transaction, bigip_error **error);
/** Plans a device extension package install or uninstall. */
bigip_result bigip_device_extension_package(const bigip_device *device, const char *action,
                                            const char *package, const char *request_id,
                                            bigip_transaction **transaction, bigip_error **error);
/** Plans a device extension upgrade from a reviewed exact RPM identity. */
bigip_result bigip_device_extension_upgrade(const bigip_device *device, const char *previous,
                                            const char *replacement, const char *request_id,
                                            bigip_transaction **transaction, bigip_error **error);
/** Plans an install when previous is NULL, or an upgrade, with a staged RPM SHA-256 digest. */
bigip_result bigip_device_extension_with_digest(const bigip_device *device, const char *package,
                                                const char *previous, const char *digest,
                                                const char *request_id,
                                                bigip_transaction **transaction, bigip_error **error);
/** Drafts an unbound iApps LX instance from a reviewed template and versioned inputs. */
bigip_result bigip_device_iapps_lx_creation(const bigip_device *device, const char *name,
                                           const char *template_id, uint64_t generation,
                                           const bigip_secret_token *inputs, const char *owner,
                                           const char *request_id, bigip_transaction **transaction,
                                           bigip_error **error);
/** Drafts an input replacement on an existing iApps LX workload. */
bigip_result bigip_device_iapps_lx_input_update(const bigip_device *device, const char *block_id,
                                               const bigip_secret_token *inputs, const char *owner,
                                               const char *request_id, bigip_transaction **transaction,
                                               bigip_error **error);
/** Plans activation, deactivation or deletion of one iApps LX workload block. */
bigip_result bigip_device_iapps_lx_lifecycle(const bigip_device *device, const char *block_id,
                                            const char *action, const char *owner, const char *request_id,
                                            bigip_transaction **transaction, bigip_error **error);
/** Plans a classic iApp creation from a reviewed template and versioned parameter reference. */
bigip_result bigip_device_iapp_creation(const bigip_device *device, const char *name,
                                        const char *template_name, uint64_t generation,
                                        const bigip_secret_token *parameters, const char *owner,
                                        const char *request_id, bigip_transaction **transaction,
                                        bigip_error **error);
/** Plans classic iApp reconfiguration with a reviewed template and versioned inputs. */
bigip_result bigip_device_iapp_reconfiguration(const bigip_device *device, const char *name,
                                               const char *template_name, uint64_t generation,
                                               const bigip_secret_token *parameters, const char *owner,
                                               const char *request_id, bigip_transaction **transaction,
                                               bigip_error **error);
/** Drafts irreversible retirement of one classic iApp service. */
bigip_result bigip_device_iapp_retirement(const bigip_device *device, const char *name,
                                          const char *owner, const char *request_id,
                                          bigip_transaction **transaction, bigip_error **error);
/** Plans a Declarative API workload from JSON. No I/O. */
bigip_result bigip_device_declared_workload(const bigip_device *device, const char *document,
                                            const char *owner, const char *request_id,
                                            bigip_transaction **transaction, bigip_error **error);
/** Drafts deployment for one AS3 tenant from JSON. The declaration owns the tenant's entire partition. No I/O. */
bigip_result bigip_device_as3_workload(const bigip_device *device, const char *document, const char *tenant,
                                       const char *owner, const char *request_id,
                                       bigip_transaction **transaction, bigip_error **error);
/** Drafts irreversible retirement of one Declarative API application at /partition/name with an explicit owner. No I/O. */
bigip_result bigip_device_declared_retirement(const bigip_device *device, const char *path,
                                              const char *owner, const char *request_id,
                                              bigip_transaction **transaction, bigip_error **error);
/** Plans a native workload document with role-to-authority placement. No I/O. */
bigip_result bigip_device_workload(const bigip_device *device, const char *document,
                                   const char *placement, const char *request_id,
                                   bigip_transaction **transaction, bigip_error **error);
/** Reads the state that the device reports for each object and entry that a native workload writes.
 *  It changes no run. The JSON is a list of object, state (available, offline, absent or unknown),
 *  no_status (unsupported, denied, not-reported or other, for an unknown state), availability,
 *  enabled and reason. The last three have the words of the device or null. The call can be NULL.
 *  Free the result with bigip_text_free(). */
bigip_result bigip_device_workload_status(const bigip_device *device, const char *document,
                                          const char *placement, const bigip_call *call,
                                          char **json, bigip_error **error);
/** A transaction from the stored form of a preview. Qualify reads again. */
bigip_result bigip_device_restore(const bigip_device *device, const char *stored,
                                  bigip_transaction **transaction, bigip_error **error);

/** What an adoption or a relinquishment records, and the limit of its wait. */
typedef struct bigip_adoption {
    const char *owner;            /**< The owner, such as an application. */
    const char *const *managed;   /**< The managed fields; none is the full object. */
    size_t managed_count;
    const char *actor;            /**< Who adopts. */
    const char *approval;         /**< The approval, such as a change ticket. */
    const bigip_view *expected;   /**< The view of the review, or NULL. */
    const bigip_call *call;       /**< The call of the wait, or NULL. */
} bigip_adoption;
/** The claims of a call: one entry for each key. Free them with bigip_claims_free(). */
typedef struct bigip_claims bigip_claims;
/** One ownership claim. The claims lend it. */
typedef struct bigip_claim bigip_claim;
/**
 * Records ownership claims of existing objects, with no change to their fields. With
 * `expected`, each object must be as that view read it. All claims are written, or none.
 */
bigip_result bigip_device_adopt(const bigip_device *device, const bigip_key *const *keys,
                                size_t key_count, const bigip_adoption *adoption,
                                bigip_claims **claims, bigip_error **error);
/** The ownership claim of each key, or none. Reads the journal only. */
bigip_result bigip_device_claims(const bigip_device *device, const bigip_key *const *keys,
                                 size_t key_count, bigip_claims **claims, bigip_error **error);
/** Ends the management of objects by their owner, and leaves the objects in place. */
bigip_result bigip_device_relinquish(const bigip_device *device, const bigip_key *const *keys,
                                     size_t key_count, const bigip_adoption *adoption,
                                     bigip_claims **claims, bigip_error **error);
void bigip_claims_free(bigip_claims *claims);
size_t bigip_claims_count(const bigip_claims *claims);
/** The claim of an entry, or NULL when its object has none. */
const bigip_claim *bigip_claims_at(const bigip_claims *claims, size_t index);
const char *bigip_claim_authority(const bigip_claim *claim);
/** The key of the object, lent until the claims are freed. */
const bigip_key *bigip_claim_key(const bigip_claim *claim);
const char *bigip_claim_owner(const bigip_claim *claim);
size_t bigip_claim_managed_count(const bigip_claim *claim);
const char *bigip_claim_managed_at(const bigip_claim *claim, size_t index);
/** The revision at the adoption. False when the source gave none. */
bool bigip_claim_revision(const bigip_claim *claim, uint64_t *revision);
const char *bigip_claim_digest(const bigip_claim *claim);
const char *bigip_claim_actor(const bigip_claim *claim);
const char *bigip_claim_approval(const bigip_claim *claim);
/** Seconds since 1970 of the adoption. */
uint64_t bigip_claim_at(const bigip_claim *claim);
/** Frees a transaction. A draft without a submit is discarded; a submitted run continues. */
void bigip_transaction_free(bigip_transaction *transaction);
const char *bigip_transaction_request_id(const bigip_transaction *transaction);
/** Changes objects for an owner; a claim of another owner is a blocker. No I/O. */
bigip_result bigip_transaction_set_owner(bigip_transaction *transaction, const char *owner,
                                         bigip_error **error);
/**
 * Sets when the run audits a commit: "on-recovery", the default, or "always", which also
 * audits a commit with no failure. No I/O.
 */
bigip_result bigip_transaction_set_audit(bigip_transaction *transaction, const char *policy,
                                         bigip_error **error);

/**
 * Sets a field. The path names the field, such as `{"members", "/Common/web1:80", "ratio"}`.
 * A null is not a value: give the field back its default with bigip_transaction_clear().
 * A second concurrent user of one transaction gets `bigip.transaction.busy`.
 */
bigip_result bigip_transaction_set(bigip_transaction *transaction, const bigip_key *key,
                                   const char *const *path, size_t path_count,
                                   const bigip_data *value, bigip_error **error);
/** Gives a field back its default. */
bigip_result bigip_transaction_clear(bigip_transaction *transaction, const bigip_key *key,
                                     const char *const *path, size_t path_count,
                                     bigip_error **error);
/** A value that another resource gives later. Qualify refuses until a later edit gives it. */
bigip_result bigip_transaction_pending(bigip_transaction *transaction, const bigip_key *key,
                                       const char *const *path, size_t path_count,
                                       const char *source, bigip_error **error);

/** A field and its value, for an add and a converge. */
typedef struct {
    const char *name; /**< Catalogue name. */
    bigip_data value; /**< Value. NONE is a null in a converge. */
    const char *pending; /**< Non-NULL: a value that this source gives later; `value` is not read. */
} bigip_field_value;

/** Creates an object, or a part of one, with these fields. */
bigip_result bigip_transaction_add(bigip_transaction *transaction, const bigip_key *key,
                                   const bigip_field_value *fields, size_t field_count,
                                   bigip_error **error);
/** Deletes an object, or a part of one. */
bigip_result bigip_transaction_delete(bigip_transaction *transaction, const bigip_key *key,
                                      bigip_error **error);
/**
 * Sets how the change of an owner that traffic uses (a WAF policy or an access profile) goes
 * into effect: "copy" or "in-place". With "in-place" the store and the apply run before the
 * switch, and the preview lists the owner with bigip_preview_in_place_at.
 */
bigip_result bigip_transaction_activation(bigip_transaction *transaction, const bigip_key *key,
                                          const char *mode, bigip_error **error);
/**
 * Lets an edit of an original change the copy that a switch put in its place: a WAF policy or an
 * access profile. Call it before bigip_transaction_load(). The preview then names both objects in the
 * warning `bigip.copy.followed`. Without it, such a change is the blocker `bigip.copy.superseded`. The
 * setting has no effect on a typed workload. No I/O.
 */
bigip_result bigip_transaction_follow_copies(bigip_transaction *transaction, bigip_error **error);
/**
 * Makes each managed field have its desired value. A managed field with no desired value is
 * cleared, and a field that is not managed does not change. NULL `managed` manages exactly the
 * fields given.
 */
bigip_result bigip_transaction_converge(bigip_transaction *transaction, const bigip_key *key,
                                        const bigip_field_value *fields, size_t field_count,
                                        const char *const *managed, size_t managed_count,
                                        bigip_error **error);
/**
 * Sets a field for a secret to a token. Only the driver gets the value, from the resolver of
 * the providers, just before the send, and only through a driver that verifies the device.
 */
bigip_result bigip_transaction_secret(bigip_transaction *transaction, const bigip_key *key,
                                      const char *const *path, size_t path_count,
                                      const bigip_secret_token *token, bigip_error **error);
/** Stored form of the preview, as JSON with no secret. Free it with bigip_text_free(). */
bigip_result bigip_transaction_stored(const bigip_transaction *transaction, char **stored,
                                      bigip_error **error);
/** Reads the baseline of each object that the edits name. */
bigip_result bigip_transaction_load(bigip_transaction *transaction, const bigip_call *call,
                                    bigip_error **error);
/** Runs AS3 comparison and loads the baseline. AS3 can record state on the device. Requires write permission. */
bigip_result bigip_transaction_compare(bigip_transaction *transaction, const bigip_call *call,
                                       bigip_error **error);
/**
 * Previews a transaction against its current baseline without device I/O or run admission.
 *
 * Draft the change and use @ref bigip_transaction_load "bigip_transaction_load()" to read
 * the baseline. `BIGIP_SUCCEEDED` means that the call returned an owned preview in `*preview`.
 * Check @ref bigip_preview_ready "bigip_preview_ready()" before you proceed.
 * An unread baseline can give `false` with an empty blocker list. Read the requirements in
 * @ref bigip_preview_json "bigip_preview_json()", load the baseline and preview again.
 * If the baseline is loaded, inspect the blockers with @ref bigip_preview_blocker_count
 * and @ref bigip_preview_blocker_at, then correct the draft or its evidence.
 *
 * Free the preview with @ref bigip_preview_free "bigip_preview_free()". If the call returns
 * `BIGIP_FAILED`, inspect the available error and free it with @ref bigip_error_free "bigip_error_free()".
 * A ready preview lets you proceed to @ref bigip_transaction_qualify "bigip_transaction_qualify()",
 * which waits synchronously, can read fresh device evidence and applies no configuration changes.
 *
 * @anchor c_transaction_preview_flow
 * <a href="../docs/design/execution-timelines.html#checked-execution-state">
 * <img src="../docs/design/diagrams/error-execution-state.svg" alt="A draft and baseline produce a preview before qualification and run admission">
 * </a>
 *
 * <a href="../python-api/glossary.html#term-Baseline">Baseline</a> ·
 * <a href="../python-api/glossary.html#term-Preview">Preview</a> ·
 * <a href="../docs/design/execution-timelines.html#preview-and-qualification">Preview and qualification</a>
 *
 * @anchor c_transaction_preview_example
 * Load the fixture baseline and check that the preview has one ready change. At this point
 * the ratio is still 2 and there is no run. The
 * <a href="../bindings/c/docs/check-a-change.html#run-the-checked-change">complete C example</a>
 * then commits ratio 5 and verifies the inverse.
 *
 * @snippet adaptor/checked_change.c preview-transaction
 */
bigip_result bigip_transaction_preview(const bigip_transaction *transaction,
                                       bigip_preview **preview, bigip_error **error);
/** Every reason why the end result of the edits is not valid. Pure. */
bigip_result bigip_transaction_check(const bigip_transaction *transaction, bigip_errors **errors,
                                     bigip_error **error);
/**
 * Accepts the steps of the plan that have no inverse, which the preview lists. Without this,
 * submit and commit refuse such a plan with bigip.qualify.irreversible.
 */
bigip_result bigip_transaction_accept_irreversible(bigip_transaction *transaction,
                                                   bigip_error **error);
/**
 * Accepts an ordered plan: a change that no single driver carries runs as ordered groups, each
 * in its own native transaction, not as one switch. The preview lists the groups. Without this,
 * submit and commit refuse such a plan with bigip.plan.ordered.
 */
bigip_result bigip_transaction_accept_ordered(bigip_transaction *transaction,
                                              bigip_error **error);
/** Refuses every step that has no inverse, also after an accept: bigip.call.irreversible. */
bigip_result bigip_transaction_forbid_irreversible(bigip_transaction *transaction,
                                                   bigip_error **error);
/**
 * Checks the current evidence and can read the objects that the proposed change affects.
 * On `BIGIP_SUCCEEDED`, free the returned preview with bigip_preview_free().
 * This call can refuse a stale proposal before a run is admitted or a change is applied.
 */
bigip_result bigip_transaction_qualify(bigip_transaction *transaction, const bigip_call *call,
                                       bigip_preview **preview, bigip_error **error);
/**
 * Finds the run that the request ID already has for the same change, such as one of an earlier
 * process. It reads only the journal, so call it before bigip_transaction_load(). `run` is NULL if
 * the journal has none. A found run is then also the run of the transaction. It fails with
 * `bigip.request.reused` if the run has another device, owner or edits.
 */
bigip_result bigip_transaction_find_run(bigip_transaction *transaction, const bigip_call *call,
                                        bigip_run **run, bigip_error **error);
/**
 * Qualifies and admits the change with the request ID. Returns an owned run handle
 * before waiting for its outcome. Use bigip_run_outcome() to continue the run and
 * bigip_run_free() after the last use of the handle.
 */
bigip_result bigip_transaction_submit(bigip_transaction *transaction, const bigip_call *call,
                                      bigip_run **run, bigip_error **error);
/**
 * Submits and waits for an outcome. A cancelled wait can return the admitted run ID
 * through bigip_error_run(). Use a fresh call and reopen that run to continue it.
 * Free a returned outcome with bigip_outcome_free().
 */
bigip_result bigip_transaction_commit(bigip_transaction *transaction, const bigip_call *call,
                                      bigip_outcome **outcome, bigip_error **error);
/** Locks, runs each step before the switch, and stops before it. The handle
 *  renews the locks until commit, stop, free or the hold limit. */
bigip_result bigip_transaction_prepare(bigip_transaction *transaction, const bigip_call *call,
                                       bigip_prepared **prepared, bigip_error **error);
/** Sets how long a prepared transaction waits for the program before it
 *  aborts, in seconds. */
bigip_result bigip_transaction_set_hold_limit(bigip_transaction *transaction, uint64_t seconds,
                                              bigip_error **error);
/** Frees a prepared transaction. Without a commit or a stop, its locks expire,
 *  and the hold limit aborts the run. */
void bigip_prepared_free(bigip_prepared *prepared);
/** The run of a prepared transaction. */
bool bigip_prepared_run(const bigip_prepared *prepared, bigip_run **run);
/** The qualified preview that the run prepared. */
bool bigip_prepared_preview(const bigip_prepared *prepared, bigip_preview **preview);
/** Sends the switch, then waits for the outcome. Commit or stop uses the
 *  handle up; a second use gives `bigip.prepare.done`. */
bigip_result bigip_prepared_commit(bigip_prepared *prepared, const bigip_call *call,
                                   bigip_outcome **outcome, bigip_error **error);
/** Aborts before the switch and gives up the locks. */
bigip_result bigip_prepared_stop(bigip_prepared *prepared, const bigip_call *call,
                                 bigip_run_status **status, bigip_error **error);
/**
 * Gets an owned handle for the admitted run. Returns false if the handle is unavailable.
 * The returned handle remains usable after bigip_transaction_free().
 */
bool bigip_transaction_run(const bigip_transaction *transaction, bigip_run **run);

/** An estate shares the adaptor's connections and durable journal. */
typedef struct bigip_estate bigip_estate;
typedef struct bigip_estate_tx bigip_estate_tx;
typedef struct bigip_prepared_estate bigip_prepared_estate;
typedef struct bigip_estate_rule bigip_estate_rule;
typedef struct bigip_estate_rule_answer bigip_estate_rule_answer;

/** Checks a participant preview. Return false to refuse the stage. The authority, preview and
 *  answer are borrowed for this call. Copy a public rejection reason into the answer, if needed. */
typedef bool (*bigip_estate_rule_function)(void *context, const char *authority,
                                            const bigip_preview *preview,
                                            bigip_estate_rule_answer *answer);

/** Registers a named rule. With caller_thread, the check runs on the thread calling
 *  the stage operation. Cancellation is cooperative and a check must return before
 *  the call can end. Otherwise the check can run on a library thread.
 *  The context must stay valid through release, which may run on any thread.
 *  Callbacks for different stages may overlap. A callback may read the estate status.
 *  Calls that need its in-use draft return bigip.transaction.busy.
 *  The library calls release once after the last reference, or on registration failure. */
bigip_result bigip_estate_rule_new(const char *name, bool caller_thread,
                                  bigip_estate_rule_function check, void *context,
                                  void (*release)(void *context), bigip_estate_rule **rule,
                                  bigip_error **error);
void bigip_estate_rule_free(bigip_estate_rule *rule);
bool bigip_estate_rule_answer_reason(bigip_estate_rule_answer *answer, const char *reason);


typedef struct {
    const char *authority;
    const char *virtual_server;
} bigip_estate_listener;

typedef struct {
    const char *pool;
    const bigip_estate_listener *listeners;
    size_t listener_count;
} bigip_estate_cohort;

typedef struct {
    const char *name;
    const char *dns;
    const char *wide_ip;
    bigip_estate_cohort cohorts[2];
} bigip_estate_serving_path;

/** Copies the serving paths. Pass NULL and zero for an estate without a DNS traffic switch. */
bigip_result bigip_estate_open(const bigip_adaptor *adaptor, const bigip_estate_serving_path *paths,
                               size_t path_count, bigip_estate **estate, bigip_error **error);
/** Opens an estate and retains its rules in array order. Stage drafts keep their rules even
 *  after the rule and estate handles are freed. */
bigip_result bigip_estate_open_with_rules(const bigip_adaptor *adaptor,
                                          const bigip_estate_serving_path *paths, size_t path_count,
                                          const bigip_estate_rule *const *rules, size_t rule_count,
                                          bigip_estate **estate, bigip_error **error);
void bigip_estate_free(bigip_estate *estate);

/** The result of a load for each device of an estate. */
typedef struct bigip_estate_views bigip_estate_views;
/** Loads the same objects from every device, some at the same time. Each device answers. A device that
 *  fails has its error in place of its view. */
bigip_result bigip_estate_load(const bigip_estate *estate, const bigip_load_options *options,
                               bigip_estate_views **views, bigip_error **error);
/** As bigip_estate_load(), and permits cached answers by the rule of bigip_device_load_kept(). */
bigip_result bigip_estate_load_kept(const bigip_estate *estate, const bigip_load_options *options,
                                    uint64_t max_age_ms, bigip_estate_views **views, bigip_error **error);
size_t bigip_estate_views_count(const bigip_estate_views *views);
/** Authority by index, in the order of the names, or NULL. */
const char *bigip_estate_views_authority_at(const bigip_estate_views *views, size_t index);
/** Takes the view of a device. The caller frees it with bigip_view_free(). It is NULL for a device
 *  that failed, and for a view that was taken before. */
bigip_view *bigip_estate_views_take(bigip_estate_views *views, size_t index);
/** The error of a device that failed, or NULL. */
const bigip_error *bigip_estate_views_error_at(const bigip_estate_views *views, size_t index);
void bigip_estate_views_free(bigip_estate_views *views);

/** Drafts a stage in authority order. NULL policy means revert. */
bigip_result bigip_estate_transaction(const bigip_estate *estate, const char *release,
                                      const char *stage, const char *const *authorities,
                                      size_t authority_count, const char *policy,
                                      bigip_estate_tx **tx, bigip_error **error);
void bigip_estate_transaction_free(bigip_estate_tx *tx);
/** Borrowed ID, available before preparation. */
const char *bigip_estate_transaction_id(const bigip_estate_tx *tx);
/** Copies an unsubmitted device draft into its participant, using the stage's request ID. */
bigip_result bigip_estate_transaction_use_draft(bigip_estate_tx *tx, const bigip_transaction *draft,
                                                bigip_error **error);

/** Compiles a YAML or JSON native workload for the stage. Placement is a JSON role map. No I/O. */
bigip_result bigip_estate_transaction_use_workload(bigip_estate_tx *tx, const char *document,
                                                   const char *placement, bigip_error **error);

/** Compiles a native workload and binds its management scope for scoped recovery. No I/O. */
bigip_result bigip_estate_transaction_use_scoped_workload(bigip_estate_tx *tx, const char *document,
                                                          const char *placement, const char *scope,
                                                          bool accept_irreversible, bigip_error **error);
/** Commits a scoped workload with its reviewed preview digest. Free the outcomes with bigip_text_free(). */
bigip_result bigip_estate_transaction_commit_approved_workload(bigip_estate_tx *tx, const char *approval,
                                                               const bigip_call *call, char **json,
                                                               bigip_error **error);
/** Reads the matching stage. Returns JSON null if absent. Free with bigip_text_free(). */
bigip_result bigip_estate_transaction_workload_status(bigip_estate_tx *tx, char **json,
                                                      bigip_error **error);
/** Recovers only the matching stage. Returns JSON null if absent. Free with bigip_text_free(). */
bigip_result bigip_estate_transaction_recover_workload(bigip_estate_tx *tx, const bigip_call *call,
                                                       char **json, bigip_error **error);

/** The traffic guarantee and each participant's preview as JSON. Free with bigip_text_free(). */
bigip_result bigip_estate_transaction_preview(bigip_estate_tx *tx, const bigip_call *call,
                                              char **json, bigip_error **error);
/** Live and idle cohorts as a JSON array. Free with bigip_text_free(). */
bigip_result bigip_estate_transaction_cohorts(const bigip_estate_tx *tx, const bigip_call *call,
                                              char **json, bigip_error **error);
/** Prepares all participants and stops before the durable commit decision. */
bigip_result bigip_estate_transaction_prepare(bigip_estate_tx *tx, const bigip_call *call,
                                              bigip_prepared_estate **prepared, bigip_error **error);
/** Prepares and commits. Returns participant outcomes as JSON. Free with bigip_text_free(). */
bigip_result bigip_estate_transaction_commit(bigip_estate_tx *tx, const bigip_call *call,
                                             char **json, bigip_error **error);

/** Borrowed ID of the prepared stage. */
const char *bigip_prepared_estate_id(const bigip_prepared_estate *prepared);
/** Frees the handle. Recovery aborts an unfinished stage with no durable decision. */
void bigip_prepared_estate_free(bigip_prepared_estate *prepared);
/** Records the decision and switches the participants. Consumes the prepared state.
 *  Returns outcomes as JSON. Free with bigip_text_free(). */
bigip_result bigip_prepared_estate_commit(bigip_prepared_estate *prepared, const bigip_call *call,
                                          char **json, bigip_error **error);
/** Aborts before the decision and consumes the prepared state.
 *  Returns status as JSON. Free with bigip_text_free(). */
bigip_result bigip_prepared_estate_stop(bigip_prepared_estate *prepared, const bigip_call *call,
                                        char **json, bigip_error **error);

/** Configures a grouped writer for a stage. The audit JSON names group, peers and expected
 *  prior revision. Pass NULL for the traffic group of sync-only devices. */
bigip_result bigip_estate_transaction_sync_group(const bigip_estate_tx *tx, const char *writer,
                                                 const char *prior_audit_json, const char *traffic_group,
                                                 bool accept_receiving_save, bigip_error **error);
/** Reads each grouped participant's prior evidence. Free the JSON with bigip_text_free(). */
bigip_result bigip_estate_transaction_sync_preview(const bigip_estate_tx *tx, const bigip_call *call,
                                                   char **json, bigip_error **error);

/** Previews the manual ConfigSync intent. Free the JSON with bigip_text_free(). */
bigip_result bigip_estate_config_sync_preview(const bigip_estate *estate, const char *intent_json,
                                              const bigip_call *call, char **json, bigip_error **error);
/** Applies or resumes the push. Free the JSON with bigip_text_free(). */
bigip_result bigip_estate_config_sync_apply(const bigip_estate *estate, const char *request_id,
                                            const char *intent_json, bool accept_receiving_save,
                                            const bigip_call *call, char **json, bigip_error **error);
/** Reads the journalled request or JSON null. Free the JSON with bigip_text_free(). */
bigip_result bigip_estate_config_sync_status(const bigip_estate *estate, const char *request_id,
                                             const bigip_call *call, char **json, bigip_error **error);

/** Reads the estate journal's status for an ID as JSON, or gives bigip.estate.not-found.
 *  Free the JSON with bigip_text_free(). */
bigip_result bigip_estate_status(const bigip_estate *estate, const char *id, const bigip_call *call,
                                 char **json, bigip_error **error);
/** Continues unfinished estate stages from the journal after a coordinator stops.
 *  Returns statuses as a JSON array. Free with bigip_text_free(). */
bigip_result bigip_estate_recover(const bigip_estate *estate, const bigip_call *call,
                                  char **json, bigip_error **error);
/** Ends a stage that no recovery can finish, such as one whose revert stopped because
 *  another writer changed the device. The state becomes "partial", and other work can change the
 *  devices again. It changes no value on a device. Call bigip_estate_recover() first, read each
 *  device and decide on its values. The journal keeps the actor and the reason, and the status
 *  gives them with the time in "closed". It refuses with `bigip.lock.held` while a push of the
 *  stage has no known result, or a run of a decided stage. A stage without a decision can end while
 *  a device does not answer: "first_failure" then names that device, and each device that keeps a
 *  change, with the objects. A stage that is final stays as it is. Free with bigip_text_free(). */
bigip_result bigip_estate_close(const bigip_estate *estate, const char *id, const char *actor,
                                const char *reason, const bigip_call *call, char **json,
                                bigip_error **error);

/** One change of a preview. */
typedef struct {
    const bigip_key *key;    /**< The object or the part, lent until the preview is freed. */
    const char *const *path; /**< Path of the field. */
    size_t path_count; /**< Number of names in the path. */
    const char *classification; /**< Such as `managed_change`, `pending` or `no_change`. */
    bigip_data before; /**< Value before the change, or NONE. */
    const char *operation; /**< Edit: `set`, `clear`, `pending`, `secret` and others. */
    bigip_data value; /**< Value of the edit, or NONE. A secret has no value here. */
} bigip_change;

/** Releases the owned preview and invalidates its borrowed data. Accepts NULL. */
void bigip_preview_free(bigip_preview *preview);
/** Digest that a stored preview and an approval name. */
const char *bigip_preview_digest(const bigip_preview *preview);
/** True when the baseline requirements are met and no blocker prevents the change. */
bool bigip_preview_ready(const bigip_preview *preview);
/** Whole preview as JSON: changes, units, requirements and blockers. "requirements" is there only
 *  when a load must still read objects, and names each one. */
const char *bigip_preview_json(const bigip_preview *preview);
/** Number of changes described in the preview. */
size_t bigip_preview_change_count(const bigip_preview *preview);
const bigip_change *bigip_preview_change_at(const bigip_preview *preview, size_t index);
/** Number of blockers described in the preview. */
size_t bigip_preview_blocker_count(const bigip_preview *preview);
/** A blocker lent by the preview. Keep the preview alive while you use the blocker. */
const bigip_error *bigip_preview_blocker_at(const bigip_preview *preview, size_t index);
/** Steps that have no inverse. The message of each gives the reason. */
size_t bigip_preview_irreversible_count(const bigip_preview *preview);
const bigip_error *bigip_preview_irreversible_at(const bigip_preview *preview, size_t index);
/** Owners that traffic uses and that change in place, before the switch. */
size_t bigip_preview_in_place_count(const bigip_preview *preview);
const bigip_error *bigip_preview_in_place_at(const bigip_preview *preview, size_t index);
/** What the plan cannot check and the program should. A warning blocks nothing. */
size_t bigip_preview_warning_count(const bigip_preview *preview);
const bigip_error *bigip_preview_warning_at(const bigip_preview *preview, size_t index);
/** Number of ordered groups: zero when one driver carries the whole change as one switch. */
size_t bigip_preview_group_count(const bigip_preview *preview);
/** Driver of a group, such as `tmsh`, or NULL. */
const char *bigip_preview_group_driver(const bigip_preview *preview, size_t index);
size_t bigip_preview_group_key_count(const bigip_preview *preview, size_t index);
/** Key of a group, lent until the preview is freed, or NULL. */
const bigip_key *bigip_preview_group_key_at(const bigip_preview *preview, size_t index,
                                            size_t key);

/**
 * Frees this handle. An admitted run continues. Use bigip_run_stop() to request a safe stop.
 */
void bigip_run_free(bigip_run *run);
/**
 * Returns the run ID as a string that belongs to the run handle. Copy it before freeing
 * the handle. Use the ID with bigip_adaptor_run().
 */
const char *bigip_run_id(const bigip_run *run);
/**
 * Reads the run state, attempt count and cause from the journal. Free the returned status
 * with bigip_run_status_free(). Its ID, state, and cause are borrowed until that free.
 */
bigip_result bigip_run_status_of(const bigip_run *run, const bigip_call *call,
                                 bigip_run_status **status, bigip_error **error);
/**
 * Continues the original run or returns its recorded outcome. The call limit applies
 * to this wait. If the wait ends, use another call for the same run.
 * Free the returned outcome with bigip_outcome_free().
 */
bigip_result bigip_run_outcome(const bigip_run *run, const bigip_call *call,
                               bigip_outcome **outcome, bigip_error **error);
/** Asks the core to stop the run at the next safe point. */
bigip_result bigip_run_stop(const bigip_run *run, const bigip_call *call, bigip_run_status **status,
                            bigip_error **error);
/** Reads what the device shows for a run in doubt that no later read can settle: a change of an iApp
 *  service or an iApps LX block whose answer was lost. It changes nothing on the device. The JSON has
 *  run, target, present, close_after and digest. "present" lists the object and the generation, or
 *  null, of each object that the change can have made. Another program can have made it too.
 *  "close_after" is in seconds since 1970. Another run gives `bigip.run.not-closable`: call
 *  bigip_run_outcome(). Free the result with bigip_text_free(). */
bigip_result bigip_run_review(const bigip_run *run, const bigip_call *call, char **json,
                              bigip_error **error);
/** Ends a run in doubt with the digest of its review. The run no longer holds the device and is never
 *  sent again. Its state stays `in-doubt`, because the result is still not known. It changes nothing
 *  on the device, and gives no owner to an object that the run made: bigip_device_adopt() does.
 *  It fails with `bigip.preview.changed` if the device shows something else than the review, with
 *  `bigip.lock.held` before "close_after", and with `bigip.run.closure` without an actor or a reason. */
bigip_result bigip_run_close(const bigip_run *run, const char *digest, const char *actor,
                             const char *reason, const bigip_call *call, bigip_run_status **status,
                             bigip_error **error);
const char *bigip_run_status_id(const bigip_run_status *status);
/** State, such as `admitted`, `committed`, `satisfied` or `in-doubt`. */
const char *bigip_run_status_state(const bigip_run_status *status);
uint32_t bigip_run_status_attempts(const bigip_run_status *status);
/** Why the run did not commit or is in doubt, or what a revert did not find. It is lent until the
 * status is freed, or NULL. */
const bigip_error *bigip_run_status_cause(const bigip_run_status *status);
/** The actor, the reason, the time "at" in seconds since 1970 and the digest of bigip_run_close() as
 *  JSON, or NULL for a run that nobody closed. The status owns the text. */
const char *bigip_run_status_closed(const bigip_run_status *status);
/** Release an owned status and the text and error that it owns. */
void bigip_run_status_free(bigip_run_status *status);

/** Release an owned outcome and invalidate text borrowed from it. An owned run handle stays valid. */
void bigip_outcome_free(bigip_outcome *outcome);
/** True when the run committed. False when the device already had the values. */
bool bigip_outcome_committed(const bigip_outcome *outcome);
/** The audit of the commit as JSON, or NULL when the run has none. The outcome owns the text. */
const char *bigip_outcome_audit(const bigip_outcome *outcome);
/** Attempt that committed, or NULL. */
const char *bigip_outcome_attempt(const bigip_outcome *outcome);
/** Run of the outcome. */
bool bigip_outcome_run(const bigip_outcome *outcome, bigip_run **run);
/** Accepts the steps of the revert that have no inverse. NULL is safe. */
void bigip_outcome_accept_irreversible(const bigip_outcome *outcome);
/** Accepts a revert that runs as ordered groups. NULL is safe. */
void bigip_outcome_accept_ordered(const bigip_outcome *outcome);
/** Refuses every step of the revert that has no inverse, also after an accept. */
void bigip_outcome_forbid_irreversible(const bigip_outcome *outcome);
/** A new transaction that restores the values before the run, and its outcome. */
bigip_result bigip_outcome_revert(const bigip_outcome *outcome, const bigip_call *call,
                                  bigip_outcome **reverted, bigip_error **error);

/** A member of a pool of the fixture device. */
typedef struct {
    const char *name; /**< Full name, such as `/Common/web1:80`. */
    int64_t ratio; /**< Ratio. */
} bigip_fixture_member;

/** A device in memory with one pool, for tests. */
bigip_result bigip_fixture_device_pool(const char *pool, const bigip_fixture_member *members,
                                       size_t member_count, bigip_fixture_device **device,
                                       bigip_error **error);
/** Adds a fixture DNS wide IP with one enabled pool and one disabled pool. */
bigip_result bigip_fixture_device_add_wide_ip(const bigip_fixture_device *device, const char *wide_ip,
                                              const char *enabled_pool, const char *disabled_pool,
                                              bigip_error **error);
/** A copy of the fixture that verifies its transport, so it carries secrets. */
bigip_fixture_device *bigip_fixture_device_verified(const bigip_fixture_device *device);
bool bigip_fixture_device_add_monitor(const bigip_fixture_device *device, const char *name,
                                      int64_t interval);
bool bigip_fixture_device_ratio(const bigip_fixture_device *device, const char *pool,
                                const char *member, int64_t *ratio);
/** Adds an access profile, applied, with a policy of two items: `<profile>_ent`
 *  with the caption `Start`, and `<profile>_end` with `Allow`. A change of an
 *  item is an apply cycle, so with another change it makes a switch. */
bool bigip_fixture_device_add_portal(const bigip_fixture_device *device, const char *profile);
/** Adds a virtual server that uses the profile, so traffic uses it. */
bool bigip_fixture_device_serve(const bigip_fixture_device *device, const char *virtual_server,
                                const char *profile);
/** The number of profiles of a virtual server. */
size_t bigip_fixture_device_virtual_profiles(const bigip_fixture_device *device,
                                             const char *virtual_server);
/** The number of lock and token data groups on the device. */
size_t bigip_fixture_device_locks(const bigip_fixture_device *device);
/** True once a monitor has a password. The fixture never gives it back. */
bool bigip_fixture_device_has_password(const bigip_fixture_device *device, const char *monitor);
uint32_t bigip_fixture_device_commits(const bigip_fixture_device *device);
/** Number of requests that were not a GET. */
size_t bigip_fixture_device_writes(const bigip_fixture_device *device);
/** Answers one request that your driver got, so a test driver can give it to the fixture. */
bool bigip_fixture_device_answer(const bigip_fixture_device *device,
                                 const bigip_rest_message *request, bigip_rest_answer *answer);
/**
 * Sends one request to the fixture and gives its reply as data, so a test driver can return it as
 * its own answer. Free the reply with bigip_rest_response_free().
 */
bigip_result bigip_fixture_device_exchange(const bigip_fixture_device *device,
                                           const bigip_rest_message *request,
                                           const bigip_rest_response **reply, bigip_error **error);
void bigip_fixture_device_free(bigip_fixture_device *device);

/**
 * The interface of the generated classes of one module of the catalogue, such as `ltm`, as JSON
 * with the names of a language, such as `js` or `ruby`: the digest of the catalogue, and each
 * kind with its class, access, documentation and fields. A field has its form, the kinds of its
 * link, its words, its unit and the facts of the device. A binding that builds its classes at
 * run time reads it. Free the text with bigip_text_free(). No I/O.
 */
bigip_result bigip_interface_module(const char *language, const char *module, char **json,
                                    bigip_error **error);
/**
 * The classes of the documents of an engine, such as `as3` or `do`, as JSON with the names of a
 * language: the ID, the name and the documentation of each class, the class that it extends, and its
 * properties with their words. A binding that builds its classes at run time reads it. Free the text
 * with bigip_text_free(). No I/O.
 */
bigip_result bigip_document_module(const char *language, const char *engine, char **json,
                                   bigip_error **error);

#ifdef __cplusplus
}
#endif
#endif

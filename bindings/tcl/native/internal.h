/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The private declarations that the files of ::bigip::_adaptor share. adaptor.c has the command. */

#ifndef BIGIP_TCL_ADAPTOR_INTERNAL_H
#define BIGIP_TCL_ADAPTOR_INTERNAL_H

#define USE_TCL_STUBS
/* The mutexes and the conditions of Tcl 8.6 are empty macros without this. A Tcl without threads
 * cannot start a thread, and then a wait runs on the thread of the interpreter (see wait_for). */
#ifndef TCL_THREADS
#define TCL_THREADS 1
#endif
#include <tcl.h>
#include <inttypes.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "../../c/bigip/control.h"
#include "../../c/bigip/as3.h"
#include "../../c/bigip/logs.h"
#include "../../c/bigip/model.h"
#include "../../c/bigip/tls.h"
#include "../../c/bigip/http_probe.h"
#include "../../c/bigip/tls_rollout.h"

#if TCL_MAJOR_VERSION < 9
typedef int Tcl_Size;
#endif

#define STATE_KEY "bigip::adaptor"

typedef enum { ADAPTOR, DEVICE, TRANSACTION, RUN, PREPARED, OUTCOME, FIXTURE, CONNECTION, DRIVER, VIEW, BASH_DRIVER, LOG_READER, INVENTORY_SNAPSHOT, INVENTORY_SCAN, INVENTORY_CURSOR, INVENTORY_SET, ESTATE,
               FAST_APPLICATION, DOCUMENT } Type;

typedef struct Handle {
    Type type;
    void *pointer;
    unsigned refs;
    /* The device of a transaction, which makes its keys. */
    struct Handle *parent;
} Handle;

typedef struct {
    Tcl_HashTable handles;
    unsigned long next;
    Tcl_Encoding utf8;
    int depth;
} State;

/* An exchange, a resolver or a credentials command of the program: a command prefix of one
 * interpreter. */
typedef struct {
    Tcl_Interp *interp;
    Tcl_ThreadId thread;
    Tcl_Obj *command;
} Callback;

/* Texts and arrays that live until the end of one command. */
typedef struct {
    void **items;
    size_t count;
    size_t capacity;
} Arena;

typedef enum { JOB_DRIVER, JOB_RESOLVER, JOB_CREDENTIALS, JOB_UCS_STAGE, JOB_RELEASE } JobKind;

/* One callback for the thread of its interpreter. The thread of the library that posts an exchange,
 * a resolver or a credentials command waits on `ready` until `done`. The thread frees a release. */
typedef struct Job {
    JobKind kind;
    Callback *callback;
    Tcl_ThreadId sender;
    Tcl_Channel channel;       /* The retained channel of a UCS staging callback. */
    const bigip_bytes *part;   /* NULL requests a flush. */
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    const bigip_secret_lookup *lookup;
    const char *authority;
    const char *account;
    bigip_secret_answer *secret;
    bool result;
    bool done;
    Tcl_Condition ready;
    struct Job *next;
} Job;

/* The jobs of one thread with an interpreter, in wait.c. */
typedef struct Queue Queue;

/* Subcommands. Each gets the arguments after its name. */

typedef int Subcommand(Tcl_Interp *, State *, Tcl_Obj *const[]);

typedef enum {
    OP_OPEN, OP_LOAD, OP_TX_LOAD, OP_TX_COMPARE, OP_QUALIFY, OP_SUBMIT, OP_PREPARE, OP_COMMIT, OP_PREPARED_COMMIT,
    OP_PREPARED_STOP, OP_RUN_STATUS, OP_RUN_STOP, OP_RUN_OUTCOME, OP_REVERT, OP_ADAPTOR_RUN, OP_RECOVER,
    OP_ADOPT, OP_RELINQUISH, OP_STATISTICS, OP_PERSISTENCE_COUNT, OP_INVOKE, OP_INVOKE_DRIVERS, OP_BASH_CAPABILITIES, OP_INVENTORY_SNAPSHOT, OP_INVENTORY_SET, OP_INVENTORY_SET_REFRESH, OP_INVENTORY_SET_SNAPSHOT, OP_INVENTORY_SCAN, OP_INVENTORY_SEARCH, OP_INVENTORY_PAGE, OP_TLS_HANDSHAKE, OP_HTTP_PROBE, OP_DOWNLOAD_ENCRYPTED_UCS,
    OP_FAST_RENDER, OP_TEMPORARY_FILES, OP_NAMES, OP_PRESENT_COPY,
    OP_ONBOARDING_EXTENSION, OP_ONBOARDING_PREVIEW, OP_ONBOARDING_CHANGES, OP_ONBOARDING_TASK
} Operation;

/* The output of OP_PRESENT_COPY. The key is NULL if there is no copy. */
typedef struct {
    bigip_key *key;
    char *version;
} PresentCopy;

void present_copy_free(PresentCopy *copy);

typedef struct {
    bigip_load_options options;
    uint64_t max_age_ms;
} Load;

typedef struct {
    const char *kind;
    uint64_t max_age_ms;
} Names;

typedef struct {
    const bigip_view *view;
    const char *kind;
} Statistics;

/* A single direct TLS handshake to a serving socket. */
typedef struct {
    const char *endpoint;
    const char *name;
    uint32_t sni;
    bigip_bytes roots;
    uint32_t timeout;
} TlsProbe;

/* One JSON request of the binding protocol. */
typedef struct {
    const bigip_providers *providers;
    const char *request;
} Invocation;

typedef struct {
    const bigip_providers *providers;
    const bigip_rest_inventory_request *requests;
    size_t count;
} InventoryInput;

typedef struct {
    const bigip_inventory_scope *scopes;
    size_t count;
} InventoryRefreshInput;

typedef struct {
    size_t limit;
    const bigip_inventory_cursor *after;
} InventoryPageInput;

/* The keys and the record of an adoption or a relinquishment. */
typedef struct {
    const bigip_key *const *keys;
    size_t count;
    bigip_adoption adoption;
} Ownership;

typedef struct {
    bigip_encrypted_ucs_request request;
    bigip_ucs_writer writer;
    uint64_t max_bytes;
} UcsDownload;

typedef struct {
    Operation op;
    void *subject;        /* the handle of the call: the drivers of an open */
    const void *argument; /* the providers of an open, the options of a load, or an ID */
    const bigip_call *call;
    Queue *queue;
    bool done;            /* with jobLock */
    bigip_result result;
    void *out;
    bigip_error *error;
} Wait;

/* The parts that the files share stay inside the library. */
#pragma GCC visibility push(hidden)

/* Errors, in error.c. */
Tcl_Obj *error_value(State *state, const bigip_error *error);
Tcl_Obj *error_code(State *state, const bigip_error *error);
int fail(Tcl_Interp *interp, State *state, bigip_error *error);
int fail_record(Tcl_Interp *interp, State *state, Tcl_Obj *record, Tcl_Obj *message, Tcl_Obj *detail);
int refuse(Tcl_Interp *interp, const char *class, const char *code, const char *message);
int invalid(Tcl_Interp *interp, const char *message);
int cmd_raise(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Handles, in handle.c. */
void release_handle(Handle *handle);
Tcl_Obj *add_handle(State *state, Type type, void *pointer, Handle *parent);
Handle *get_handle(Tcl_Interp *interp, State *state, Tcl_Obj *name, Type type);
void release_handle(Handle *handle);
void delete_state(ClientData data, Tcl_Interp *interp);
int cmd_free(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Native log evidence, in logs.c. */
int cmd_log_open(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_log_push(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_log_interrupted(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Texts, values and keys, in value.c. */
void *arena_alloc(Arena *arena, size_t size);
void arena_free(Arena *arena);
Tcl_Obj *new_revision(uint64_t revision);
const char *arena_text(Arena *arena, State *state, Tcl_Obj *value);
const char *arena_text_count(Arena *arena, State *state, Tcl_Obj *value, size_t *count);
Tcl_Obj *new_text(State *state, const char *text);
Tcl_Obj *new_bytes(bigip_bytes bytes);
Tcl_Obj *certificate_time(bigip_certificate_timestamp time);
void put(Tcl_Obj *dict, const char *key, Tcl_Obj *value);
int value_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_data *out, const char **pending);
int texts_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *list, const char *const **texts, size_t *count);
Tcl_Obj *data_out(State *state, const bigip_data *data);
const char *data_type(const bigip_data *data);
Tcl_Obj *key_out(State *state, const bigip_key *key);
int key_in(Tcl_Interp *interp, State *state, const bigip_device *device, Tcl_Obj *value, bigip_key **key);

/* Waits and the queues of callbacks, in wait.c. */
bool run_job(Job *job);
Callback *new_callback(Tcl_Interp *interp, Tcl_Obj *command);
void free_callback(void *context);
int limit_in(Tcl_Interp *interp, Tcl_Obj *value, uint32_t *limit);
int unsigned_in(Tcl_Interp *interp, Tcl_Obj *value, uint64_t *number, const char *message);
int wait_for(Tcl_Interp *interp, State *state, Wait *wait, uint32_t limit);
int providers_in(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_providers **out);
Subcommand cmd_inventory_set, cmd_inventory_refresh_set, cmd_inventory_snapshot_set, cmd_inventory_projection_set;
Subcommand cmd_inventory_snapshot, cmd_inventory_identity, cmd_inventory_observation, cmd_inventory_link,
           cmd_inventory_scan, cmd_inventory_search, cmd_inventory_coverage, cmd_inventory_revision, cmd_inventory_page;
int busy(Tcl_Interp *interp, State *state);
int handle_wait(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Type from, Operation op, Type to);

/* Exchanges, resolvers and credentials commands of the program, in callback.c. */
const unsigned char *bytes_of(Tcl_Obj *value, Tcl_Size *length);
bool job_here(Job *job);
bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer);
bool resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer);
bool provide_credentials(void *context, const char *authority, const char *account, bigip_secret_answer *answer);

/* Documents of the engines, in document.c. */
Subcommand cmd_document_parse, cmd_document_facts, cmd_document_root, cmd_document_block, cmd_document_value,
           cmd_document_others, cmd_document_json, cmd_document_view, cmd_view_document_object, cmd_view_named;

/* Views as dictionaries, in view.c. */
Tcl_Obj *observation_out(State *state, const bigip_observation *observation, const bigip_view *view);
int cmd_view_dict(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* The objects of a view and their links, in object.c. */
int cmd_view_authority(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_refused(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_certificate_findings(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_ssl_profile_findings(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_certificate_expiry(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* TLS rollout verification and serving dictionaries, in tls-rollout.c. */
int tls_serving_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *request_obj, Tcl_Obj *path_obj,
                   bigip_tls_rollout_request *request, bigip_tls_serving_path *path);
int tls_attribute(Tcl_Interp *interp, State *state, uint64_t token, Tcl_Obj *attributes);
int tls_receipt_out(Tcl_Interp *interp, State *state, const bigip_tls_serving_receipt *receipt);
int cmd_tls_serving_trust_revision(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_observe_tls_serving(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_verify_tls_rollout(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_probe_tls_handshake(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_observe_http_probe(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_inspect_tls_handshake(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_find(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_all(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_dict(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_value(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_misfit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_links(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_users(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_parts(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_pair(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_object_variable(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Connections and drivers, in connection.c. */
int cmd_connection_https(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_ssh(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_tmsh_over_bash(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_bash_driver(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_shell_over_rest(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_asm_shell(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_file(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_bytes(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_fixture(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_exchange(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connection_with_account(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_archive(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_list(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_routed(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_cached(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_tmui(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_asm(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_driver_shell(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int add_drivers(Tcl_Interp *interp, State *state, bigip_drivers *drivers, const char *authority, Tcl_Obj *value);

/* Devices, in device.c. */
int cmd_authority(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_key(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_load(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_load_kept(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* cache.c */
int cmd_driver_name(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_names(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_present_copy(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_caches(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_clear_caches(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_view_read_at(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

int cmd_rrd_archive(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_connected_estate(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_workload_associations(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
bool ucs_stage_here(Job *job);
Subcommand cmd_download_encrypted_ucs;
int cmd_statistics(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_persistence_count(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_transaction(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_declared_workload(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_as3_workload(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_restore(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_adopt(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_relinquish(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_claims(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* AS3 tenants and applications of FAST, in as3.c. */
int cmd_as3_retirement(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fast_render(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fast_application(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fast_workload(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fast_retirement(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_tenant_reviews(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_temporary_files(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Declarative Onboarding, in onboarding.c. */
int cmd_onboarding_read(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_onboarding(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Transactions and prepared transactions, in transaction.c. */
int cmd_set_owner(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_request_id(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_set(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_clear(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_pending(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_add(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_delete(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_follow_copies(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_activation(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_converge(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_secret(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_stored(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_tx_load(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_tx_compare(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_preview(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_check(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_qualify(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_accept_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_forbid_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_accept_ordered(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_hold_limit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_submit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_prepare(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_commit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_tx_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_prepared_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_prepared_preview(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_prepared_commit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_prepared_stop(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* Runs and outcomes, in run.c. */
Tcl_Obj *status_out(State *state, const bigip_run_status *status);
int cmd_run_id(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int run_status(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Type from, Operation op);
int cmd_run_status(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_run_stop(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_run_outcome(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_committed(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_attempt(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_outcome_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_outcome_accept_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_outcome_accept_ordered(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_outcome_forbid_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_revert(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

/* The fixture device, in fixture.c. */
int cmd_fixture(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_verified(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_monitor(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_portal(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_serve(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_virtual_profiles(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_ratio(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_password(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_counts(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);
int cmd_fixture_answer(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[]);

#pragma GCC visibility pop

#endif

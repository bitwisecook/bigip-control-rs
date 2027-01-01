/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The parts that the files of the native adaptor share, over control.h. Each class has its own
 * file: adaptor.c, device.c, key.c, view.c, claim.c, preview.c, transaction.c (with Prepared),
 * run.c (with RunStatus and Outcome) and fixture.c. value.c, error.c, callback.c, wait.c and
 * handle.c have the parts that they use. adaptor.c has the init.
 *
 * Rules at this boundary:
 *
 * - Each wait uses a bigip_call: its limit is the timeout of the wait, or none. The wait releases
 *   the GVL with an unblocking function that cancels the call, so Thread#raise, Thread#kill,
 *   Timeout.timeout and a signal end the wait promptly with their own exception. Only the wait
 *   ends: a run that was admitted continues, and Transaction#run gives it.
 * - With a call, the library does the work on its own thread. A Ruby exchange, resolver or
 *   credentials function runs only in a context that Ruby owns: the dispatcher of this
 *   module starts a Ruby thread that runs it, and the thread of the library waits.
 * - An exception never goes through the frames of the library. rb_protect() catches it, and the
 *   callback reports "no answer". A StandardError becomes the cause of the error of the wait,
 *   except from a credentials function: its text can contain the password. Another exception,
 *   or a throw, goes on in the thread that waits, after the wait returns. The library does not
 *   tell a callback its call, so the dispatcher gives the exception to the wait only when that
 *   wait is the one wait of its adaptor.
 * - Adaptor.open makes each connection and driver from the values of Ruby, so each callback
 *   has the waits of its adaptor.
 * - The registry marks each callback for the GC until the library releases it.
 */

#ifndef BIGIP_RUBY_ADAPTOR_H
#define BIGIP_RUBY_ADAPTOR_H

#include <ruby.h>
#include <ruby/thread.h>
#include <ruby/encoding.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "bigip.h"
#include "bigip/association.h"

/* Memory for the arguments of one call. The GC frees it if a conversion raises. */
typedef struct {
    void **blocks;
    size_t count, capacity;
} arena;

typedef struct call_context call_context;

/* The waits of one adaptor, so that a callback on the dispatcher finds its wait. The adaptor and
 * each of its callbacks hold a reference. registry_lock guards it. */
typedef struct group {
    int refs;
    call_context *waits;
} group;

typedef struct callback {
    VALUE target; /* a callable for an exchange or credentials; a resolver */
    group *group;
    struct callback *prev, *next;
} callback;

/* The state of one wait, on the stack of the Ruby thread that waits. The GC scans that stack. */
struct call_context {
    int jump;                 /* a jump of a callback on this thread: a throw or an exception */
    volatile VALUE cause;     /* the last StandardError of a callback of this wait */
    volatile VALUE exception; /* another exception of a callback on the dispatcher */
    uint64_t id;              /* not 0 while the wait is in its group */
    group *group;
    call_context *next;
};

typedef struct exchange {
    const bigip_rest_message *request; /* NULL after the call */
} exchange;

enum {
    OP_OPEN, OP_LOAD, OP_TX_LOAD, OP_TX_COMPARE, OP_QUALIFY, OP_SUBMIT, OP_COMMIT, OP_PREPARE, OP_PREPARED_COMMIT,
    OP_PREPARED_STOP, OP_RUN_STATUS, OP_RUN_OUTCOME, OP_RUN_STOP, OP_REVERT, OP_ADAPTOR_RUN, OP_RECOVER,
    OP_ADOPT, OP_STATISTICS, OP_PERSISTENCE_COUNT, OP_IDENTITY, OP_ACCESS, OP_INVOKE, OP_INVOKE_DRIVERS, OP_INVENTORY_SNAPSHOT, OP_INVENTORY_SET, OP_INVENTORY_SET_REFRESH, OP_INVENTORY_SET_SNAPSHOT, OP_INVENTORY_SCAN, OP_INVENTORY_SEARCH, OP_INVENTORY_PAGE, OP_RRD_ARCHIVE,
    OP_WORKLOAD_ASSOCIATIONS, OP_DOWNLOAD_ENCRYPTED_UCS,
    OP_FAST_RENDER, OP_TEMPORARY_FILES, OP_NAMES, OP_PRESENT_COPY,
    OP_ONBOARDING_EXTENSION, OP_ONBOARDING_PREVIEW, OP_ONBOARDING_CHANGES, OP_ONBOARDING_TASK
};

/* The output of OP_PRESENT_COPY. The key is NULL if there is no copy. */
typedef struct {
    bigip_key *key;
    char *version;
} present_copy;

void present_copy_free(present_copy *copy);

typedef struct {
    const bigip_view *view;
    const char *kind;
} statistics_input;

typedef struct {
    bigip_rrd_origin expected;
    bigip_rrd_dataset dataset;
    size_t max_bytes;
    bigip_rrd_provider provider;
} rrd_archive_input;

VALUE device_rrd_archive(VALUE self, VALUE expected, VALUE dataset, VALUE max_bytes, VALUE provider, VALUE timeout);

typedef struct {
    bigip_association_lookup lookup;
    bigip_association_resolver resolver;
} association_input;

VALUE adaptor_workload_associations(VALUE self, VALUE lookup, VALUE resolver, VALUE timeout);

typedef struct {
    bigip_encrypted_ucs_request request;
    bigip_ucs_writer writer;
    uint64_t max_bytes;
} ucs_download_input;

VALUE device_download_encrypted_ucs(VALUE self, VALUE fields, VALUE staging, VALUE max_bytes, VALUE timeout);
/* The input of an adoption. */
typedef struct {
    const bigip_key *const *keys;
    size_t key_count;
    bigip_adoption adoption;
} adopt_input;

typedef struct {
    const bigip_rest_inventory_request *requests;
    size_t count;
} inventory_input;

typedef struct {
    const bigip_inventory_scope *scopes;
    size_t count;
} inventory_refresh_input;

typedef struct {
    size_t limit;
    const bigip_inventory_cursor *after;
} inventory_page_input;

typedef struct {
    int op;
    const void *a, *b;
    void *subject;
    uint32_t limit;      /* milliseconds, or 0 for none */
    uint64_t max_age_ms;  /* for OP_LOAD and OP_NAMES. Zero requires fresh evidence. */
    group *group;        /* the group of callbacks for a standalone wait */
    const bigip_call *call;
    void *out;
    bigip_error *error;
    bigip_result result;
    bool ran;
    call_context *context;
    call_context *saved;
    volatile VALUE cause; /* after the wait: the last StandardError of a callback */
} wait_call;

typedef struct {
    void *pointer;
    VALUE adaptor; /* for the errors and the runs; Qnil for an adaptor */
    VALUE owner;   /* keeps a lent value valid; Qnil if the handle owns it */
    group *group;  /* an adaptor: its waits */
} handle;

struct preview_conversion {
    bigip_preview *preview;
    VALUE adaptor;
};

/* The classes and the names of Ruby. bigip_adaptor_init sets them. */
extern VALUE mAdaptorNative, cAdaptor, cDevice, cKey, cView, cObservation, cField, cTransaction,
    cPreview, cChange, cPrepared, cRun, cRunStatus, cOutcome, cFixtureDevice, cRestRequest,
    cPending, cSecretToken, cExchange, cViewHandle, cClaim;
extern ID id_new, id_call, id_drive_answer, id_resolve, id_credentials, id_error, id_raise_error, id_exchange;
extern VALUE eUncaughtThrow;

/* value.c */
VALUE str(const char *text);
VALUE bytes_text(bigip_bytes bytes);
void overwrite(VALUE string);
VALUE data_value(const bigip_data *data);
VALUE data_type(const bigip_data *data);
VALUE arena_new(arena **out);
void *arena_alloc(arena *self, size_t size);
const char *arena_text(arena *self, VALUE value, const char *what);
const char *arena_optional_text(arena *self, VALUE value, const char *what);
const char *const *arena_path(arena *self, VALUE path, size_t *count);
void arena_data(arena *self, VALUE value, bigip_data *data);
uint32_t limit_ms(VALUE milliseconds);
uint64_t cache_number(VALUE value, const char *what);

/* error.c */
VALUE error_fields(const bigip_error *error);
VALUE error_value(const bigip_error *error, VALUE adaptor);
VALUE error_fields_of(const bigip_error *error);
void raise_fields(VALUE fields, VALUE adaptor, VALUE cause);
void raise_error(bigip_error *error, VALUE adaptor, VALUE cause);
void define_error_methods(void);
void define_log_methods(void);

/* callback.c */
extern _Thread_local call_context *current_call;
extern const rb_data_type_t exchange_type;
void group_release(group *self);
VALUE group_new(group **out);
callback *callback_new(VALUE target, group *owner);
void callback_release(void *context);
void wait_enter(call_context *context);
void wait_leave(call_context *context);
void ensure_dispatcher(void);
bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer);
bool resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer);
bool give_credentials(void *context, const char *authority, const char *account, bigip_secret_answer *answer);
void callbacks_init(void);

/* wait.c */
void *wait_for(wait_call *self, VALUE adaptor);
void throw_to_catch(VALUE cause);

/* handle.c */
extern const rb_data_type_t adaptor_type, device_type, key_type, view_type, transaction_type, prepared_type,
    run_type, outcome_type, fixture_type, fast_application_type;
VALUE wrap(VALUE klass, const rb_data_type_t *type, void *pointer, VALUE adaptor, VALUE owner);
handle *unwrap(VALUE object, const rb_data_type_t *type, const char *expected);
group *adaptor_group(VALUE adaptor);

#define ADAPTOR(object) unwrap(object, &adaptor_type, "BigIP::Adaptor")
#define DEVICE(object) unwrap(object, &device_type, "BigIP::Device")
#define TRANSACTION(object) unwrap(object, &transaction_type, "BigIP::Transaction")
#define PREPARED(object) unwrap(object, &prepared_type, "BigIP::Prepared")
#define RUN(object) unwrap(object, &run_type, "BigIP::Run")
#define OUTCOME(object) unwrap(object, &outcome_type, "BigIP::Outcome")
#define FIXTURE(object) unwrap(object, &fixture_type, "BigIP::FixtureDevice")

/* key.c */
const bigip_key *key_of(VALUE object);
VALUE key_value(const bigip_key *key, bool owned, VALUE owner);
void define_key_methods(void);

/* view.c */
void define_inventory_methods(void);
VALUE inventory_snapshot_value(bigip_inventory_snapshot *pointer);
VALUE inventory_set_value(bigip_inventory_set *pointer, VALUE waits_holder, group *waits);
VALUE view_parts(bigip_view *view);
VALUE observation_value(const bigip_observation *observation, const bigip_view *view, VALUE owner);
VALUE view_differences(const bigip_view *view, VALUE owner);
void define_view_methods(void);

/* tls_rollout.c */
bigip_tls_serving_path ruby_tls_path(arena *inputs, VALUE path);
bigip_tls_rollout_request ruby_tls_request(arena *inputs, VALUE request);
VALUE ruby_tls_receipt(const bigip_tls_serving_receipt *receipt);
void define_tls_rollout_methods(void);

/* tls_handshake.c */
void define_tls_handshake_methods(void);
void define_http_probe_methods(void);

/* claim.c */
VALUE claims_value(bigip_claims *claims);

/* preview.c */
VALUE convert_preview(VALUE data);
VALUE free_preview(VALUE data);

/* device.c */
void define_device_methods(void);

/* transaction.c */
VALUE transaction_value(bigip_transaction *transaction, VALUE adaptor);
void define_transaction_methods(void);

/* run.c */
VALUE run_value(bigip_run *run, VALUE adaptor);
VALUE status_value(const bigip_run_status *status, VALUE adaptor);
VALUE outcome_value(bigip_outcome *outcome, VALUE adaptor);
void define_run_methods(void);

/* as3.c */
void define_as3_methods(void);

/* The parts that onboarding.c shares. */
bigip_secret_token arena_secret_token(arena *memory, VALUE token);
VALUE owned_json(char *json);

/* onboarding.c */
void define_onboarding_methods(void);

/* fixture.c */
void define_fixture_methods(void);

/* catalogue.c */
void define_catalogue_methods(void);

/* adaptor.c */
void bigip_adaptor_init(void);

#endif

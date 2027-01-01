/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Each call that does I/O runs on its own thread, not on a thread of libuv: an exchange of the
 * program can need those, for example for `fs` or `dns`. It takes a bigip_call, or null:
 *
 * - The async form gives each call a bigip_call. An abort cancels it from the thread of the
 *   environment: before the admission the request ends, and after it only the wait ends.
 * - The sync form gives a bigip_call with the limit of `{ timeout }`, or null for no limit.
 * - JavaScript and each job hold a reference to the call. A job releases its reference on its
 *   own thread, after the function of the library returns.
 *
 * - The async form gives a Promise. A thread-safe function takes the result back to the thread
 *   of the environment, so the event loop never blocks.
 * - The sync form waits on the thread of the caller, inside the native call. While it waits, it
 *   runs the sync callbacks of the program (exchanges, resolvers and credentials functions of the sync entry), and only
 *   those. Other callbacks go to the event loop.
 *
 * A library error never throws here. A call gives [error, value], and JavaScript makes the error
 * of its class. A wrong argument throws a TypeError.
 */

/* Jobs: one call that can do I/O. */

enum {
    OP_OPEN = 1, OP_LOAD, OP_TX_LOAD, OP_TX_COMPARE, OP_QUALIFY, OP_SUBMIT, OP_COMMIT, OP_PREPARE,
    OP_STATUS, OP_OUTCOME, OP_STOP, OP_REVERT, OP_RUN, OP_RECOVER, OP_PREPARED_COMMIT, OP_PREPARED_STOP,
    OP_ADOPT, OP_STATISTICS, OP_PERSISTENCE_COUNT, OP_INVOKE, OP_INVOKE_DRIVERS, OP_INVENTORY_SNAPSHOT, OP_INVENTORY_SET, OP_INVENTORY_REFRESH,
    OP_FIND_RUN, OP_RUN_FOR_REQUEST,
    OP_WORKLOAD_STATUS, OP_READINESS, OP_LICENSE, OP_FIRST_CONTACT, OP_NETWORK, OP_SOFTWARE,
    OP_DO_EXTENSION, OP_DO_PREVIEW, OP_DO_CHANGES, OP_DO_TASK, OP_CLAIMS, OP_RELINQUISH, OP_REVIEW, OP_CLOSE, OP_RRD_HISTORY, OP_RRD_ARCHIVE,
    OP_TLS_HANDSHAKE, OP_TLS_SERVING, OP_TLS_IO, OP_HTTP_PROBE, OP_ASSOCIATION, OP_ENCRYPTED_UCS,
    OP_FAST_RENDER, OP_TEMPORARY_FILES, OP_NAMES, OP_PRESENT_COPY
};

/*
 * The way of an async job back to its environment. Node.js frees the thread-safe function when the
 * environment closes, also while a job runs, so the thread of the job uses it only under the lock.
 */
typedef struct {
    pthread_mutex_t lock;
    napi_threadsafe_function queue;
    bool closed;
    unsigned refs; /* the thread of the job, and the thread-safe function */
} way;

typedef struct {
    int op;
    wait_call *call; /* or NULL: the work runs on the thread of the job, with no limit */
    handle *subject;
    napi_ref subject_ref;
    arena texts;
    /* OP_OPEN */
    bigip_drivers *drivers;
    const char *journal;
    const bigip_secret_resolver *resolver;
    callback *credentials; /* until the providers take it */
    /* OP_INVOKE has one driver, and OP_INVOKE_DRIVERS has the drivers of OP_OPEN. */
    bigip_driver *driver;
    char *request;
    bigip_rrd_query rrd_query;
    bigip_rrd_origin archive_origin;
    bigip_rrd_dataset archive_dataset;
    size_t archive_limit;
    callback *archive_provider;
    bigip_rest_inventory_request *inventory_requests;
    size_t inventory_count;
    bigip_inventory_scope *inventory_scopes;
    bigip_association_lookup association_lookup;
    callback *association_resolver;
    /* OP_LOAD */
    bigip_load_options load;
    uint64_t max_age_ms; /* also of OP_NAMES */
    const char *kind;    /* also of OP_NAMES */
    bigip_key **keys;
    size_t key_count;
    /* OP_RUN has a run ID, OP_RUN_FOR_REQUEST has a request ID, and OP_DO_TASK has a task ID. */
    const char *id;
    /* OP_CLOSE */
    const char *digest;
    const char *actor;
    const char *reason;
    /* The inputs of a workload, DO and FAST, and the persistence query. */
    const char *document;
    const char *placement;
    /* OP_FIRST_CONTACT and OP_NETWORK */
    bigip_secret_token token;
    const char *service;
    /* OP_ENCRYPTED_UCS */
    bigip_encrypted_ucs_request ucs;
    uint64_t max_ucs_bytes;
    callback *staging;
    /* OP_ADOPT and OP_STATISTICS share the retained view. */
    bigip_adoption adoption;
    const char *statistics_kind;
    handle *view;
    napi_ref view_ref;
    /* OP_TLS_HANDSHAKE */
    struct {
        const char *endpoint;
        const char *name;
        uint32_t sni;
        bigip_bytes ca_pem;
        uint64_t timeout_ms;
        callback *inspect;
        bigip_error *callback_error;
        bigip_tls_rollout_request rollout;
        bigip_tls_serving_path path;
    } handshake;
    bigip_http_probe_request http_probe;
    slot *tls_slot;
    tls_operation tls_io;
    /* the result */
    bigip_result result;
    bigip_error *error;
    const char *refused; /* what the library did not take, when it gave no error */
    void *out;
    char *version; /* OP_PRESENT_COPY */
    /* the async form */
    way *way;
    napi_deferred deferred;
    /* the sync form */
    hub *hub;
    bool done;
} job;

/* True if the output is a text of the library: JSON, or the reply of a raw operation. */
static bool gives_text(int op) {
    switch (op) {
    case OP_STATISTICS: case OP_PERSISTENCE_COUNT: case OP_INVOKE: case OP_INVOKE_DRIVERS: case OP_WORKLOAD_STATUS:
    case OP_READINESS: case OP_LICENSE: case OP_FIRST_CONTACT: case OP_NETWORK: case OP_SOFTWARE:
    case OP_DO_EXTENSION: case OP_DO_PREVIEW: case OP_DO_CHANGES: case OP_DO_TASK:
    case OP_REVIEW: return true;
    default: return false;
    }
}

/* The providers of a job: its journal, or one in memory, with its resolver and its credentials function. */
static bool job_providers(job *self, bigip_providers **providers) {
    if (self->journal != NULL) {
        self->result = bigip_providers_journal(self->journal, providers, &self->error);
        if (self->result != BIGIP_SUCCEEDED) return false;
    } else {
        *providers = bigip_providers_in_memory();
    }
    if (self->resolver != NULL && !bigip_providers_set_secrets(*providers, self->resolver)) {
        self->refused = "the providers refused the secret resolver";
    } else if (self->credentials != NULL) {
        if (bigip_providers_set_credentials(*providers, program_credentials, self->credentials, library_release)) {
            self->credentials = NULL;
        } else {
            self->refused = "the providers refused the credentials function";
        }
    }
    if (self->refused == NULL) return true;
    bigip_providers_free(*providers);
    *providers = NULL;
    self->result = BIGIP_FAILED;
    return false;
}

static bool program_tls(void *context, uint64_t token, const bigip_tls_inspection_summary *summary);
static bool execute_tls_io(slot *self, tls_operation *operation);

static void execute(job *self) {
    void *subject = self->subject != NULL ? self->subject->ptr : NULL;
    const bigip_call *call = call_of(self->call);
    bigip_error **error = &self->error;
    switch (self->op) {
    case OP_OPEN: {
        bigip_providers *providers = NULL;
        if (!job_providers(self, &providers)) return;
        self->result =
            bigip_adaptor_open(self->drivers, providers, call, (bigip_adaptor **)&self->out, error);
        bigip_providers_free(providers);
        break;
    }
    case OP_ASSOCIATION: {
        bigip_estate *estate = NULL;
        self->result = bigip_estate_open(subject, NULL, 0, &estate, error);
        if (self->result != BIGIP_SUCCEEDED) break;
        const bigip_association_resolver resolver = {self->association_resolver, observe_association};
        self->result = bigip_estate_workload_associations(estate, &self->association_lookup, &resolver, call,
                                                         (bigip_association_report **)&self->out, error);
        bigip_estate_free(estate);
        break;
    }
    case OP_RRD_ARCHIVE: {
        const bigip_rrd_provider provider = {self->archive_provider, archive_origin, archive_copy};
        self->result = bigip_device_rrd_archive(subject, &self->archive_origin, self->archive_dataset,
                                                self->archive_limit, &provider, call,
                                                (bigip_rrd_archive **)&self->out, error);
        break;
    }
    case OP_RRD_HISTORY: {
        bigip_providers *providers = NULL;
        if (!job_providers(self, &providers)) return;
        self->result = bigip_driver_rrd_history(self->driver, providers, &self->rrd_query, call,
                                                (bigip_rrd_sample **)&self->out, error);
        bigip_providers_free(providers);
        break;
    }
    case OP_INVOKE:
    case OP_INVOKE_DRIVERS: {
        bigip_providers *providers = NULL;
        if (!job_providers(self, &providers)) return;
        self->result = self->op == OP_INVOKE
            ? bigip_driver_invoke(self->driver, providers, self->request, call, (char **)&self->out, error)
            : bigip_drivers_invoke(self->drivers, providers, self->request, call, (char **)&self->out, error);
        bigip_providers_free(providers);
        break;
    }
    case OP_INVENTORY_SNAPSHOT:
    case OP_INVENTORY_SET: {
        bigip_providers *providers = NULL;
        if (!job_providers(self, &providers)) return;
        if (self->op == OP_INVENTORY_SET) {
            self->result = bigip_driver_inventory_set(self->driver, providers, self->inventory_requests,
                self->inventory_count, call, (bigip_inventory_set **)&self->out, error);
        } else {
            self->result = bigip_driver_inventory_snapshot_rest(self->driver, providers, self->inventory_requests,
                self->inventory_count, call, (bigip_inventory_snapshot **)&self->out, error);
        }
        bigip_providers_free(providers);
        break;
    }
    case OP_INVENTORY_REFRESH:
        self->result = bigip_inventory_set_refresh(subject, self->inventory_scopes, self->inventory_count, call, error);
        break;
    case OP_LOAD:
        self->result = bigip_device_load_kept(subject, &self->load, self->max_age_ms,
                                              (bigip_view **)&self->out, error);
        break;
    case OP_NAMES:
        self->result = bigip_device_names_kept(subject, self->kind, self->max_age_ms, call,
                                               (bigip_keys **)&self->out, error);
        break;
    case OP_HTTP_PROBE:
        self->result = bigip_http_probe_observe(&self->http_probe, (bigip_http_probe_evidence **)&self->out, error);
        break;
    case OP_TLS_HANDSHAKE:
        if (self->handshake.inspect == NULL) {
            self->result = bigip_tls_probe_handshake(self->handshake.endpoint, self->handshake.name,
                self->handshake.sni, self->handshake.ca_pem, self->handshake.timeout_ms,
                (bigip_tls_handshake **)&self->out, error);
        } else {
            self->result = bigip_tls_inspect_handshake(self->handshake.endpoint, self->handshake.name,
                self->handshake.sni, self->handshake.ca_pem, self->handshake.timeout_ms,
                program_tls, self, (bigip_tls_handshake **)&self->out, error);
        }
        break;
    case OP_TLS_SERVING:
        self->result = bigip_tls_observe_serving(&self->handshake.rollout, &self->handshake.path,
            self->handshake.endpoint, self->handshake.ca_pem, self->handshake.timeout_ms,
            program_tls, self, (bigip_tls_serving_receipt **)&self->out, error);
        break;
    case OP_TLS_IO:
        if (execute_tls_io(self->tls_slot, &self->tls_io)) {
            self->result = self->tls_io.result;
            self->error = self->tls_io.error;
        } else {
            self->result = BIGIP_FAILED;
            self->refused = "the TLS inspection is inactive or already has an operation in flight";
        }
        break;
    case OP_ENCRYPTED_UCS: {
        const bigip_ucs_writer writer = {self->staging, stage_part, flush_staging};
        self->result = bigip_device_download_encrypted_ucs(subject, &self->ucs, self->max_ucs_bytes,
                                                          &writer, call, (bigip_ucs_receipt **)&self->out, error);
        break;
    }
    case OP_STATISTICS:
        self->result = bigip_device_statistics_tagged(subject, self->view->ptr, self->statistics_kind, call,
                                                     (char **)&self->out, error);
        break;
    case OP_PERSISTENCE_COUNT:
        self->result = bigip_device_persistence_count(subject, self->document, call, (char **)&self->out, error);
        break;
    case OP_WORKLOAD_STATUS:
        self->result = bigip_device_workload_status(subject, self->document, self->placement, call,
                                                    (char **)&self->out, error);
        break;
    case OP_READINESS:
        self->result = bigip_device_baseline_readiness(subject, call, (char **)&self->out, error);
        break;
    case OP_LICENSE:
        self->result = bigip_device_license_status(subject, call, (char **)&self->out, error);
        break;
    case OP_FIRST_CONTACT:
        self->result = bigip_device_first_contact(subject, &self->token, call, (char **)&self->out, error);
        break;
    case OP_NETWORK:
        self->result = bigip_device_network_settings(subject, self->service, call, (char **)&self->out, error);
        break;
    case OP_SOFTWARE:
        self->result = bigip_device_software_inventory(subject, call, (char **)&self->out, error);
        break;
    case OP_DO_EXTENSION:
        self->result = bigip_device_onboarding_extension(subject, call, (char **)&self->out, error);
        break;
    case OP_DO_PREVIEW:
        self->result = bigip_device_onboarding_preview(subject, self->document, call, (char **)&self->out, error);
        break;
    case OP_DO_CHANGES:
        self->result = bigip_device_onboarding_changes(subject, self->document, call, (char **)&self->out, error);
        break;
    case OP_DO_TASK:
        self->result = bigip_device_onboarding_task(subject, self->id, call, (char **)&self->out, error);
        break;
    case OP_TX_LOAD:
        self->result = bigip_transaction_load(subject, call, error);
        break;
    case OP_TX_COMPARE:
        self->result = bigip_transaction_compare(subject, call, error);
        break;
    case OP_FAST_RENDER:
        self->result =
            bigip_device_fast_render(subject, self->document, call, (bigip_fast_application **)&self->out, error);
        break;
    case OP_TEMPORARY_FILES:
        self->result = bigip_run_temporary_files(subject, call, (bigip_temporary_files **)&self->out, error);
        break;
    case OP_QUALIFY:
        self->result = bigip_transaction_qualify(subject, call, (bigip_preview **)&self->out, error);
        break;
    case OP_SUBMIT:
        self->result = bigip_transaction_submit(subject, call, (bigip_run **)&self->out, error);
        break;
    case OP_COMMIT:
        self->result = bigip_transaction_commit(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_PREPARE:
        self->result = bigip_transaction_prepare(subject, call, (bigip_prepared **)&self->out, error);
        break;
    case OP_PREPARED_COMMIT:
        self->result = bigip_prepared_commit(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_PREPARED_STOP:
        self->result = bigip_prepared_stop(subject, call, (bigip_run_status **)&self->out, error);
        break;
    case OP_STATUS:
        self->result = bigip_run_status_of(subject, call, (bigip_run_status **)&self->out, error);
        break;
    case OP_OUTCOME:
        self->result = bigip_run_outcome(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_STOP:
        self->result = bigip_run_stop(subject, call, (bigip_run_status **)&self->out, error);
        break;
    case OP_REVIEW:
        self->result = bigip_run_review(subject, call, (char **)&self->out, error);
        break;
    case OP_CLOSE:
        self->result = bigip_run_close(subject, self->digest, self->actor, self->reason, call,
                                       (bigip_run_status **)&self->out, error);
        break;
    case OP_REVERT:
        self->result = bigip_outcome_revert(subject, call, (bigip_outcome **)&self->out, error);
        break;
    case OP_RUN:
        self->result = bigip_adaptor_run(subject, self->id, call, (bigip_run **)&self->out, error);
        break;
    case OP_RUN_FOR_REQUEST:
        self->result = bigip_adaptor_run_for_request(subject, self->id, call, (bigip_run **)&self->out, error);
        break;
    case OP_FIND_RUN:
        self->result = bigip_transaction_find_run(subject, call, (bigip_run **)&self->out, error);
        break;
    case OP_RECOVER:
        self->result = bigip_adaptor_recover(subject, call, (bigip_run_statuses **)&self->out, error);
        break;
    case OP_ADOPT:
        self->adoption.call = call;
        self->adoption.expected = self->view != NULL ? self->view->ptr : NULL;
        self->result = bigip_device_adopt(subject, (const bigip_key *const *)self->keys, self->key_count,
                                          &self->adoption, (bigip_claims **)&self->out, error);
        break;
    case OP_CLAIMS:
        self->result = bigip_device_claims(subject, (const bigip_key *const *)self->keys, self->key_count,
                                           (bigip_claims **)&self->out, error);
        break;
    case OP_PRESENT_COPY:
        self->result = bigip_device_present_copy(subject, self->keys[0], call, (bigip_key **)&self->out,
                                                 &self->version, error);
        break;
    case OP_RELINQUISH:
        self->result = bigip_device_relinquish(subject, (const bigip_key *const *)self->keys, self->key_count,
                                               &self->adoption, (bigip_claims **)&self->out, error);
        break;
    default:
        break;
    }
    if ((self->op == OP_TLS_HANDSHAKE || self->op == OP_TLS_SERVING) &&
        self->handshake.callback_error != NULL) {
        bigip_error_free(self->error);
        self->error = self->handshake.callback_error;
        self->handshake.callback_error = NULL;
    }
}

/* Frees what the job holds. Without an environment, the references stay. */
static void job_free(napi_env env, job *self) {
    if (self->subject != NULL) {
        end_handle(self->subject, END_JOB);
        if (env != NULL) napi_delete_reference(env, self->subject_ref);
    }
    if (self->view != NULL) {
        end_handle(self->view, END_JOB);
        if (env != NULL) napi_delete_reference(env, self->view_ref);
    }
    for (size_t i = 0; i < self->key_count; ++i) bigip_key_free(self->keys[i]);
    wait_call_release(self->call);
    bigip_drivers_free(self->drivers);
    bigip_driver_free(self->driver);
    free_text(self->request);
    if (self->credentials != NULL) library_release(self->credentials);
    if (self->staging != NULL) library_release(self->staging);
    if (self->op == OP_ENCRYPTED_UCS) bigip_ucs_receipt_free(self->out);
    bigip_secret_resolver_free(self->resolver);
    bigip_error_free(self->error);
    if (gives_text(self->op)) bigip_text_free(self->out);
    if (self->op == OP_RRD_HISTORY) bigip_rrd_sample_free(self->out);
    if (self->archive_provider != NULL) library_release(self->archive_provider);
    if (self->association_resolver != NULL) library_release(self->association_resolver);
    if (self->op == OP_ASSOCIATION) {
        bigip_key_free((bigip_key *)self->association_lookup.object.key);
        bigip_association_report_free(self->out);
    }
    if (self->op == OP_RRD_ARCHIVE) bigip_rrd_archive_free(self->out);
    if (self->op == OP_INVENTORY_SNAPSHOT) bigip_inventory_snapshot_free(self->out);
    if (self->op == OP_INVENTORY_SET) bigip_inventory_set_free(self->out);
    if (self->op == OP_TLS_HANDSHAKE) bigip_tls_handshake_free(self->out);
    if (self->op == OP_HTTP_PROBE) bigip_http_probe_free(self->out);
    if (self->op == OP_TLS_SERVING) bigip_tls_serving_receipt_free(self->out);
    if (self->handshake.inspect != NULL) library_release(self->handshake.inspect);
    if (self->tls_slot != NULL) slot_release(self->tls_slot);
    if (self->tls_io.bytes != NULL) {
        for (size_t i = 0; i < self->tls_io.length; ++i) {
            ((volatile uint8_t *)self->tls_io.bytes)[i] = 0;
        }
        free(self->tls_io.bytes);
    }
    if (self->op == OP_PRESENT_COPY) bigip_key_free(self->out);
    bigip_text_free(self->version);
    arena_free(&self->texts);
    free(self);
}

static napi_value http_probe_value(napi_env env, const bigip_http_probe_evidence *evidence);
static napi_value tls_handshake_value(napi_env env, const bigip_tls_handshake *observation);
static napi_value tls_serving_value(napi_env env, const bigip_tls_serving_receipt *receipt);
static napi_value tls_io_value(napi_env env, const tls_operation *operation);

/* The value of a finished job, on the thread of the environment. It takes the output. */
static napi_value job_value(napi_env env, job *self) {
    if (self->result != BIGIP_SUCCEEDED) {
        bigip_error *error = self->error;
        self->error = NULL;
        if (error == NULL) {
            return pair(env, refusal_value(env, self->refused != NULL ? self->refused : "the library gave no error"),
                        NULL);
        }
        return failed(env, error);
    }
    void *out = self->out;
    self->out = NULL;
    napi_value value = NULL;
    if (gives_text(self->op)) {
        value = string_or_null(env, out);
        bigip_text_free(out);
        return pair(env, NULL, value);
    }
    switch (self->op) {
    case OP_OPEN: value = wrap(env, H_ADAPTOR, out); break;
    case OP_ASSOCIATION:
        value = association_report_value(env, out);
        bigip_association_report_free(out);
        if (value == NULL) return pair(env, refusal_value(env, "the native association lookup has no result"), NULL);
        break;
    case OP_RRD_ARCHIVE:
        value = archive_value(env, out);
        bigip_rrd_archive_free(out);
        if (value == NULL) return pair(env, refusal_value(env, "the native RRD archive has no result"), NULL);
        break;
    case OP_RRD_HISTORY:
        value = rrd_value(env, out);
        bigip_rrd_sample_free(out);
        if (value == NULL) return pair(env, refusal_value(env, "the native RRD history has no result"), NULL);
        break;
    case OP_INVENTORY_SET: value = wrap(env, H_INVENTORY_SET, out); break;
    case OP_INVENTORY_REFRESH: napi_get_undefined(env, &value); break;
    case OP_INVENTORY_SNAPSHOT: value = wrap(env, H_INVENTORY_SNAPSHOT, out); break;
    case OP_HTTP_PROBE:
        value = http_probe_value(env, out);
        bigip_http_probe_free(out);
        if (value == NULL) return pair(env, refusal_value(env, "the native HTTP probe has no evidence"), NULL);
        break;
    case OP_TLS_HANDSHAKE:
        value = tls_handshake_value(env, out);
        bigip_tls_handshake_free(out);
        break;
    case OP_TLS_SERVING:
        value = tls_serving_value(env, out);
        bigip_tls_serving_receipt_free(out);
        break;
    case OP_TLS_IO: value = tls_io_value(env, &self->tls_io); break;
    case OP_ENCRYPTED_UCS:
        value = ucs_receipt_value(env, out);
        bigip_ucs_receipt_free(out);
        break;
    case OP_LOAD: {
        /* The view keeps the native view for later operations against it. */
        value = view_value(env, out);
        napi_value kept = wrap(env, H_VIEW, out);
        if (kept != NULL) napi_set_named_property(env, value, "handle", kept);
        break;
    }
    case OP_FAST_RENDER: {
        napi_value handle = wrap(env, H_FAST, out);
        if (handle == NULL) return NULL;
        const char *const texts[] = {
            bigip_fast_application_template(out), bigip_fast_application_tenant(out),
            bigip_fast_application_name(out), bigip_fast_application_declaration(out),
        };
        napi_create_array_with_length(env, 5, &value);
        napi_set_element(env, value, 0, handle);
        for (uint32_t i = 0; i < 4; ++i) napi_set_element(env, value, i + 1, string_or_null(env, texts[i]));
        break;
    }
    case OP_TEMPORARY_FILES:
        value = string_or_null(env, bigip_temporary_files_json(out));
        bigip_temporary_files_free(out);
        break;
    case OP_NAMES: {
        const size_t count = bigip_keys_count(out);
        napi_create_array_with_length(env, count, &value);
        for (size_t i = 0; i < count; ++i) {
            napi_set_element(env, value, (uint32_t)i, key_value(env, bigip_keys_at(out, i)));
        }
        bigip_keys_free(out);
        break;
    }
    case OP_PRESENT_COPY:
        if (out == NULL) {
            napi_get_null(env, &value);
            break;
        }
        napi_create_array_with_length(env, 2, &value);
        napi_set_element(env, value, 0, key_value(env, out));
        napi_set_element(env, value, 1, string_or_null(env, self->version));
        bigip_key_free(out);
        break;
    case OP_ADOPT:
    case OP_CLAIMS:
    case OP_RELINQUISH:
        value = claims_value(env, out);
        bigip_claims_free(out);
        break;
    case OP_QUALIFY:
        value = preview_value(env, out);
        bigip_preview_free(out);
        break;
    case OP_SUBMIT:
    case OP_RUN:
    case OP_RUN_FOR_REQUEST: value = run_value(env, out); break;
    case OP_FIND_RUN:
        if (out != NULL) value = run_value(env, out);
        else napi_get_null(env, &value);
        break;
    case OP_PREPARE: value = prepared_value(env, out); break;
    case OP_COMMIT:
    case OP_OUTCOME:
    case OP_REVERT:
    case OP_PREPARED_COMMIT: value = outcome_value(env, out); break;
    case OP_STATUS:
    case OP_STOP:
    case OP_CLOSE:
    case OP_PREPARED_STOP:
        value = status_value(env, out);
        bigip_run_status_free(out);
        break;
    case OP_RECOVER: {
        const size_t count = bigip_run_statuses_count(out);
        napi_create_array_with_length(env, count, &value);
        for (size_t i = 0; i < count; ++i) {
            napi_set_element(env, value, (uint32_t)i, status_value(env, bigip_run_statuses_at(out, i)));
        }
        bigip_run_statuses_free(out);
        break;
    }
    default: break;
    }
    return pair(env, NULL, value);
}

/* The function of the library returned, so the job releases the call on its own thread. */
static void execute_and_release(job *self) {
    execute(self);
    wait_call_release(self->call);
    self->call = NULL;
}

static void way_release(way *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        pthread_mutex_destroy(&self->lock);
        free(self);
    }
}

/* Node.js calls this when the thread-safe function ends, also when its environment closes. */
static void way_closed(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    way *self = data;
    pthread_mutex_lock(&self->lock);
    self->closed = true;
    pthread_mutex_unlock(&self->lock);
    way_release(self);
}

static void *async_job(void *data) {
    job *self = data;
    execute_and_release(self);
    /* The event loop can free the job as soon as it has it. */
    way *back = self->way;
    pthread_mutex_lock(&back->lock);
    const bool sent =
        !back->closed && napi_call_threadsafe_function(back->queue, self, napi_tsfn_nonblocking) == napi_ok;
    /* A refused call already ended the use by this thread. */
    if (sent) napi_release_threadsafe_function(back->queue, napi_tsfn_release);
    pthread_mutex_unlock(&back->lock);
    way_release(back);
    if (!sent) job_free(NULL, self);
    return NULL;
}

/* Runs on the thread of the environment when the job ends. */
static void job_done(napi_env env, napi_value function, void *context, void *data) {
    (void)function;
    (void)context;
    job *self = data;
    if (env == NULL) {
        job_free(NULL, self);
        return;
    }
    napi_resolve_deferred(env, self->deferred, job_value(env, self));
    job_free(env, self);
}

static void *sync_job(void *data) {
    job *self = data;
    execute_and_release(self);
    hub *owner = self->hub;
    pthread_mutex_lock(&owner->lock);
    self->done = true;
    pthread_cond_broadcast(&owner->changed);
    pthread_mutex_unlock(&owner->lock);
    return NULL;
}

static bool start_thread(void *(*body)(void *), void *data) {
    pthread_attr_t attributes;
    pthread_t thread;
    if (pthread_attr_init(&attributes) != 0) return false;
    const bool started = pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED) == 0 &&
                         pthread_attr_setstacksize(&attributes, STACK_SIZE) == 0 &&
                         pthread_create(&thread, &attributes, body, data) == 0;
    pthread_attr_destroy(&attributes);
    return started;
}

/* After a sync wait: the event loop runs the calls that are still in the queue. */
static void end_pump(hub *owner) {
    pthread_mutex_lock(&owner->lock);
    if (--owner->pumping == 0 && owner->head != NULL && !owner->wake_closed) {
        napi_call_threadsafe_function(owner->wake, NULL, napi_tsfn_nonblocking);
    }
    pthread_mutex_unlock(&owner->lock);
}

/*
 * The sync form: the job runs on its own thread, and this thread waits. While it waits, it runs
 * each call of a sync function of the program, inside this native call.
 */
static napi_value run_sync(napi_env env, job *self) {
    hub *owner = hub_of(env);
    self->hub = owner;
    pthread_mutex_lock(&owner->lock);
    ++owner->pumping;
    pthread_mutex_unlock(&owner->lock);
    if (!start_thread(sync_job, self)) {
        end_pump(owner);
        job_free(env, self);
        napi_throw_error(env, NULL, "the system refused a new thread");
        return NULL;
    }
    for (;;) {
        pthread_mutex_lock(&owner->lock);
        while (!self->done && owner->head == NULL) pthread_cond_wait(&owner->changed, &owner->lock);
        const bool done = self->done && owner->head == NULL;
        pthread_mutex_unlock(&owner->lock);
        if (done) break;
        slot *next = dequeue(owner);
        if (next != NULL) run_queued(env, next);
    }
    end_pump(owner);
    napi_value value = job_value(env, self);
    job_free(env, self);
    return value;
}

static napi_value run_async(napi_env env, job *self) {
    napi_value name, promise;
    way *back = calloc(1, sizeof *back);
    if (back == NULL) {
        job_free(env, self);
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    pthread_mutex_init(&back->lock, NULL);
    back->refs = 2;
    if (napi_create_string_utf8(env, "bigip-control call", NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_threadsafe_function(env, NULL, NULL, name, 0, 1, back, way_closed, NULL, job_done, &back->queue) !=
            napi_ok) {
        pthread_mutex_destroy(&back->lock);
        free(back);
        job_free(env, self);
        napi_throw_error(env, NULL, "Node.js refused a thread-safe function");
        return NULL;
    }
    self->way = back;
    if (napi_create_promise(env, &self->deferred, &promise) != napi_ok) {
        napi_release_threadsafe_function(back->queue, napi_tsfn_abort);
        way_release(back);
        job_free(env, self);
        return NULL;
    }
    if (!start_thread(async_job, self)) {
        napi_value error, message;
        napi_create_string_utf8(env, "the system refused a new thread", NAPI_AUTO_LENGTH, &message);
        napi_create_error(env, NULL, message, &error);
        napi_reject_deferred(env, self->deferred, error);
        napi_release_threadsafe_function(back->queue, napi_tsfn_abort);
        way_release(back);
        job_free(env, self);
    }
    return promise;
}

/* A new job, with a subject that it holds until it ends. */
static job *new_job(napi_env env, int op, napi_value subject, uint32_t type) {
    job *self = calloc(1, sizeof *self);
    if (self == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    self->op = op;
    if (subject != NULL) {
        handle *held = handle_of(env, subject, type);
        if (held == NULL || napi_create_reference(env, subject, 1, &self->subject_ref) != napi_ok) {
            free(self);
            return NULL;
        }
        retain_use(held);
        self->subject = held;
    }
    return self;
}

static bool job_view(napi_env env, job *self, napi_value value) {
    handle *view = handle_of(env, value, H_VIEW);
    if (view == NULL || napi_create_reference(env, value, 1, &self->view_ref) != napi_ok) return false;
    retain_use(view);
    self->view = view;
    return true;
}

/*
 * The form and the call: (sync, call) are the first two arguments of each call with I/O. The call
 * is a value of callNew(), or null. The job takes its own reference with wait_call_retain().
 */
static bool form_of(napi_env env, napi_value *args, bool *sync, wait_call **call) {
    *call = NULL;
    if (napi_get_value_bool(env, args[0], sync) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected the form and a call");
        return false;
    }
    if (is_nullish(env, args[1])) return true;
    handle *held = handle_of(env, args[1], H_CALL);
    if (held == NULL) return false;
    *call = held->ptr;
    return true;
}

/* callNew(timeout): a call with a limit in milliseconds from now; 0 has no limit. */
static napi_value call_new(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1];
    double limit = 0;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok ||
        (count >= 1 && !is_nullish(env, args[0]) && napi_get_value_double(env, args[0], &limit) != napi_ok) ||
        !(limit >= 0) || limit > 4294967295.0) {
        napi_throw_type_error(env, NULL, "expected a limit in milliseconds");
        return NULL;
    }
    wait_call *self = calloc(1, sizeof *self);
    if (self == NULL || (self->call = bigip_call_new(limit > 0 && limit < 1 ? 1 : (uint32_t)limit)) == NULL) {
        free(self);
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    pthread_mutex_init(&self->lock, NULL);
    self->refs = 1;
    return wrap(env, H_CALL, self);
}

/* callId(call): the number of the call, which slotFail() also gives. */
static napi_value call_id(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value id;
    handle *held = handle_of(env, args[0], H_CALL);
    if (held == NULL || napi_create_double(env, (double)bigip_call_id(call_of(held->ptr)), &id) != napi_ok) return NULL;
    return id;
}

/* callCancel(call): ends each wait that uses the call, now and later. */
static napi_value call_cancel(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1];
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    handle *held = handle_of(env, args[0], H_CALL);
    if (held != NULL) bigip_call_cancel(call_of(held->ptr));
    return NULL;
}

static napi_value run_job(napi_env env, job *self, bool sync) {
    return sync ? run_sync(env, self) : run_async(env, self);
}

/* A job on one subject, with no other argument: load, qualify, submit and others. */
static napi_value subject_call(napi_env env, napi_callback_info info, int op, uint32_t type) {
    size_t count = 3;
    napi_value args[3];
    bool sync;
    wait_call *call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 3 ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, op, args[2], type);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    return run_job(env, self, sync);
}

#define SUBJECT_CALL(name, op, type) \
    static napi_value name(napi_env env, napi_callback_info info) { return subject_call(env, info, op, type); }

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * A device: a key, a load, a transaction, and the drafts and the reads of the baseline and of a workload.
 */

/* A key of the device from its texts: the kind and the name of the object, then those of a part of
 * it, and so on. False with a pending exception. True with *key NULL and the error for a key that
 * the library refused. */
static bool key_arg(napi_env env, const handle *device, napi_value value, arena *texts,
                    bigip_key **key, bigip_error **error) {
    const char **parts;
    size_t count;
    *key = NULL;
    if (!texts_arg(env, value, texts, &parts, &count))
        return false;
    if (count == 0 || count % 2 != 0) {
        napi_throw_type_error(env, NULL, "expected a key");
        return false;
    }
    for (size_t i = 0; i < count; i += 2) {
        bigip_key *owner = *key;
        *key = NULL;
        const bigip_result result =
            owner != NULL ? bigip_key_part(owner, parts[i], parts[i + 1], key, error)
            : device != NULL ? bigip_device_key(device->ptr, parts[i], parts[i + 1], key, error)
                             : bigip_key_new(parts[i], parts[i + 1], key, error);
        bigip_key_free(owner);
        if (result != BIGIP_SUCCEEDED)
            return true;
    }
    return true;
}

/* Keys are the texts of key_arg. For a kept load the age precedes the optional partial flag. */
static napi_value load_device(napi_env env, napi_callback_info info, bool kept) {
    size_t count = 9;
    napi_value args[9];
    bool sync, ok, array = false;
    wait_call *call;
    uint32_t length = 0;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < (kept ? 8u : 7u) ||
        !form_of(env, args, &sync, &call)) {
        return NULL;
    }
    job *self = new_job(env, OP_LOAD, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if (kept && !count_arg(env, args[7], &self->max_age_ms, "expected a non-negative maximum age in milliseconds")) {
        job_free(env, self);
        return NULL;
    }
    const size_t partial = kept ? 8u : 7u;
    if (count > partial && napi_get_value_bool(env, args[partial], &self->load.partial) != napi_ok) {
        job_free(env, self);
        return NULL;
    }
    self->load.call = call_of(self->call);
    self->kind = optional_text(env, args[3], &self->texts, &ok);
    self->load.kinds = &self->kind;
    self->load.kind_count = self->kind != NULL;
    if (!ok || napi_is_array(env, args[4], &array) != napi_ok || !array ||
        napi_get_array_length(env, args[4], &length) != napi_ok ||
        (self->keys = keep(&self->texts, calloc(length ? length : 1, sizeof *self->keys))) == NULL) {
        if (!ok || !array) napi_throw_type_error(env, NULL, "expected an array of keys");
        job_free(env, self);
        return NULL;
    }
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry;
        bigip_error *error = NULL;
        if (napi_get_element(env, args[4], i, &entry) != napi_ok ||
            !key_arg(env, self->subject, entry, &self->texts, &self->keys[i], &error)) {
            job_free(env, self);
            return NULL;
        }
        if (self->keys[i] == NULL) {
            job_free(env, self);
            napi_value value = failed(env, error);
            if (sync) return value;
            napi_deferred deferred;
            napi_value promise;
            napi_create_promise(env, &deferred, &promise);
            napi_resolve_deferred(env, deferred, value);
            return promise;
        }
        self->key_count = i + 1;
    }
    self->load.keys = (const bigip_key *const *)self->keys;
    self->load.key_count = self->key_count;
    if (!texts_arg(env, args[5], &self->texts, (const char ***)&self->load.follow, &self->load.follow_count) ||
        napi_get_value_bool(env, args[6], &self->load.whole) != napi_ok) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

static napi_value device_load(napi_env env, napi_callback_info info) { return load_device(env, info, false); }
static napi_value device_load_kept(napi_env env, napi_callback_info info) { return load_device(env, info, true); }

/* deviceNames(sync, call, device, kind, age) gives the keys. With an age of 0, the device answers. */
static napi_value device_names(napi_env env, napi_callback_info info) {
    ARGS(5)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_NAMES, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if ((self->kind = text_arg(env, args[3], &self->texts)) == NULL ||
        !count_arg(env, args[4], &self->max_age_ms, "expected a non-negative maximum age in milliseconds")) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* deviceDownloadEncryptedUCS(sync, call, device, member, version, build, name, size, digest, limit, stage). */
static napi_value device_download_encrypted_ucs(napi_env env, napi_callback_info info) {
    ARGS(11)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_ENCRYPTED_UCS, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    bigip_bytes *identity[] = {&self->ucs.device.member, &self->ucs.device.version, &self->ucs.device.build};
    for (size_t i = 0; i < sizeof identity / sizeof *identity; ++i) {
        const char *text = text_arg(env, args[i + 3], &self->texts);
        if (text == NULL) {
            job_free(env, self);
            return NULL;
        }
        *identity[i] = (bigip_bytes){(const uint8_t *)text, strlen(text)};
    }
    self->ucs.name = text_arg(env, args[6], &self->texts);
    if (self->ucs.name == NULL ||
        !count_arg(env, args[7], &self->ucs.size, "expected a non-negative reviewed UCS size") ||
        (self->ucs.sha256 = text_arg(env, args[8], &self->texts)) == NULL ||
        !count_arg(env, args[9], &self->max_ucs_bytes, "expected a non-negative UCS byte limit") ||
        (self->staging = new_callback(env, args[10], STAGING, sync)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

static void set_count(napi_env env, napi_value object, const char *name, uint64_t count) {
    napi_value value;
    napi_create_double(env, (double)count, &value);
    napi_set_named_property(env, object, name, value);
}

/* deviceCaches(device) gives {entries, bytes, hits, misses, writes} of each cache. */
static napi_value device_caches(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL) return NULL;
    bigip_caches *caches = NULL;
    bigip_error *error = NULL;
    if (bigip_device_caches(device->ptr, &caches, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value list;
    const size_t length = bigip_caches_count(caches);
    napi_create_array_with_length(env, length, &list);
    for (size_t i = 0; i < length; ++i) {
        const bigip_cache_status *status = bigip_caches_at(caches, i);
        napi_value object;
        napi_create_object(env, &object);
        set_count(env, object, "entries", status->entries);
        set_count(env, object, "bytes", status->bytes);
        set_count(env, object, "hits", status->hits);
        set_count(env, object, "misses", status->misses);
        set_count(env, object, "writes", status->writes);
        napi_set_element(env, list, (uint32_t)i, object);
    }
    bigip_caches_free(caches);
    return pair(env, NULL, list);
}

static napi_value device_clear_caches(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL) return NULL;
    bigip_error *error = NULL;
    if (bigip_device_clear_caches(device->ptr, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    return pair(env, NULL, NULL);
}

/* deviceStatistics(sync, call, device, view, kind) gives the facet as tagged JSON. */
static napi_value device_statistics(napi_env env, napi_callback_info info) {
    ARGS(5)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_STATISTICS, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->statistics_kind = text_arg(env, args[4], &self->texts);
    if (self->statistics_kind == NULL || !job_view(env, self, args[3])) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* devicePersistenceCount(sync, call, device, query) gives the scoped count as JSON. */
static napi_value device_persistence_count(napi_env env, napi_callback_info info) {
    ARGS(4)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_PERSISTENCE_COUNT, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->document = text_arg(env, args[3], &self->texts);
    if (self->document == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* deviceKey(device, [kind, path]) gives the key. */
static napi_value device_key(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    handle *device = handle_of(env, args[0], H_DEVICE);
    if (device == NULL || !key_arg(env, device, args[1], &texts, &key, &error)) {
        arena_free(&texts);
        return NULL;
    }
    arena_free(&texts);
    if (key == NULL) return failed(env, error);
    napi_value result = key_value(env, key);
    bigip_key_free(key);
    return pair(env, NULL, result);
}

static napi_value transaction_value(napi_env env, bigip_transaction *tx) {
    napi_value result;
    napi_value id = string_or_null(env, bigip_transaction_request_id(tx));
    napi_value wrapped = wrap(env, H_TX, tx);
    if (wrapped == NULL) return NULL;
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, wrapped);
    napi_set_element(env, result, 1, id);
    return result;
}

/* deviceTransaction(device, requestId|null) gives [handle, requestId]. */
static napi_value device_transaction(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    bool ok = false;
    handle *device = handle_of(env, args[0], H_DEVICE);
    char *id = device != NULL ? optional_text(env, args[1], &texts, &ok) : NULL;
    if (!ok) {
        arena_free(&texts);
        return NULL;
    }
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_transaction(device->ptr, id, &tx, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);
}

/* The drafts of the baseline and of a workload. `texts` has the arguments in the order of the C header, and the request
 * ID last. `tokens` is the number of secret tokens. */
typedef enum {
    NATIVE, DECLARED, DECLARED_RETIREMENT, IAPP, IAPP_CHANGE, IAPP_RETIREMENT, LX, LX_INPUTS, LX_ACTION,
    PASSWORD, PROVISION, NETWORK, ONBOARD, PACKAGE, PACKAGE_CHANGE, PACKAGE_REMOVAL, SOFTWARE,
    AS3, AS3_RETIREMENT, FAST_RETIREMENT
} draft;

static const struct {
    const char *name;
    size_t texts;
    bool generation;
    size_t tokens;
} drafts[] = {
    [NATIVE] = {"native", 3, false, 0},
    [DECLARED] = {"declared", 3, false, 0},
    [AS3] = {"as3", 4, false, 0},
    [DECLARED_RETIREMENT] = {"retireDeclared", 3, false, 0},
    [IAPP] = {"createIapp", 4, true, 1},
    [IAPP_CHANGE] = {"reconfigureIapp", 4, true, 1},
    [IAPP_RETIREMENT] = {"retireIapp", 3, false, 0},
    [LX] = {"createIappLx", 4, true, 1},
    [LX_INPUTS] = {"updateIappLx", 3, false, 1},
    [LX_ACTION] = {"setIappLx", 4, false, 0},
    [PASSWORD] = {"replacePassword", 1, false, 2},
    [PROVISION] = {"provision", 3, false, 0},
    [NETWORK] = {"setNetwork", 2, false, 0},
    [ONBOARD] = {"onboard", 2, false, 1},
    [PACKAGE] = {"installPackage", 3, false, 0},
    [PACKAGE_CHANGE] = {"upgradePackage", 4, false, 0},
    [PACKAGE_REMOVAL] = {"uninstallPackage", 2, false, 0},
    [SOFTWARE] = {"installSoftware", 4, false, 0},
    [AS3_RETIREMENT] = {"retireAs3", 3, false, 0},
    [FAST_RETIREMENT] = {"retireFast", 4, false, 0},
};

/* A secret token from [secret, source|null, version|null]. False with a pending exception. */
static bool token_arg(napi_env env, napi_value value, arena *texts, bigip_secret_token *token) {
    napi_value part[3];
    bool ok = false;
    for (uint32_t i = 0; i < 3; ++i) {
        if (napi_get_element(env, value, i, &part[i]) != napi_ok) return false;
    }
    if ((token->secret = text_arg(env, part[0], texts)) == NULL) return false;
    token->source = optional_text(env, part[1], texts, &ok);
    if (ok) token->version = optional_text(env, part[2], texts, &ok);
    return ok;
}

/* deviceDraft(device, name, texts, generation|null, tokens) gives [handle, requestId]. A token is
 * [secret, source, version]. */
static napi_value device_draft(napi_env env, napi_callback_info info) {
    ARGS(5)
    arena texts = {0};
    const char **text = NULL;
    size_t length = 0, kind = 0;
    uint64_t generation = 0;
    bigip_secret_token token[2] = {0};
    handle *device = handle_of(env, args[0], H_DEVICE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (name == NULL || !texts_arg(env, args[2], &texts, &text, &length)) goto refused;
    while (kind < sizeof drafts / sizeof drafts[0] && strcmp(drafts[kind].name, name) != 0) ++kind;
    if (kind == sizeof drafts / sizeof drafts[0] || length != drafts[kind].texts) {
        napi_throw_type_error(env, NULL, "unknown draft");
        goto refused;
    }
    if (drafts[kind].generation &&
        !count_arg(env, args[3], &generation, "the generation of a template is a whole number from 0")) {
        goto refused;
    }
    for (uint32_t i = 0; i < drafts[kind].tokens; ++i) {
        napi_value item;
        if (napi_get_element(env, args[4], i, &item) != napi_ok || !token_arg(env, item, &texts, &token[i])) goto refused;
    }

    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_FAILED;
    void *on = device->ptr;
    switch ((draft)kind) {
    case NATIVE: result = bigip_device_workload(on, text[0], text[1], text[2], &tx, &error); break;
    case DECLARED: result = bigip_device_declared_workload(on, text[0], text[1], text[2], &tx, &error); break;
    case AS3: result = bigip_device_as3_workload(on, text[0], text[1], text[2], text[3], &tx, &error); break;
    case DECLARED_RETIREMENT:
        result = bigip_device_declared_retirement(on, text[0], text[1], text[2], &tx, &error);
        break;
    case IAPP:
        result = bigip_device_iapp_creation(on, text[0], text[1], generation, token, text[2], text[3], &tx, &error);
        break;
    case IAPP_CHANGE:
        result =
            bigip_device_iapp_reconfiguration(on, text[0], text[1], generation, token, text[2], text[3], &tx, &error);
        break;
    case IAPP_RETIREMENT: result = bigip_device_iapp_retirement(on, text[0], text[1], text[2], &tx, &error); break;
    case LX:
        result = bigip_device_iapps_lx_creation(on, text[0], text[1], generation, token, text[2], text[3], &tx, &error);
        break;
    case LX_INPUTS:
        result = bigip_device_iapps_lx_input_update(on, text[0], token, text[1], text[2], &tx, &error);
        break;
    case LX_ACTION:
        result = bigip_device_iapps_lx_lifecycle(on, text[0], text[1], text[2], text[3], &tx, &error);
        break;
    case PASSWORD:
        result = bigip_device_first_contact_password(on, &token[0], &token[1], text[0], &tx, &error);
        break;
    case PROVISION: result = bigip_device_provisioning(on, text[0], text[1], text[2], &tx, &error); break;
    case NETWORK: result = bigip_device_network_baseline(on, text[0], text[1], &tx, &error); break;
    case ONBOARD: result = bigip_device_onboarding(on, text[0], token, text[1], &tx, &error); break;
    case PACKAGE:
        result = bigip_device_extension_with_digest(on, text[0], NULL, text[1], text[2], &tx, &error);
        break;
    case PACKAGE_CHANGE:
        result = bigip_device_extension_with_digest(on, text[0], text[1], text[2], text[3], &tx, &error);
        break;
    case PACKAGE_REMOVAL: result = bigip_device_extension_package(on, "uninstall", text[0], text[1], &tx, &error); break;
    case SOFTWARE:
        result = bigip_device_software_install(on, text[0], text[1], text[2], text[3], &tx, &error);
        break;
    case AS3_RETIREMENT: result = bigip_device_as3_retirement(on, text[0], text[1], text[2], &tx, &error); break;
    case FAST_RETIREMENT:
        result = bigip_device_fast_retirement(on, text[0], text[1], text[2], text[3], &tx, &error);
        break;
    }
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);

refused:
    arena_free(&texts);
    return NULL;
}

/* deviceWorkloadStatus(sync, call, device, document, placement) gives the report as JSON. */
static napi_value device_workload_status(napi_env env, napi_callback_info info) {
    ARGS(5)
    bool sync;
    wait_call *call;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, OP_WORKLOAD_STATUS, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    if ((self->document = text_arg(env, args[3], &self->texts)) == NULL ||
        (self->placement = text_arg(env, args[4], &self->texts)) == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

/* deviceBaseline(sync, call, device, read, text|token|null) gives a report of the baseline as JSON. */
static napi_value device_baseline(napi_env env, napi_callback_info info) {
    static const struct {
        const char *name;
        int op;
    } reads[] = {
        {"readiness", OP_READINESS}, {"license", OP_LICENSE}, {"firstContact", OP_FIRST_CONTACT},
        {"network", OP_NETWORK}, {"software", OP_SOFTWARE}, {"onboardingExtension", OP_DO_EXTENSION},
        {"onboardingPreview", OP_DO_PREVIEW}, {"onboardingChanges", OP_DO_CHANGES},
        {"onboardingTask", OP_DO_TASK},
    };
    ARGS(5)
    bool sync;
    wait_call *call;
    size_t kind = 0;
    if (!form_of(env, args, &sync, &call)) return NULL;
    job *self = new_job(env, 0, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    char *name = text_arg(env, args[3], &self->texts);
    if (name == NULL) goto refused;
    while (kind < sizeof reads / sizeof reads[0] && strcmp(reads[kind].name, name) != 0) ++kind;
    if (kind == sizeof reads / sizeof reads[0]) {
        napi_throw_type_error(env, NULL, "unknown read");
        goto refused;
    }
    self->op = reads[kind].op;
    if (self->op == OP_NETWORK && (self->service = text_arg(env, args[4], &self->texts)) == NULL) goto refused;
    if ((self->op == OP_DO_PREVIEW || self->op == OP_DO_CHANGES) &&
        (self->document = text_arg(env, args[4], &self->texts)) == NULL) goto refused;
    if (self->op == OP_DO_TASK && (self->id = text_arg(env, args[4], &self->texts)) == NULL) goto refused;
    if (self->op == OP_FIRST_CONTACT && !token_arg(env, args[4], &self->texts, &self->token)) goto refused;
    return run_job(env, self, sync);

refused:
    job_free(env, self);
    return NULL;
}

/* deviceRestore(device, stored) gives [handle, requestId]. */
static napi_value device_restore(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    handle *device = handle_of(env, args[0], H_DEVICE);
    char *stored = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (stored == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_restore(device->ptr, stored, &tx, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, transaction_value(env, tx)) : failed(env, error);
}

/* deviceRrdArchive(sync, call, device, origin, dataset, maxBytes, dispatch) */
static napi_value device_rrd_archive(napi_env env, napi_callback_info info) {
    ARGS(7)
    bool sync;
    wait_call *call;
    uint32_t length;
    uint64_t dataset, limit;
    if (!form_of(env, args, &sync, &call)) return NULL;
    if (napi_get_array_length(env, args[3], &length) != napi_ok || length != 5) {
        napi_throw_type_error(env, NULL, "expected the five fields of an RRD origin");
        return NULL;
    }
    if (!count_arg(env, args[4], &dataset, "expected an RRD dataset") ||
        !count_arg(env, args[5], &limit, "expected a positive RRD byte limit")) return NULL;
    if (dataset > BIGIP_RRD_CONNECTIONS || limit == 0 || limit > SIZE_MAX) {
        napi_throw_range_error(env, NULL, "unknown RRD dataset or invalid byte limit");
        return NULL;
    }
    napi_value parts[5];
    for (uint32_t i = 0; i < 5; ++i) {
        if (napi_get_element(env, args[3], i, &parts[i]) != napi_ok) return NULL;
    }
    job *self = new_job(env, OP_RRD_ARCHIVE, args[2], H_DEVICE);
    if (self == NULL) return NULL;
    self->call = wait_call_retain(call);
    self->archive_dataset = (bigip_rrd_dataset)dataset;
    self->archive_limit = (size_t)limit;
    if (!archive_origin_arg(env, parts, &self->texts, &self->archive_origin)) {
        job_free(env, self);
        return NULL;
    }
    self->archive_provider = new_callback(env, args[6], RRD_ARCHIVE, sync);
    if (self->archive_provider == NULL) {
        job_free(env, self);
        return NULL;
    }
    return run_job(env, self, sync);
}

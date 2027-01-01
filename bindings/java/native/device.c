// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

// The view of a load.

static jobject field_tree(const jni_context *c, const bigip_field *field) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, text(c, field->name));
    put(c, tree, 1, box(c, field->state));
    put(c, tree, 2, value_tree(c, &field->value));
    return keep(c, tree);
}

static jobject part_tree(const jni_context *c, const bigip_observation *observation, size_t index) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, bigip_observation_part_name(observation, index)));
    put(c, tree, 1, observation_tree(c, bigip_observation_part_at(observation, index)));
    return keep(c, tree);
}

/* Object[]{field, source} of each field that another driver than the source of the observation gave. */
static jobject sources_tree(const jni_context *c, const bigip_observation *observation) {
    if (!frame(c)) return NULL;
    const char *own = bigip_observation_source(observation);
    const size_t field_count = bigip_observation_field_count(observation);
    size_t count = 0;
    for (size_t i = 0; i < field_count; ++i) {
        const char *source = bigip_observation_field_source(observation,
                                                            bigip_observation_field_at(observation, i)->name);
        if (source != NULL && own != NULL && strcmp(source, own) != 0) count++;
    }
    jobjectArray tree = objects(c, count);
    for (size_t i = 0, j = 0; i < field_count && j < count && !failed(c); ++i) {
        const char *name = bigip_observation_field_at(observation, i)->name;
        const char *source = bigip_observation_field_source(observation, name);
        if (source == NULL || own == NULL || strcmp(source, own) == 0) continue;
        jobjectArray pair = objects(c, 2);
        put(c, pair, 0, text(c, name));
        put(c, pair, 1, text(c, source));
        put(c, tree, j++, pair);
    }
    return keep(c, tree);
}

/* Object[]{field, Object[] observations} of a field with nested blocks. */
static jobject block_tree(const jni_context *c, const bigip_observation *observation, const char *field) {
    if (!frame(c)) return NULL;
    size_t count = 0;
    while (bigip_observation_block_at(observation, field, count) != NULL) ++count;
    jobjectArray blocks = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i)
        put(c, blocks, i, observation_tree(c, bigip_observation_block_at(observation, field, i)));
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, field));
    put(c, tree, 1, blocks);
    return keep(c, tree);
}

/* Object[]{key, source, Long presence, Long revision or null, Object[] fields, Object[] parts,
 * Object[] sources, Object[] blocks}. */
jobject observation_tree(const jni_context *c, const bigip_observation *observation) {
    if (observation == NULL || !frame(c)) return NULL;
    jobjectArray tree = objects(c, 8);
    put(c, tree, 0, key_tree(c, bigip_observation_key(observation)));
    put(c, tree, 1, text(c, bigip_observation_source(observation)));
    put(c, tree, 2, box(c, bigip_observation_presence(observation)));
    uint64_t revision = 0;
    if (bigip_observation_revision(observation, &revision))
        put(c, tree, 3, box(c, (int64_t)revision));
    const size_t field_count = bigip_observation_field_count(observation);
    jobjectArray fields = objects(c, field_count);
    for (size_t i = 0; i < field_count && !failed(c); ++i) {
        put(c, fields, i, field_tree(c, bigip_observation_field_at(observation, i)));
    }
    put(c, tree, 4, fields);
    const size_t part_count = bigip_observation_part_count(observation);
    jobjectArray parts = objects(c, part_count);
    for (size_t i = 0; i < part_count && !failed(c); ++i) put(c, parts, i, part_tree(c, observation, i));
    put(c, tree, 5, parts);
    put(c, tree, 6, sources_tree(c, observation));
    size_t field = 0;
    while (bigip_observation_block_field_at(observation, field) != NULL) ++field;
    jobjectArray blocks = objects(c, field);
    for (size_t i = 0; i < field && !failed(c); ++i)
        put(c, blocks, i, block_tree(c, observation, bigip_observation_block_field_at(observation, i)));
    put(c, tree, 7, blocks);
    return keep(c, tree);
}

/* Object[]{key, field, kept source, kept field or null, source, other field}. */
static jobject difference_tree(const jni_context *c, const bigip_difference *difference) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 6);
    put(c, tree, 0, key_tree(c, difference->key));
    put(c, tree, 1, text(c, difference->field));
    put(c, tree, 2, text(c, difference->kept_source));
    if (difference->kept != NULL)
        put(c, tree, 3, field_tree(c, difference->kept));
    put(c, tree, 4, text(c, difference->source));
    if (difference->other != NULL)
        put(c, tree, 5, field_tree(c, difference->other));
    return keep(c, tree);
}

/* Object[]{authority, Object[] observations, Object[] differences, Long view, Long time or null}.
 * The load puts the pointer of the native view in the entry before the last. */
static jobject view_tree(const jni_context *c, const bigip_view *view) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 5);
    put(c, tree, 0, text(c, bigip_view_authority(view)));
    const size_t count = bigip_view_count(view);
    jobjectArray items = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, items, i, observation_tree(c, bigip_view_at(view, i)));
    put(c, tree, 1, items);
    const size_t difference_count = bigip_view_difference_count(view);
    jobjectArray differences = objects(c, difference_count);
    for (size_t i = 0; i < difference_count && !failed(c); ++i) {
        put(c, differences, i, difference_tree(c, bigip_view_difference_at(view, i)));
    }
    put(c, tree, 2, differences);
    int64_t unix_ms = 0;
    if (bigip_view_read_at(view, &unix_ms)) put(c, tree, 4, box(c, unix_ms));
    return keep(c, tree);
}

/* The tree of a view that the Java view then owns. */
static jobject give_view(JNIEnv *env, bigip_result result, bigip_view *view, bigip_error *error) {
    jobject tree = NULL;
    jni_context c;
    if (result != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else if (context_init(env, &c)) {
        tree = view_tree(&c, view);
        if (tree != NULL) put(&c, tree, 3, box(&c, (int64_t)(intptr_t)view));
        if (failed(&c)) tree = NULL;
    }
    if (tree == NULL) bigip_view_free(view);
    return tree;
}

JNIEXPORT jobjectArray NATIVE(documentView)(JNIEnv *env, jclass type, jbyteArray engine, jbyteArray document) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    const char *engine_text = arena_text(env, &a, engine);
    const char *document_text = arena_text(env, &a, document);
    if (!(*env)->ExceptionCheck(env)) {
        bigip_view *view = NULL;
        bigip_error *error = NULL;
        const bigip_result result = bigip_document_view(engine_text, NULL, document_text, NULL, &view, &error);
        tree = give_view(env, result, view, error);
    }
    arena_free(&a);
    return tree;
}

// The device.

JNIEXPORT void NATIVE(deviceFree)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    bigip_device_free(POINTER(bigip_device, device));
}

JNIEXPORT jobjectArray NATIVE(deviceKey)(JNIEnv *env, jclass type, jlong device,
                                         jobjectArray texts) {
    (void)type;
    bigip_key *key = key_of(env, device, texts);
    if (key == NULL) return NULL;
    jobjectArray parts = jni_text_array(env, 2);
    jni_set_text(env, parts, 0, bigip_key_kind(key));
    jni_set_text(env, parts, 1, bigip_key_name(key));
    bigip_key_free(key);
    return parts;
}

static jobjectArray read_view(JNIEnv *env, jlong device, jobjectArray kinds,
                              jobjectArray key_texts, jobjectArray follow,
                              jboolean whole, jboolean partial, uint64_t max_age_ms, jlong call) {
    arena a = {0};
    jobject tree = NULL;
    const jsize key_count = key_texts == NULL ? 0 : (*env)->GetArrayLength(env, key_texts);
    bigip_key **keys = arena_keep(env, &a, calloc((size_t)key_count + 1, sizeof *keys));
    for (jsize i = 0; keys != NULL && i < key_count; ++i) {
        jobjectArray texts = (*env)->GetObjectArrayElement(env, key_texts, i);
        keys[i] = key_of(env, device, texts);
        (*env)->DeleteLocalRef(env, texts);
        if (keys[i] == NULL) goto done;
    }
    size_t follow_count = 0, kind_count = 0;
    const char **paths = arena_texts(env, &a, follow, &follow_count);
    const char **kind_texts = arena_texts(env, &a, kinds, &kind_count);
    if (keys == NULL || (*env)->ExceptionCheck(env)) goto done;
    const bigip_load_options options = {
        .kinds = kind_texts,
        .kind_count = kind_count,
        .keys = (const bigip_key *const *)keys,
        .key_count = (size_t)key_count,
        .follow = paths,
        .follow_count = follow_count,
        .whole = whole == JNI_TRUE,
        .partial = partial == JNI_TRUE,
        .call = CALL(call),
    };
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    const bigip_result result = max_age_ms == 0
        ? bigip_device_load(POINTER(bigip_device, device), &options, &view, &error)
        : bigip_device_load_kept(POINTER(bigip_device, device), &options, max_age_ms, &view, &error);
    tree = give_view(env, result, view, error);
done:
    for (jsize i = 0; keys != NULL && i < key_count; ++i) bigip_key_free(keys[i]);
    arena_free(&a);
    return tree;
}

JNIEXPORT jobjectArray NATIVE(deviceLoad)(JNIEnv *env, jclass type, jlong device, jobjectArray kinds,
                                          jobjectArray keys, jobjectArray follow,
                                          jboolean whole, jboolean partial, jlong call) {
    (void)type;
    return read_view(env, device, kinds, keys, follow, whole, partial, 0, call);
}

JNIEXPORT jobjectArray NATIVE(deviceLoadKept)(JNIEnv *env, jclass type, jlong device, jobjectArray kinds,
                                              jobjectArray keys, jobjectArray follow,
                                              jboolean whole, jboolean partial, jlong age, jlong call) {
    (void)type;
    if (age < 0) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Maximum age cannot be negative");
        return NULL;
    }
    return read_view(env, device, kinds, keys, follow, whole, partial, (uint64_t)age, call);
}

/* The JSON of a read of the device, or the exception of its error. */
static jbyteArray report(JNIEnv *env, bigip_result result, char *json, bigip_error *error) {
    if (result != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray bytes = jni_text(env, json);
    bigip_text_free(json);
    return bytes;
}

JNIEXPORT jbyteArray NATIVE(deviceIdentity)(JNIEnv *env, jclass type, jlong device, jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result =
        bigip_device_identity(POINTER(const bigip_device, device), CALL(call), &json, &error);
    return report(env, result, json, error);
}

/* The UCS ABI invokes these callbacks synchronously on this JNI thread. */
typedef struct {
    JNIEnv *env;
    jobject output;
    jmethodID write;
    jmethodID flush;
} ucs_output;

static bool write_ucs_part(void *context, bigip_bytes part) {
    const ucs_output *output = context;
    JNIEnv *env = output->env;
    jbyteArray bytes = jni_bytes(env, part.data, part.length);
    if (bytes == NULL) return false;
    if (!(*env)->ExceptionCheck(env)) (*env)->CallVoidMethod(env, output->output, output->write, bytes);
    (*env)->DeleteLocalRef(env, bytes);
    return !(*env)->ExceptionCheck(env);
}

static bool flush_ucs(void *context) {
    const ucs_output *output = context;
    JNIEnv *env = output->env;
    (*env)->CallVoidMethod(env, output->output, output->flush);
    return !(*env)->ExceptionCheck(env);
}

static bigip_bytes ucs_text(const char *text) {
    return (bigip_bytes){.data = (const uint8_t *)text, .length = strlen(text)};
}

JNIEXPORT jobjectArray NATIVE(deviceDownloadEncryptedUcs)(JNIEnv *env, jclass type, jlong device,
        jobjectArray fields, jlong size, jlong max_bytes, jobject staging, jlong call) {
    (void)type;
    arena inputs = {0};
    size_t count = 0;
    const char **parts = arena_texts(env, &inputs, fields, &count);
    jobjectArray tree = NULL;
    if ((*env)->ExceptionCheck(env)) goto done;
    if (count != 5 || size < 0 || max_bytes < 0 || staging == NULL) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid encrypted UCS request");
        goto done;
    }
    for (size_t i = 0; i < count; ++i) {
        if (parts[i] == NULL) {
            jni_throw(env, "java/lang/IllegalArgumentException", "Missing encrypted UCS request field");
            goto done;
        }
    }
    jclass output_class = (*env)->GetObjectClass(env, staging);
    if (output_class == NULL) goto done;
    const jmethodID write = (*env)->GetMethodID(env, output_class, "write", "([B)V");
    if (write == NULL) goto done;
    const jmethodID flush = (*env)->GetMethodID(env, output_class, "flush", "()V");
    if (flush == NULL) goto done;
    ucs_output output = {.env = env, .output = staging, .write = write, .flush = flush};
    const bigip_ucs_writer writer = {.context = &output, .write = write_ucs_part, .flush = flush_ucs};
    const bigip_encrypted_ucs_request request = {
        .device = {.member = ucs_text(parts[0]), .version = ucs_text(parts[1]), .build = ucs_text(parts[2])},
        .name = parts[3], .sha256 = parts[4], .size = (uint64_t)size,
    };
    bigip_ucs_receipt *receipt = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_download_encrypted_ucs(POINTER(const bigip_device, device),
        &request, (uint64_t)max_bytes, &writer, CALL(call), &receipt, &error);
    bigip_ucs_receipt_info receipt_info;
    jni_context c;
    if (result != BIGIP_SUCCEEDED) {
        /* A pending staging exception takes precedence and retains its exact Java object. */
        throw_error(env, error);
    } else if (!bigip_ucs_receipt_get_info(receipt, &receipt_info)) {
        jni_throw(env, "java/lang/IllegalStateException", "Missing verified encrypted UCS receipt");
    } else if (context_init(env, &c)) {
        tree = objects(&c, 5);
        put(&c, tree, 0, jni_bytes(env, receipt_info.device.member.data, receipt_info.device.member.length));
        put(&c, tree, 1, jni_bytes(env, receipt_info.device.version.data, receipt_info.device.version.length));
        put(&c, tree, 2, jni_bytes(env, receipt_info.device.build.data, receipt_info.device.build.length));
        put(&c, tree, 3, box(&c, (int64_t)receipt_info.size));
        put(&c, tree, 4, jni_bytes(env, receipt_info.sha256.data, receipt_info.sha256.length));
    }
    bigip_ucs_receipt_free(receipt);
done:
    arena_free(&inputs);
    return tree;
}

JNIEXPORT jbyteArray NATIVE(deviceAccess)(JNIEnv *env, jclass type, jlong device, jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result =
        bigip_device_access(POINTER(const bigip_device, device), CALL(call), &json, &error);
    return report(env, result, json, error);
}

JNIEXPORT jbyteArray NATIVE(deviceOnboardingExtension)(JNIEnv *env, jclass type, jlong device,
                                                          jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_onboarding_extension(
        POINTER(const bigip_device, device), CALL(call), &json, &error);
    return report(env, result, json, error);
}

typedef bigip_result (*device_text_read)(const bigip_device *, const char *, const bigip_call *,
                                        char **, bigip_error **);

static jbyteArray read_device_text(JNIEnv *env, jlong device, jbyteArray input, jlong call,
                                 device_text_read read) {
    char *text = jni_copy_text(env, input);
    if (text == NULL) return NULL;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = read(POINTER(const bigip_device, device), text, CALL(call), &json, &error);
    free(text);
    return report(env, result, json, error);
}

JNIEXPORT jbyteArray NATIVE(deviceOnboardingPreview)(JNIEnv *env, jclass type, jlong device,
                                                      jbyteArray document, jlong call) {
    (void)type;
    return read_device_text(env, device, document, call, bigip_device_onboarding_preview);
}

JNIEXPORT jbyteArray NATIVE(deviceOnboardingChanges)(JNIEnv *env, jclass type, jlong device,
                                                      jbyteArray document, jlong call) {
    (void)type;
    return read_device_text(env, device, document, call, bigip_device_onboarding_changes);
}

JNIEXPORT jbyteArray NATIVE(deviceOnboardingTask)(JNIEnv *env, jclass type, jlong device,
                                                   jbyteArray id, jlong call) {
    (void)type;
    return read_device_text(env, device, id, call, bigip_device_onboarding_task);
}

JNIEXPORT jbyteArray NATIVE(devicePersistenceCount)(JNIEnv *env, jclass type, jlong device,
                                                    jbyteArray query, jlong call) {
    (void)type;
    return read_device_text(env, device, query, call, bigip_device_persistence_count);
}

JNIEXPORT jbyteArray NATIVE(deviceStatistics)(JNIEnv *env, jclass type, jlong device, jlong view,
                                              jbyteArray kind, jlong call) {
    (void)type;
    char *kind_text = jni_copy_text(env, kind);
    if (kind_text == NULL) return NULL;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_device_statistics(POINTER(const bigip_device, device),
        POINTER(const bigip_view, view), kind_text, CALL(call), &json, &error);
    free(kind_text);
    return report(env, result, json, error);
}

JNIEXPORT jlong NATIVE(deviceTransaction)(JNIEnv *env, jclass type, jlong device, jbyteArray request_id) {
    (void)type;
    char *id = request_id == NULL ? NULL : jni_copy_text(env, request_id);
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) &&
        bigip_device_transaction(POINTER(bigip_device, device), id, &tx, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        tx = NULL;
    }
    free(id);
    return HANDLE(tx);
}

JNIEXPORT jlong NATIVE(deviceDeclaredWorkload)(JNIEnv *env, jclass type, jlong device,
    jbyteArray document, jbyteArray owner, jbyteArray request_id
) {
    (void)type;
    char *text = jni_copy_text(env, document);
    char *name = text == NULL ? NULL : jni_copy_text(env, owner);
    char *id = name == NULL || request_id == NULL ? NULL : jni_copy_text(env, request_id);
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    if (name != NULL && (request_id == NULL || id != NULL) &&
        bigip_device_declared_workload(POINTER(bigip_device, device), text, name, id, &tx, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(id);
    free(name);
    free(text);
    return HANDLE(tx);
}

JNIEXPORT jlong NATIVE(deviceOnboarding)(JNIEnv *env, jclass type, jlong device, jbyteArray reviewed,
                                           jbyteArray secret, jbyteArray source, jbyteArray version,
                                           jbyteArray request_id) {
    (void)type;
    arena memory = {0};
    const char *text = arena_text(env, &memory, reviewed);
    const bigip_secret_token token = {
        arena_text(env, &memory, secret),
        arena_text(env, &memory, source),
        arena_text(env, &memory, version),
    };
    const char *id = arena_text(env, &memory, request_id);
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) &&
        bigip_device_onboarding(POINTER(const bigip_device, device), text, &token, id, &tx, &error)
            != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    arena_free(&memory);
    return HANDLE(tx);
}

JNIEXPORT jlong NATIVE(deviceRestore)(JNIEnv *env, jclass type, jlong device, jbyteArray stored) {
    (void)type;
    char *text = jni_copy_text(env, stored);
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    if (text != NULL && bigip_device_restore(POINTER(bigip_device, device), text, &tx, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        tx = NULL;
    }
    free(text);
    return HANDLE(tx);
}

JNIEXPORT void NATIVE(viewFree)(JNIEnv *env, jclass type, jlong view) {
    (void)env;
    (void)type;
    bigip_view_free(POINTER(bigip_view, view));
}

// Ownership.

/* Makes the keys of a call. Returns NULL if Java has an exception; the keys that it made are freed. */
static bigip_key **keys_new(JNIEnv *env, arena *a, jlong device, jobjectArray key_texts,
                            size_t *count) {
    *count = 0;
    const jsize key_count = key_texts == NULL ? 0 : (*env)->GetArrayLength(env, key_texts);
    bigip_key **keys = arena_keep(env, a, calloc((size_t)key_count + 1, sizeof *keys));
    for (jsize i = 0; keys != NULL && i < key_count; ++i) {
        jobjectArray texts = (*env)->GetObjectArrayElement(env, key_texts, i);
        keys[i] = key_of(env, device, texts);
        (*env)->DeleteLocalRef(env, texts);
        if (keys[i] == NULL) {
            for (jsize j = 0; j < i; ++j) bigip_key_free(keys[j]);
            return NULL;
        }
    }
    *count = (size_t)key_count;
    return keys;
}

static void keys_free(bigip_key **keys, size_t count) {
    for (size_t i = 0; keys != NULL && i < count; ++i) bigip_key_free(keys[i]);
}

/* Object[]{key, authority, owner, Object[] managed, Long revision or null, digest, actor, approval,
 * Long at}, or NULL for no claim. */
static jobject claim_tree(const jni_context *c, const bigip_claim *claim) {
    if (claim == NULL || !frame(c)) return NULL;
    jobjectArray tree = objects(c, 9);
    put(c, tree, 0, key_tree(c, bigip_claim_key(claim)));
    put(c, tree, 1, text(c, bigip_claim_authority(claim)));
    put(c, tree, 2, text(c, bigip_claim_owner(claim)));
    const size_t managed_count = bigip_claim_managed_count(claim);
    jobjectArray managed = objects(c, managed_count);
    for (size_t i = 0; i < managed_count && !failed(c); ++i) {
        put(c, managed, i, text(c, bigip_claim_managed_at(claim, i)));
    }
    put(c, tree, 3, managed);
    uint64_t revision = 0;
    if (bigip_claim_revision(claim, &revision))
        put(c, tree, 4, box(c, (int64_t)revision));
    put(c, tree, 5, text(c, bigip_claim_digest(claim)));
    put(c, tree, 6, text(c, bigip_claim_actor(claim)));
    put(c, tree, 7, text(c, bigip_claim_approval(claim)));
    put(c, tree, 8, box(c, (int64_t)bigip_claim_at(claim)));
    return keep(c, tree);
}

/* Object[] with one claim tree, or null, for each key. */
static jobject claims_tree(const jni_context *c, const bigip_claims *claims) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_claims_count(claims);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, tree, i, claim_tree(c, bigip_claims_at(claims, i)));
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(deviceAdopt)(JNIEnv *env, jclass type, jlong device,
                                           jobjectArray key_texts, jbyteArray owner,
                                           jobjectArray managed, jbyteArray actor,
                                           jbyteArray approval, jlong view, jlong call) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_texts, &key_count);
    size_t managed_count = 0;
    const char **fields = arena_texts(env, &a, managed, &managed_count);
    const bigip_adoption adoption = {
        .owner = arena_text(env, &a, owner),
        .managed = fields,
        .managed_count = managed_count,
        .actor = arena_text(env, &a, actor),
        .approval = arena_text(env, &a, approval),
        .expected = POINTER(const bigip_view, view),
        .call = CALL(call),
    };
    if (keys != NULL && !(*env)->ExceptionCheck(env)) {
        bigip_claims *claims = NULL;
        jni_context c;
        bigip_error *error = NULL;
        if (bigip_device_adopt(POINTER(bigip_device, device), (const bigip_key *const *)keys, key_count, &adoption,
                               &claims, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = claims_tree(&c, claims);
        }
        bigip_claims_free(claims);
    }
    keys_free(keys, key_count);
    arena_free(&a);
    return tree;
}

JNIEXPORT jobjectArray NATIVE(deviceClaims)(JNIEnv *env, jclass type, jlong device,
                                            jobjectArray key_texts) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_texts, &key_count);
    if (keys != NULL && !(*env)->ExceptionCheck(env)) {
        bigip_claims *claims = NULL;
        jni_context c;
        bigip_error *error = NULL;
        if (bigip_device_claims(POINTER(bigip_device, device), (const bigip_key *const *)keys, key_count, &claims,
                                &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = claims_tree(&c, claims);
        }
        bigip_claims_free(claims);
    }
    keys_free(keys, key_count);
    arena_free(&a);
    return tree;
}

JNIEXPORT jobjectArray NATIVE(deviceRelinquish)(JNIEnv *env, jclass type, jlong device,
                                                jobjectArray key_texts, jbyteArray owner,
                                                jbyteArray actor, jbyteArray approval) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_texts, &key_count);
    const bigip_adoption adoption = {
        .owner = arena_text(env, &a, owner),
        .actor = arena_text(env, &a, actor),
        .approval = arena_text(env, &a, approval),
    };
    if (keys != NULL && !(*env)->ExceptionCheck(env)) {
        bigip_claims *claims = NULL;
        jni_context c;
        bigip_error *error = NULL;
        if (bigip_device_relinquish(POINTER(bigip_device, device), (const bigip_key *const *)keys, key_count,
                                    &adoption, &claims, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = claims_tree(&c, claims);
        }
        bigip_claims_free(claims);
    }
    keys_free(keys, key_count);
    arena_free(&a);
    return tree;
}

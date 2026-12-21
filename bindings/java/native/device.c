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

static jobject observation_tree(const jni_context *c, const bigip_observation *observation);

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

/* Object[]{kind, name, source, Long presence, Long revision or null, Object[] fields, Object[] parts,
 * Object[] sources}. */
static jobject observation_tree(const jni_context *c, const bigip_observation *observation) {
    if (observation == NULL || !frame(c)) return NULL;
    const bigip_key *key = bigip_observation_key(observation);
    jobjectArray tree = objects(c, 8);
    put(c, tree, 0, text(c, bigip_key_kind(key)));
    put(c, tree, 1, text(c, bigip_key_name(key)));
    put(c, tree, 2, text(c, bigip_observation_source(observation)));
    put(c, tree, 3, box(c, bigip_observation_presence(observation)));
    uint64_t revision = 0;
    if (bigip_observation_revision(observation, &revision)) put(c, tree, 4, box(c, (int64_t)revision));
    const size_t field_count = bigip_observation_field_count(observation);
    jobjectArray fields = objects(c, field_count);
    for (size_t i = 0; i < field_count && !failed(c); ++i) {
        put(c, fields, i, field_tree(c, bigip_observation_field_at(observation, i)));
    }
    put(c, tree, 5, fields);
    const size_t part_count = bigip_observation_part_count(observation);
    jobjectArray parts = objects(c, part_count);
    for (size_t i = 0; i < part_count && !failed(c); ++i) put(c, parts, i, part_tree(c, observation, i));
    put(c, tree, 6, parts);
    put(c, tree, 7, sources_tree(c, observation));
    return keep(c, tree);
}

/* Object[]{kind, name, field, kept source, kept field or null, source, other field}. */
static jobject difference_tree(const jni_context *c, const bigip_difference *difference) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 7);
    put(c, tree, 0, text(c, bigip_key_kind(difference->key)));
    put(c, tree, 1, text(c, bigip_key_name(difference->key)));
    put(c, tree, 2, text(c, difference->field));
    put(c, tree, 3, text(c, difference->kept_source));
    if (difference->kept != NULL) put(c, tree, 4, field_tree(c, difference->kept));
    put(c, tree, 5, text(c, difference->source));
    if (difference->other != NULL) put(c, tree, 6, field_tree(c, difference->other));
    return keep(c, tree);
}

/* Object[]{authority, Object[] observations, Object[] differences, Long view}. The load puts the
 * pointer of the native view in the last entry. */
static jobject view_tree(const jni_context *c, const bigip_view *view) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 4);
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
    return keep(c, tree);
}

// The device.

JNIEXPORT void NATIVE(deviceFree)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    bigip_device_free(POINTER(bigip_device, device));
}

JNIEXPORT jobjectArray NATIVE(deviceKey)(JNIEnv *env, jclass type, jlong device, jbyteArray kind, jbyteArray path) {
    (void)type;
    bigip_key *key = key_of(env, device, kind, path);
    if (key == NULL) return NULL;
    jobjectArray parts = jni_text_array(env, 2);
    jni_set_text(env, parts, 0, bigip_key_kind(key));
    jni_set_text(env, parts, 1, bigip_key_name(key));
    bigip_key_free(key);
    return parts;
}

JNIEXPORT jobjectArray NATIVE(deviceLoad)(JNIEnv *env, jclass type, jlong device, jbyteArray kind,
                                         jobjectArray key_kinds, jobjectArray key_names, jobjectArray follow,
                                         jboolean whole, jlong call) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    const jsize key_count = key_kinds == NULL ? 0 : (*env)->GetArrayLength(env, key_kinds);
    bigip_key **keys = arena_keep(env, &a, calloc((size_t)key_count + 1, sizeof *keys));
    for (jsize i = 0; keys != NULL && i < key_count; ++i) {
        jbyteArray key_kind = (*env)->GetObjectArrayElement(env, key_kinds, i);
        jbyteArray key_name = (*env)->GetObjectArrayElement(env, key_names, i);
        keys[i] = key_of(env, device, key_kind, key_name);
        (*env)->DeleteLocalRef(env, key_kind);
        (*env)->DeleteLocalRef(env, key_name);
        if (keys[i] == NULL) goto done;
    }
    size_t follow_count = 0;
    const char **paths = arena_texts(env, &a, follow, &follow_count);
    const char *kind_text = arena_text(env, &a, kind);
    if (keys == NULL || (*env)->ExceptionCheck(env)) goto done;
    const bigip_load_options options = {
        .kind = kind_text,
        .keys = (const bigip_key *const *)keys,
        .key_count = (size_t)key_count,
        .follow = paths,
        .follow_count = follow_count,
        .whole = whole == JNI_TRUE,
        .call = CALL(call),
    };
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    jni_context c;
    if (bigip_device_load(POINTER(bigip_device, device), &options, &view, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else if (context_init(env, &c)) {
        tree = view_tree(&c, view);
        /* The Java view owns the native view for later operations against it. */
        if (tree != NULL) put(&c, tree, 3, box(&c, (int64_t)(intptr_t)view));
        if (failed(&c)) tree = NULL;
    }
    if (tree == NULL) bigip_view_free(view);
done:
    for (jsize i = 0; keys != NULL && i < key_count; ++i) bigip_key_free(keys[i]);
    arena_free(&a);
    return tree;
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
    if (result != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray bytes = jni_text(env, json);
    bigip_text_free(json);
    return bytes;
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
static bigip_key **keys_new(JNIEnv *env, arena *a, jlong device, jobjectArray kinds, jobjectArray names,
                            size_t *count) {
    *count = 0;
    const jsize key_count = kinds == NULL ? 0 : (*env)->GetArrayLength(env, kinds);
    bigip_key **keys = arena_keep(env, a, calloc((size_t)key_count + 1, sizeof *keys));
    for (jsize i = 0; keys != NULL && i < key_count; ++i) {
        jbyteArray kind = (*env)->GetObjectArrayElement(env, kinds, i);
        jbyteArray name = (*env)->GetObjectArrayElement(env, names, i);
        keys[i] = key_of(env, device, kind, name);
        (*env)->DeleteLocalRef(env, kind);
        (*env)->DeleteLocalRef(env, name);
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

/* Object[]{kind, name, authority, owner, Object[] managed, Long revision or null, digest, actor, approval,
 * Long at}, or NULL for no claim. */
static jobject claim_tree(const jni_context *c, const bigip_claim *claim) {
    if (claim == NULL || !frame(c)) return NULL;
    const bigip_key *key = bigip_claim_key(claim);
    jobjectArray tree = objects(c, 10);
    put(c, tree, 0, text(c, bigip_key_kind(key)));
    put(c, tree, 1, text(c, bigip_key_name(key)));
    put(c, tree, 2, text(c, bigip_claim_authority(claim)));
    put(c, tree, 3, text(c, bigip_claim_owner(claim)));
    const size_t managed_count = bigip_claim_managed_count(claim);
    jobjectArray managed = objects(c, managed_count);
    for (size_t i = 0; i < managed_count && !failed(c); ++i) {
        put(c, managed, i, text(c, bigip_claim_managed_at(claim, i)));
    }
    put(c, tree, 4, managed);
    uint64_t revision = 0;
    if (bigip_claim_revision(claim, &revision)) put(c, tree, 5, box(c, (int64_t)revision));
    put(c, tree, 6, text(c, bigip_claim_digest(claim)));
    put(c, tree, 7, text(c, bigip_claim_actor(claim)));
    put(c, tree, 8, text(c, bigip_claim_approval(claim)));
    put(c, tree, 9, box(c, (int64_t)bigip_claim_at(claim)));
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

JNIEXPORT jobjectArray NATIVE(deviceAdopt)(JNIEnv *env, jclass type, jlong device, jobjectArray key_kinds,
                                          jobjectArray key_names, jbyteArray owner, jobjectArray managed,
                                          jbyteArray actor, jbyteArray approval, jlong view, jlong call) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_kinds, key_names, &key_count);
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

JNIEXPORT jobjectArray NATIVE(deviceClaims)(JNIEnv *env, jclass type, jlong device, jobjectArray key_kinds,
                                           jobjectArray key_names) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_kinds, key_names, &key_count);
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

JNIEXPORT jobjectArray NATIVE(deviceRelinquish)(JNIEnv *env, jclass type, jlong device, jobjectArray key_kinds,
                                               jobjectArray key_names, jbyteArray owner, jbyteArray actor,
                                               jbyteArray approval) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_kinds, key_names, &key_count);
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

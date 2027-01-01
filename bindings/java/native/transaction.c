// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

// The transaction.

/* Reads a value: null, Long, Boolean, byte[] for text, or Object[] for a list. Returns false on an exception. */
static bool read_value(const jni_context *c, arena *a, jobject value, bigip_data *out) {
    JNIEnv *env = c->env;
    memset(out, 0, sizeof *out);
    if (value == NULL) return true;
    if ((*env)->IsInstanceOf(env, value, c->longs)) {
        out->type = BIGIP_DATA_INTEGER;
        out->integer = (*env)->CallLongMethod(env, value, c->long_value);
    } else if ((*env)->IsInstanceOf(env, value, c->booleans)) {
        out->type = BIGIP_DATA_FLAG;
        out->flag = (*env)->CallBooleanMethod(env, value, c->boolean_value) == JNI_TRUE;
    } else if ((*env)->IsInstanceOf(env, value, c->bytes)) {
        out->type = BIGIP_DATA_TEXT;
        out->text = arena_text(env, a, (jbyteArray)value);
    } else if ((*env)->IsInstanceOf(env, value, c->objects)) {
        const jsize count = (*env)->GetArrayLength(env, (jobjectArray)value);
        bigip_data *items = arena_keep(env, a, calloc((size_t)count + 1, sizeof *items));
        for (jsize i = 0; items != NULL && i < count; ++i) {
            jobject item = (*env)->GetObjectArrayElement(env, (jobjectArray)value, i);
            const bool read = read_value(c, a, item, &items[i]);
            if (item != NULL) (*env)->DeleteLocalRef(env, item);
            if (!read) return false;
        }
        out->type = BIGIP_DATA_LIST;
        out->items = items;
        out->count = (size_t)count;
    } else {
        jni_throw(env, "java/lang/IllegalArgumentException", "Unknown BIG-IP value");
    }
    return !failed(c);
}

static jobject change_tree(const jni_context *c, const bigip_change *change) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 6);
    put(c, tree, 0, key_tree(c, change->key));
    jobjectArray path = objects(c, change->path_count);
    for (size_t i = 0; i < change->path_count && !failed(c); ++i) put(c, path, i, text(c, change->path[i]));
    put(c, tree, 1, path);
    put(c, tree, 2, text(c, change->classification));
    put(c, tree, 3, value_tree(c, &change->before));
    put(c, tree, 4, text(c, change->operation));
    put(c, tree, 5, value_tree(c, &change->value));
    return keep(c, tree);
}

/* Object[]{driver, Object[] keys}. */
static jobject group_tree(const jni_context *c, const bigip_preview *preview, size_t index) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, bigip_preview_group_driver(preview, index)));
    const size_t key_count = bigip_preview_group_key_count(preview, index);
    jobjectArray keys = objects(c, key_count);
    for (size_t i = 0; i < key_count && !failed(c); ++i) {
        put(c, keys, i, key_tree(c, bigip_preview_group_key_at(preview, index, i)));
    }
    put(c, tree, 1, keys);
    return keep(c, tree);
}

/* Object[]{digest, Long ready, json, Object[] changes, Object[] blockers, Object[] irreversible,
 * Object[] in_place, Object[] groups, Object[] warnings}. */
static jobject preview_tree(const jni_context *c, const bigip_preview *preview) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 9);
    put(c, tree, 0, text(c, bigip_preview_digest(preview)));
    put(c, tree, 1, box(c, bigip_preview_ready(preview) ? 1 : 0));
    put(c, tree, 2, text(c, bigip_preview_json(preview)));
    const size_t change_count = bigip_preview_change_count(preview);
    jobjectArray changes = objects(c, change_count);
    for (size_t i = 0; i < change_count && !failed(c); ++i) {
        put(c, changes, i, change_tree(c, bigip_preview_change_at(preview, i)));
    }
    put(c, tree, 3, changes);
    const size_t blocker_count = bigip_preview_blocker_count(preview);
    jobjectArray blockers = objects(c, blocker_count);
    for (size_t i = 0; i < blocker_count && !failed(c); ++i) {
        put(c, blockers, i, error_tree(c, bigip_preview_blocker_at(preview, i)));
    }
    put(c, tree, 4, blockers);
    const size_t irreversible_count = bigip_preview_irreversible_count(preview);
    jobjectArray irreversible = objects(c, irreversible_count);
    for (size_t i = 0; i < irreversible_count && !failed(c); ++i) {
        put(c, irreversible, i, error_tree(c, bigip_preview_irreversible_at(preview, i)));
    }
    put(c, tree, 5, irreversible);
    const size_t in_place_count = bigip_preview_in_place_count(preview);
    jobjectArray in_place = objects(c, in_place_count);
    for (size_t i = 0; i < in_place_count && !failed(c); ++i) {
        put(c, in_place, i, error_tree(c, bigip_preview_in_place_at(preview, i)));
    }
    put(c, tree, 6, in_place);
    const size_t group_count = bigip_preview_group_count(preview);
    jobjectArray groups = objects(c, group_count);
    for (size_t i = 0; i < group_count && !failed(c); ++i) put(c, groups, i, group_tree(c, preview, i));
    put(c, tree, 7, groups);
    const size_t warning_count = bigip_preview_warning_count(preview);
    jobjectArray warnings = objects(c, warning_count);
    for (size_t i = 0; i < warning_count && !failed(c); ++i) {
        put(c, warnings, i, error_tree(c, bigip_preview_warning_at(preview, i)));
    }
    put(c, tree, 8, warnings);
    return keep(c, tree);
}

JNIEXPORT void NATIVE(transactionFree)(JNIEnv *env, jclass type, jlong tx) {
    (void)env;
    (void)type;
    bigip_transaction_free(POINTER(bigip_transaction, tx));
}

JNIEXPORT jbyteArray NATIVE(transactionRequestId)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    return jni_text(env, bigip_transaction_request_id(POINTER(bigip_transaction, tx)));
}

JNIEXPORT void NATIVE(transactionSetOwner)(JNIEnv *env, jclass type, jlong tx, jbyteArray owner) {
    (void)type;
    char *text = jni_copy_text(env, owner);
    bigip_error *error = NULL;
    if (text != NULL &&
        bigip_transaction_set_owner(POINTER(bigip_transaction, tx), text, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(text);
}

/* The parts of one edit: the key, the path, and the memory of the call. */
typedef struct {
    arena memory;
    bigip_key *key;
    const char **path;
    size_t path_count;
} edit_parts;

/* Returns false if Java has an exception. */
static bool edit_start(JNIEnv *env, edit_parts *edit, jlong device, jobjectArray key,
                       jobjectArray path) {
    memset(edit, 0, sizeof *edit);
    edit->key = key_of(env, device, key);
    if (edit->key != NULL) edit->path = arena_texts(env, &edit->memory, path, &edit->path_count);
    return !(*env)->ExceptionCheck(env);
}

static void edit_end(JNIEnv *env, edit_parts *edit, bigip_result result, bigip_error *error) {
    if (result != BIGIP_SUCCEEDED) throw_error(env, error);
    bigip_key_free(edit->key);
    arena_free(&edit->memory);
}

JNIEXPORT void NATIVE(transactionSet)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                      jobjectArray key, jobjectArray path, jobject value) {
    (void)type;
    edit_parts edit;
    jni_context c;
    bigip_data data;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, key, path) && context_init(env, &c) &&
        read_value(&c, &edit.memory, value, &data)) {
        result = bigip_transaction_set(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count, &data,
                                       &error);
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void NATIVE(transactionClear)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                        jobjectArray key, jobjectArray path) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, key, path)) {
        result = bigip_transaction_clear(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count,
                                         &error);
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void NATIVE(transactionPending)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                          jobjectArray key, jobjectArray path, jbyteArray source) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, key, path)) {
        const char *from = arena_text(env, &edit.memory, source);
        if (from != NULL) {
            result = bigip_transaction_pending(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count,
                                               from, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

/* Reads the fields of an add or a converge. Returns NULL if Java has an exception. */
static bigip_field_value *read_fields(const jni_context *c, arena *a, jobjectArray names, jobjectArray values,
                                      jobjectArray pending, size_t *count) {
    JNIEnv *env = c->env;
    size_t name_count = 0, pending_count = 0;
    const char **texts = arena_texts(env, a, names, &name_count);
    const char **sources = arena_texts(env, a, pending, &pending_count);
    *count = name_count;
    if (failed(c) || pending_count != name_count) return NULL;
    bigip_field_value *fields = arena_keep(env, a, calloc(name_count + 1, sizeof *fields));
    for (size_t i = 0; fields != NULL && i < name_count; ++i) {
        fields[i].name = texts[i];
        fields[i].pending = sources[i];
        jobject value = (*env)->GetObjectArrayElement(env, values, (jsize)i);
        const bool read = read_value(c, a, value, &fields[i].value);
        if (value != NULL) (*env)->DeleteLocalRef(env, value);
        if (!read) return NULL;
    }
    return fields;
}

JNIEXPORT void NATIVE(transactionAdd)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                      jobjectArray key, jobjectArray names, jobjectArray values,
                                      jobjectArray pending) {
    (void)type;
    edit_parts edit;
    jni_context c;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    size_t count = 0;
    if (edit_start(env, &edit, device, key, NULL) && context_init(env, &c)) {
        const bigip_field_value *fields = read_fields(&c, &edit.memory, names, values, pending, &count);
        if (fields != NULL) {
            result = bigip_transaction_add(POINTER(bigip_transaction, tx), edit.key, fields, count, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void NATIVE(transactionDelete)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                         jobjectArray key) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, key, NULL)) {
        result = bigip_transaction_delete(POINTER(bigip_transaction, tx), edit.key, &error);
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void NATIVE(transactionActivation)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                             jobjectArray key, jbyteArray mode) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, key, NULL)) {
        const char *text = arena_text(env, &edit.memory, mode);
        if (text != NULL) {
            result = bigip_transaction_activation(POINTER(bigip_transaction, tx), edit.key, text, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void NATIVE(transactionFollowCopies)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_follow_copies(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
}

JNIEXPORT void NATIVE(transactionConverge)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                           jobjectArray key, jobjectArray names,
                                           jobjectArray values, jobjectArray pending,
                                           jobjectArray managed) {
    (void)type;
    edit_parts edit;
    jni_context c;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    size_t count = 0, managed_count = 0;
    if (edit_start(env, &edit, device, key, NULL) && context_init(env, &c)) {
        const bigip_field_value *fields = read_fields(&c, &edit.memory, names, values, pending, &count);
        const char **managed_fields = arena_texts(env, &edit.memory, managed, &managed_count);
        if (fields != NULL && !failed(&c)) {
            result = bigip_transaction_converge(POINTER(bigip_transaction, tx), edit.key, fields, count,
                                                managed_fields, managed_count, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void NATIVE(transactionSecret)(JNIEnv *env, jclass type, jlong tx, jlong device,
                                         jobjectArray key, jobjectArray path, jbyteArray secret,
                                         jbyteArray source, jbyteArray version) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, key, path)) {
        const bigip_secret_token token = {
            arena_text(env, &edit.memory, secret),
            arena_text(env, &edit.memory, source),
            arena_text(env, &edit.memory, version),
        };
        if (!(*env)->ExceptionCheck(env)) {
            result = bigip_transaction_secret(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count,
                                              &token, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT jbyteArray NATIVE(transactionStored)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    char *stored = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_stored(POINTER(bigip_transaction, tx), &stored, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray text = jni_text(env, stored);
    bigip_text_free(stored);
    return text;
}

JNIEXPORT void NATIVE(transactionLoad)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_load(POINTER(bigip_transaction, tx), CALL(call), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void NATIVE(transactionCompare)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_compare(POINTER(bigip_transaction, tx), CALL(call), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jobjectArray NATIVE(transactionPreview)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_preview *preview = NULL;
    TREE_OR_THROW(bigip_transaction_preview(POINTER(bigip_transaction, tx), &preview, &error), preview_tree,
                  preview, bigip_preview_free);
}

static jobject errors_tree(const jni_context *c, const bigip_errors *errors) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_errors_count(errors);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, tree, i, error_tree(c, bigip_errors_at(errors, i)));
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(transactionCheck)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_errors *errors = NULL;
    TREE_OR_THROW(bigip_transaction_check(POINTER(bigip_transaction, tx), &errors, &error), errors_tree, errors,
                  bigip_errors_free);
}

JNIEXPORT void NATIVE(transactionAcceptIrreversible)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_accept_irreversible(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void NATIVE(transactionAcceptOrdered)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_accept_ordered(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void NATIVE(transactionForbidIrreversible)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_forbid_irreversible(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jobjectArray NATIVE(transactionQualify)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_preview *preview = NULL;
    TREE_OR_THROW(bigip_transaction_qualify(POINTER(bigip_transaction, tx), CALL(call), &preview, &error),
                  preview_tree, preview, bigip_preview_free);
}

JNIEXPORT jlong NATIVE(transactionSubmit)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_run *run = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_submit(POINTER(bigip_transaction, tx), CALL(call), &run, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(run);
}

JNIEXPORT jlong NATIVE(transactionCommit)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_commit(POINTER(bigip_transaction, tx), CALL(call), &outcome, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(outcome);
}

JNIEXPORT jlong NATIVE(transactionPrepare)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_prepared *prepared = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_prepare(POINTER(bigip_transaction, tx), CALL(call), &prepared, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(prepared);
}

JNIEXPORT void NATIVE(transactionSetHoldLimit)(JNIEnv *env, jclass type, jlong tx, jlong seconds) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_set_hold_limit(POINTER(bigip_transaction, tx), (uint64_t)seconds, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jlong NATIVE(transactionRun)(JNIEnv *env, jclass type, jlong tx) {
    (void)env;
    (void)type;
    bigip_run *run = NULL;
    return bigip_transaction_run(POINTER(bigip_transaction, tx), &run) ? HANDLE(run) : 0;
}

// The prepared transaction.

JNIEXPORT void NATIVE(preparedFree)(JNIEnv *env, jclass type, jlong prepared) {
    (void)env;
    (void)type;
    bigip_prepared_free(POINTER(bigip_prepared, prepared));
}

JNIEXPORT jlong NATIVE(preparedRun)(JNIEnv *env, jclass type, jlong prepared) {
    (void)type;
    bigip_run *run = NULL;
    if (!bigip_prepared_run(POINTER(bigip_prepared, prepared), &run)) {
        jni_throw(env, "java/lang/IllegalStateException", "The prepared transaction has no run");
        return 0;
    }
    return HANDLE(run);
}

JNIEXPORT jobjectArray NATIVE(preparedPreview)(JNIEnv *env, jclass type, jlong prepared) {
    (void)type;
    bigip_preview *preview = NULL;
    if (!bigip_prepared_preview(POINTER(bigip_prepared, prepared), &preview)) {
        jni_throw(env, "java/lang/IllegalStateException", "The prepared transaction has no preview");
        return NULL;
    }
    jni_context c;
    jobject tree = context_init(env, &c) ? preview_tree(&c, preview) : NULL;
    bigip_preview_free(preview);
    return tree;
}

JNIEXPORT jlong NATIVE(preparedCommit)(JNIEnv *env, jclass type, jlong prepared, jlong call) {
    (void)type;
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    if (bigip_prepared_commit(POINTER(bigip_prepared, prepared), CALL(call), &outcome, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(outcome);
}

JNIEXPORT jobjectArray NATIVE(preparedStop)(JNIEnv *env, jclass type, jlong prepared, jlong call) {
    (void)type;
    bigip_run_status *status = NULL;
    TREE_OR_THROW(bigip_prepared_stop(POINTER(bigip_prepared, prepared), CALL(call), &status, &error),
                  status_tree, status, bigip_run_status_free);
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

static const char **row_texts(JNIEnv *env, arena *inputs, jobjectArray row, size_t width) {
    size_t count = 0;
    const char **fields = arena_texts(env, inputs, row, &count);
    if (count != width && !(*env)->ExceptionCheck(env))
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid TLS evidence record width");
    return (*env)->ExceptionCheck(env) ? NULL : fields;
}

static uint32_t selector(const char *kind) {
    if (kind == NULL) return 0;
    if (strcmp(kind, "sni") == 0) return BIGIP_TLS_SELECTOR_SNI;
    if (strcmp(kind, "default") == 0) return BIGIP_TLS_SELECTOR_DEFAULT_PROFILE;
    if (strcmp(kind, "irule") == 0) return BIGIP_TLS_SELECTOR_IRULE;
    if (strcmp(kind, "policy") == 0) return BIGIP_TLS_SELECTOR_LTM_POLICY;
    return 0;
}

static bigip_tls_serving_path serving_path(const char **fields) {
    return (bigip_tls_serving_path) {
        .member = fields[0], .listener = fields[1], .selector = selector(fields[2]),
        .selector_object = fields[3], .server_name = fields[4],
    };
}

static const bigip_tls_rollout_leaf *leaf(JNIEnv *env, arena *inputs, const char *serial, const char *sha256) {
    if (serial == NULL && sha256 == NULL) return NULL;
    bigip_tls_rollout_leaf *value = arena_keep(env, inputs, malloc(sizeof *value));
    if (value != NULL) *value = (bigip_tls_rollout_leaf){serial, sha256};
    return value;
}

static bool flag(const char *field) {
    return field != NULL && strcmp(field, "1") == 0;
}

static void required_row(JNIEnv *env, arena *inputs, const char **fields, uint64_t time, void *target) {
    (void)env;
    (void)inputs;
    (void)time;
    *(bigip_tls_required_selection *)target = (bigip_tls_required_selection) {
        .path = serving_path(fields), .selector_digest = fields[5],
        .verification_name = fields[6], .trust_revision = fields[7],
    };
}

static void configured_row(JNIEnv *env, arena *inputs, const char **fields, uint64_t time, void *target) {
    *(bigip_tls_configured_selection *)target = (bigip_tls_configured_selection) {
        .path = serving_path(fields), .observed_at = time, .selector_digest = fields[5],
        .leaf = leaf(env, inputs, fields[6], fields[7]),
    };
}

static void handshake_row(JNIEnv *env, arena *inputs, const char **fields, uint64_t time, void *target) {
    *(bigip_tls_handshake_proof *)target = (bigip_tls_handshake_proof) {
        .path = serving_path(fields), .generation = fields[5], .scope_revision = fields[6], .serving_member = fields[7],
        .observed_at = time, .leaf = leaf(env, inputs, fields[8], fields[9]), .selector_digest = fields[10],
        .trust_revision = fields[11], .verified_name = fields[12], .fresh_handshake = flag(fields[13]),
        .chain_verified = flag(fields[14]),
    };
}

typedef void (*row_decoder)(JNIEnv *, arena *, const char **, uint64_t, void *);

/* Java stores unsigned time in the bits of a long and supplies one time per observed row. */
static void *read_rows(JNIEnv *env, arena *inputs, jobjectArray rows, jlongArray times, bool timed,
                       size_t width, size_t field_count, row_decoder decode, size_t *count) {
    if ((*env)->ExceptionCheck(env)) return NULL;
    if (rows == NULL || (timed && times == NULL)) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Missing TLS evidence rows or times");
        return NULL;
    }
    const jsize length = (*env)->GetArrayLength(env, rows);
    if (timed && (*env)->GetArrayLength(env, times) != length) {
        jni_throw(env, "java/lang/IllegalArgumentException", "TLS evidence rows and times must have the same count");
        return NULL;
    }
    *count = (size_t)length;
    unsigned char *records = arena_keep(env, inputs, calloc(length == 0 ? 1 : (size_t)length, width));
    if (records == NULL) return NULL;
    const jlong *seconds = NULL;
    if (timed && length != 0) {
        jlong *copy = arena_keep(env, inputs, calloc((size_t)length, sizeof *copy));
        if (copy == NULL) return NULL;
        (*env)->GetLongArrayRegion(env, times, 0, length, copy);
        if ((*env)->ExceptionCheck(env)) return NULL;
        seconds = copy;
    }
    for (jsize i = 0; i < length; ++i) {
        jobjectArray row = (*env)->GetObjectArrayElement(env, rows, i);
        const char **fields = row_texts(env, inputs, row, field_count);
        if (row != NULL) (*env)->DeleteLocalRef(env, row);
        if (fields == NULL) return NULL;
        decode(env, inputs, fields, seconds == NULL ? 0 : (uint64_t)seconds[i], records + (size_t)i * width);
        if ((*env)->ExceptionCheck(env)) return NULL;
    }
    return records;
}

static jobject selection_tree(const jni_context *c, const bigip_tls_selection_verification *row) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 6);
    put(c, tree, 0, text(c, row->path.member));
    put(c, tree, 1, text(c, row->path.listener));
    put(c, tree, 2, box(c, row->path.selector));
    put(c, tree, 3, text(c, row->path.selector_object));
    put(c, tree, 4, text(c, row->path.server_name));
    put(c, tree, 5, box(c, row->status));
    return keep(c, tree);
}

static jobjectArray rollout_tree(const jni_context *c, const bigip_tls_rollout_report *report) {
    if (!frame(c)) return NULL;
    bigip_tls_rollout_summary summary;
    if (!bigip_tls_rollout_get_summary(report, &summary)) {
        jni_throw(c->env, "java/lang/IllegalStateException", "Missing TLS rollout report");
        return keep(c, NULL);
    }

    jobjectArray tree = objects(c, 7);
    int64_t time_bits;
    memcpy(&time_bits, &summary.evaluated_at, sizeof time_bits);
    put(c, tree, 0, text(c, summary.generation));
    put(c, tree, 1, text(c, summary.reviewed_scope_revision));
    put(c, tree, 2, text(c, summary.observed_scope_revision));
    put(c, tree, 3, box(c, time_bits));
    put(c, tree, 4, box(c, summary.complete ? 1 : 0));
    const size_t hold_count = bigip_tls_rollout_hold_count(report);
    jobjectArray holds = objects(c, hold_count);
    for (size_t i = 0; i < hold_count && !failed(c); ++i)
        put(c, holds, i, box(c, bigip_tls_rollout_hold_at(report, i)));
    put(c, tree, 5, holds);
    const size_t count = bigip_tls_rollout_selection_count(report);
    jobjectArray selections = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) {
        bigip_tls_selection_verification row;
        if (!bigip_tls_rollout_selection_at(report, i, &row)) {
            jni_throw(c->env, "java/lang/IllegalStateException", "Missing TLS rollout selection");
            break;
        }
        put(c, selections, i, selection_tree(c, &row));
    }
    put(c, tree, 6, selections);
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(verifyTlsRollout)(JNIEnv *env, jclass type, jobjectArray header,
        jlong not_before, jlong expires, jlong max_age, jobjectArray required, jbyteArray scope, jboolean complete,
        jobjectArray configured, jlongArray configured_times, jobjectArray proofs, jlongArray proof_times, jlong now) {
    (void)type;
    arena inputs = {0};
    jobjectArray result = NULL;
    bigip_tls_rollout_report *report = NULL;
    bigip_error *error = NULL;
    const char **fields = row_texts(env, &inputs, header, 4);
    if (fields == NULL) goto done;

    bigip_tls_rollout_request request = {
        .generation = fields[0], .scope_revision = fields[1], .expected_leaf = {fields[2], fields[3]},
        .evidence_not_before = (uint64_t)not_before, .leaf_expires_at = (uint64_t)expires, .max_evidence_age = (uint64_t)max_age,
    };
    request.required = read_rows(env, &inputs, required, NULL, false,
                                 sizeof *request.required, 8, required_row, &request.required_count);
    bigip_tls_configured_inventory inventory = {.scope_revision = arena_text(env, &inputs, scope), .complete = complete};
    inventory.selections = read_rows(env, &inputs, configured, configured_times, true,
                                     sizeof *inventory.selections, 8, configured_row, &inventory.selection_count);
    size_t proof_count = 0;
    const bigip_tls_handshake_proof *handshakes = read_rows(env, &inputs, proofs, proof_times, true,
                                         sizeof *handshakes, 15, handshake_row, &proof_count);
    if ((*env)->ExceptionCheck(env)) goto done;

    if (bigip_tls_verify_rollout(&request, &inventory, handshakes, proof_count, (uint64_t)now, &report, &error)
            != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else {
        jni_context context;
        if (context_init(env, &context)) result = rollout_tree(&context, report);
    }

done:
    bigip_tls_rollout_free(report);
    arena_free(&inputs);
    return result;
}

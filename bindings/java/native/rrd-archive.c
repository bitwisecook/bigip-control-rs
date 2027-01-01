// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

enum { ORIGIN_FIELDS = 5, MAX_CHUNK = 64 * 1024 };

static bigip_bytes bytes_of(const char *text) {
    return (bigip_bytes){(const uint8_t *)text, text == NULL ? 0 : strlen(text)};
}

static bool origin_of(JNIEnv *env, arena *a, jobjectArray fields, bigip_rrd_origin *origin) {
    size_t count = 0;
    const char **text = arena_texts(env, a, fields, &count);
    if (text == NULL || count != ORIGIN_FIELDS) return false;
    *origin = (bigip_rrd_origin){
        .authority = bytes_of(text[0]),
        .device = {bytes_of(text[1]), bytes_of(text[2]), bytes_of(text[3])},
        .boot_id = bytes_of(text[4]),
    };
    return true;
}

static jobjectArray origin_tree(const jni_context *c, const bigip_rrd_origin *origin) {
    const bigip_bytes fields[] = {origin->authority, origin->device.member, origin->device.version,
                                  origin->device.build, origin->boot_id};
    jobjectArray tree = jni_text_array(c->env, ORIGIN_FIELDS);
    for (size_t i = 0; i < ORIGIN_FIELDS && !failed(c); ++i) {
        put(c, tree, i, jni_bytes(c->env, fields[i].data, fields[i].length));
    }
    return tree;
}

typedef struct {
    const jni_context *jni;
    jobject bridge;
    jmethodID origin, copy;
} archive_provider;

/* The C ABI calls these on the thread that entered deviceRrdArchive. */
static bool provider_origin(void *context, bigip_rrd_origin_answer *answer) {
    const archive_provider *provider = context;
    const jni_context *c = provider->jni;
    JNIEnv *env = c->env;
    if (!bigip_rrd_origin_active(answer) || !frame(c)) return false;
    jobjectArray fields = (*env)->CallObjectMethod(env, provider->bridge, provider->origin);
    arena a = {0};
    bigip_rrd_origin origin;
    const bool ok = !failed(c) && origin_of(env, &a, fields, &origin)
        && bigip_rrd_origin_set(answer, &origin);
    arena_free(&a);
    keep(c, NULL);
    return ok;
}

static bool provider_copy(void *context, const bigip_rrd_origin *expected, bigip_rrd_dataset dataset,
                          size_t max_bytes, bigip_rrd_transfer *transfer) {
    (void)dataset;
    (void)max_bytes;
    const archive_provider *provider = context;
    const jni_context *c = provider->jni;
    JNIEnv *env = c->env;
    if (!bigip_rrd_transfer_active(transfer) || !frame(c)) return false;
    jobjectArray fields = origin_tree(c, expected);
    bool ok = fields != NULL && !failed(c)
        && (*env)->CallBooleanMethod(env, provider->bridge, provider->copy, fields, HANDLE(transfer)) == JNI_TRUE;
    ok = ok && !failed(c);
    keep(c, NULL);
    return ok;
}

static jobjectArray archive_tree(const jni_context *c, const bigip_rrd_archive *archive) {
    bigip_rrd_receipt receipt;
    if (!bigip_rrd_archive_receipt(archive, &receipt)) {
        jni_throw(c->env, "java/lang/IllegalStateException", "Missing native RRD receipt");
        return NULL;
    }
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 6);
    put(c, tree, 0, origin_tree(c, &receipt.origin));
    put(c, tree, 1, box(c, receipt.dataset));
    put(c, tree, 2, box(c, receipt.consistency));
    put(c, tree, 3, box(c, (int64_t)receipt.length));
    put(c, tree, 4, jni_bytes(c->env, receipt.sha256.data, receipt.sha256.length));
    const bigip_bytes bytes = bigip_rrd_archive_bytes(archive);
    put(c, tree, 5, jni_bytes(c->env, bytes.data, bytes.length));
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(deviceRrdArchive)(JNIEnv *env, jclass type, jlong device,
    jobjectArray origin_fields, jint dataset, jint max_bytes, jobject bridge, jlong call) {
    (void)type;
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    jclass bridge_type = (*env)->GetObjectClass(env, bridge);
    jmethodID origin_method = bridge_type == NULL ? NULL
        : (*env)->GetMethodID(env, bridge_type, "origin", "()[[B");
    jmethodID copy_method = origin_method == NULL ? NULL
        : (*env)->GetMethodID(env, bridge_type, "copy", "([[BJ)Z");
    if (copy_method == NULL) return NULL;
    archive_provider context = {&c, bridge, origin_method, copy_method};
    const bigip_rrd_provider provider = {&context, provider_origin, provider_copy};
    arena a = {0};
    bigip_rrd_origin expected;
    bigip_rrd_archive *archive = NULL;
    bigip_error *error = NULL;
    jobjectArray tree = NULL;
    if (origin_of(env, &a, origin_fields, &expected)) {
        if (bigip_device_rrd_archive(POINTER(const bigip_device, device), &expected,
                (bigip_rrd_dataset)dataset, (size_t)max_bytes, &provider, CALL(call),
                &archive, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (!failed(&c)) {
            tree = archive_tree(&c, archive);
        }
    }
    bigip_rrd_archive_free(archive);
    arena_free(&a);
    return tree;
}

JNIEXPORT jboolean NATIVE(rrdTransferActive)(JNIEnv *env, jclass type, jlong transfer) {
    (void)env;
    (void)type;
    return bigip_rrd_transfer_active(POINTER(const bigip_rrd_transfer, transfer)) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean NATIVE(rrdTransferWrite)(JNIEnv *env, jclass type, jlong transfer,
                                            jbyteArray input, jint count) {
    (void)type;
    if (count <= 0 || count > MAX_CHUNK || count > (*env)->GetArrayLength(env, input)) return JNI_FALSE;
    uint8_t bytes[MAX_CHUNK];
    (*env)->GetByteArrayRegion(env, input, 0, count, (jbyte *)bytes);
    return !(*env)->ExceptionCheck(env) && bigip_rrd_transfer_write(POINTER(bigip_rrd_transfer, transfer),
        (bigip_bytes){bytes, (size_t)count}) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean NATIVE(rrdTransferFinish)(JNIEnv *env, jclass type, jlong transfer,
    jobjectArray origin_fields, jint dataset, jint consistency, jlong length, jbyteArray digest) {
    (void)type;
    if (length < 0 || length > INT_MAX) return JNI_FALSE;
    arena a = {0};
    bigip_rrd_receipt receipt = {
        .dataset = (bigip_rrd_dataset)dataset,
        .consistency = (bigip_rrd_consistency)consistency,
        .length = (size_t)length,
        .sha256 = bytes_of(arena_text(env, &a, digest)),
    };
    const bool ok = origin_of(env, &a, origin_fields, &receipt.origin)
        && bigip_rrd_transfer_finish(POINTER(bigip_rrd_transfer, transfer), &receipt);
    arena_free(&a);
    return ok ? JNI_TRUE : JNI_FALSE;
}

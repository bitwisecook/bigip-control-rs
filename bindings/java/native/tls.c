// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "tree.h"

static jobject expiry_timestamp(const jni_context *c, bigip_certificate_timestamp value) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, box(c, value.seconds));
    put(c, tree, 1, box(c, value.nanoseconds));
    return keep(c, tree);
}

static jobject expiry_refusal(const jni_context *c, const bigip_certificate_expiry_refusal_record *refusal) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, text(c, refusal->class_name));
    put(c, tree, 1, text(c, refusal->code));
    put(c, tree, 2, text(c, refusal->message));
    return keep(c, tree);
}

static jobject expiry_file(const jni_context *c, const bigip_certificate_expiry_row *row) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 5);
    put(c, tree, 0, key_tree(c, row->key));
    if (row->state == BIGIP_CERTIFICATE_EXPIRES) put(c, tree, 1, expiry_timestamp(c, row->expires));
    put(c, tree, 2, box(c, row->state));
    put(c, tree, 3, box(c, row->unread_reason));
    put(c, tree, 4, text(c, row->reason_detail));
    return keep(c, tree);
}

static jobjectArray expiry_tree(const jni_context *c, const bigip_certificate_expiry *report) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 5);
    put(c, tree, 0, text(c, bigip_certificate_expiry_authority(report)));
    bigip_certificate_timestamp read_at;
    if (bigip_certificate_expiry_read_at(report, &read_at)) put(c, tree, 1, expiry_timestamp(c, read_at));
    put(c, tree, 2, box(c, bigip_certificate_expiry_complete(report) ? 1 : 0));
    bigip_certificate_expiry_refusal_record refusal;
    if (bigip_certificate_expiry_refusal(report, &refusal)) put(c, tree, 3, expiry_refusal(c, &refusal));
    const size_t count = bigip_certificate_expiry_count(report);
    jobjectArray files = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) {
        bigip_certificate_expiry_row row;
        if (!bigip_certificate_expiry_at(report, i, &row) || row.key == NULL) {
            jni_throw(c->env, "java/lang/IllegalStateException", "Invalid native certificate expiry row");
            break;
        }
        put(c, files, i, expiry_file(c, &row));
    }
    put(c, tree, 4, files);
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(viewCertificateExpiry)(JNIEnv *env, jclass type, jlong view) {
    (void)type;
    bigip_certificate_expiry *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_certificate_expiry(POINTER(const bigip_view, view), &report, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jni_context c;
    jobjectArray result = context_init(env, &c) ? expiry_tree(&c, report) : NULL;
    bigip_certificate_expiry_free(report);
    return result;
}

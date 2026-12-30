// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "tree.h"

static jobject certificate_timestamp(const jni_context *c, bigip_certificate_timestamp value) {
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
    if (row->state == BIGIP_CERTIFICATE_EXPIRES) put(c, tree, 1, certificate_timestamp(c, row->expires));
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
    if (bigip_certificate_expiry_read_at(report, &read_at)) put(c, tree, 1, certificate_timestamp(c, read_at));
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

static jobject certificate_row(const jni_context *c, const bigip_certificate_finding *row) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 8);
    put(c, tree, 0, text(c, row->path));
    put(c, tree, 1, box(c, (int64_t)row->position));
    put(c, tree, 2, text(c, row->subject));
    put(c, tree, 3, text(c, row->issuer));
    put(c, tree, 4, certificate_timestamp(c, row->expires));
    put(c, tree, 5, text(c, row->key_algorithm));
    put(c, tree, 6, box(c, row->key_bits));
    put(c, tree, 7, text(c, row->key_curve));
    return keep(c, tree);
}

static jobject unread_certificate_row(const jni_context *c, const bigip_certificate_unread *row) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, row->path));
    put(c, tree, 1, text(c, row->reason));
    return keep(c, tree);
}

static jobjectArray certificate_findings_tree(const jni_context *c, const bigip_certificate_findings *report) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    const size_t count = bigip_certificate_findings_count(report);
    jobjectArray certificates = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) {
        bigip_certificate_finding row;
        if (!bigip_certificate_findings_at(report, i, &row)) {
            jni_throw(c->env, "java/lang/IllegalStateException", "Invalid native certificate finding");
            break;
        }
        put(c, certificates, i, certificate_row(c, &row));
    }
    put(c, tree, 0, certificates);
    const size_t n_unread = bigip_certificate_findings_unread_count(report);
    jobjectArray unread = objects(c, n_unread);
    for (size_t i = 0; i < n_unread && !failed(c); ++i) {
        bigip_certificate_unread row;
        if (!bigip_certificate_findings_unread_at(report, i, &row)) {
            jni_throw(c->env, "java/lang/IllegalStateException", "Invalid native unread certificate");
            break;
        }
        put(c, unread, i, unread_certificate_row(c, &row));
    }
    put(c, tree, 1, unread);
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(viewCertificateFindings)(JNIEnv *env, jclass type, jlong view) {
    (void)type;
    bigip_certificate_findings *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_certificate_findings(POINTER(const bigip_view, view), &report, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jni_context c;
    jobjectArray result = context_init(env, &c) ? certificate_findings_tree(&c, report) : NULL;
    bigip_certificate_findings_free(report);
    return result;
}

static jobject ssl_profile_row(const jni_context *c, const bigip_ssl_profile_findings *report, size_t index) {
    bigip_ssl_profile_finding row;
    if (!bigip_ssl_profile_findings_at(report, index, &row)) {
        jni_throw(c->env, "java/lang/IllegalStateException", "Invalid native SSL profile finding");
        return NULL;
    }
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 5);
    put(c, tree, 0, text(c, row.path));
    put(c, tree, 1, box(c, row.side));
    put(c, tree, 2, box(c, row.cipher_kind));
    put(c, tree, 3, text(c, row.ciphers));
    if (row.post_quantum_known) {
        jobjectArray groups = objects(c, row.post_quantum_count);
        for (size_t i = 0; i < row.post_quantum_count && !failed(c); ++i) {
            const char *group = bigip_ssl_profile_findings_group(report, index, i);
            if (group == NULL) {
                jni_throw(c->env, "java/lang/IllegalStateException", "Invalid native SSL profile group");
                break;
            }
            put(c, groups, i, text(c, group));
        }
        put(c, tree, 4, groups);
    }
    return keep(c, tree);
}

static jobjectArray ssl_profile_findings_tree(const jni_context *c, const bigip_ssl_profile_findings *report) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_ssl_profile_findings_count(report);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) {
        put(c, tree, i, ssl_profile_row(c, report, i));
    }
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(viewSslProfileFindings)(JNIEnv *env, jclass type, jlong view) {
    (void)type;
    bigip_ssl_profile_findings *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_ssl_profile_findings(POINTER(const bigip_view, view), &report, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jni_context c;
    jobjectArray result = context_init(env, &c) ? ssl_profile_findings_tree(&c, report) : NULL;
    bigip_ssl_profile_findings_free(report);
    return result;
}

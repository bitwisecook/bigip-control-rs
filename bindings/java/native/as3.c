// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

// Deployment of AS3 tenants, and of applications that FAST renders.

/* The pointer of a new transaction, or the exception of its error. */
static jlong planned(JNIEnv *env, bigip_result result, bigip_transaction *tx, bigip_error *error) {
    if (result != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(tx);
}

JNIEXPORT jlong NATIVE(deviceAs3Workload)(JNIEnv *env, jclass type, jlong device, jbyteArray declaration,
                                          jbyteArray tenant, jbyteArray owner, jbyteArray request_id) {
    (void)type;
    arena a = {0};
    const char *document = arena_text(env, &a, declaration), *name = arena_text(env, &a, tenant);
    const char *owner_text = arena_text(env, &a, owner), *id = arena_text(env, &a, request_id);
    jlong made = 0;
    if (!(*env)->ExceptionCheck(env)) {
        bigip_transaction *tx = NULL;
        bigip_error *error = NULL;
        const bigip_result result = bigip_device_as3_workload(POINTER(const bigip_device, device), document, name,
                                                              owner_text, id, &tx, &error);
        made = planned(env, result, tx, error);
    }
    arena_free(&a);
    return made;
}

JNIEXPORT jlong NATIVE(deviceAs3Retirement)(JNIEnv *env, jclass type, jlong device, jbyteArray tenant,
                                            jbyteArray owner, jbyteArray request_id) {
    (void)type;
    arena a = {0};
    const char *name = arena_text(env, &a, tenant), *owner_text = arena_text(env, &a, owner);
    const char *id = arena_text(env, &a, request_id);
    jlong made = 0;
    if (!(*env)->ExceptionCheck(env)) {
        bigip_transaction *tx = NULL;
        bigip_error *error = NULL;
        const bigip_result result =
            bigip_device_as3_retirement(POINTER(const bigip_device, device), name, owner_text, id, &tx, &error);
        made = planned(env, result, tx, error);
    }
    arena_free(&a);
    return made;
}

JNIEXPORT jlong NATIVE(deviceFastRender)(JNIEnv *env, jclass type, jlong device, jbyteArray request, jlong call) {
    (void)type;
    char *document = jni_copy_text(env, request);
    if (document == NULL) return 0;
    bigip_fast_application *application = NULL;
    bigip_error *error = NULL;
    if (bigip_device_fast_render(POINTER(const bigip_device, device), document, CALL(call), &application, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(document);
    return HANDLE(application);
}

JNIEXPORT void NATIVE(fastApplicationFree)(JNIEnv *env, jclass type, jlong application) {
    (void)env;
    (void)type;
    bigip_fast_application_free(POINTER(bigip_fast_application, application));
}

/* Object[]{template, tenant, name, declaration}. */
JNIEXPORT jobjectArray NATIVE(fastApplicationTexts)(JNIEnv *env, jclass type, jlong application) {
    (void)type;
    const bigip_fast_application *rendered = POINTER(const bigip_fast_application, application);
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    jobjectArray tree = objects(&c, 4);
    put(&c, tree, 0, text(&c, bigip_fast_application_template(rendered)));
    put(&c, tree, 1, text(&c, bigip_fast_application_tenant(rendered)));
    put(&c, tree, 2, text(&c, bigip_fast_application_name(rendered)));
    put(&c, tree, 3, text(&c, bigip_fast_application_declaration(rendered)));
    return tree;
}

JNIEXPORT jlong NATIVE(deviceFastWorkload)(JNIEnv *env, jclass type, jlong device, jlong application,
                                           jbyteArray owner, jbyteArray request_id) {
    (void)type;
    arena a = {0};
    const char *owner_text = arena_text(env, &a, owner), *id = arena_text(env, &a, request_id);
    jlong made = 0;
    if (!(*env)->ExceptionCheck(env)) {
        bigip_transaction *tx = NULL;
        bigip_error *error = NULL;
        const bigip_result result = bigip_device_fast_workload(
            POINTER(const bigip_device, device), POINTER(const bigip_fast_application, application), owner_text, id,
            &tx, &error);
        made = planned(env, result, tx, error);
    }
    arena_free(&a);
    return made;
}

JNIEXPORT jlong NATIVE(deviceFastRetirement)(JNIEnv *env, jclass type, jlong device, jbyteArray tenant,
                                             jbyteArray application, jbyteArray owner, jbyteArray request_id) {
    (void)type;
    arena a = {0};
    const char *tenant_text = arena_text(env, &a, tenant), *name = arena_text(env, &a, application);
    const char *owner_text = arena_text(env, &a, owner), *id = arena_text(env, &a, request_id);
    jlong made = 0;
    if (!(*env)->ExceptionCheck(env)) {
        bigip_transaction *tx = NULL;
        bigip_error *error = NULL;
        const bigip_result result = bigip_device_fast_retirement(POINTER(const bigip_device, device), tenant_text,
                                                                 name, owner_text, id, &tx, &error);
        made = planned(env, result, tx, error);
    }
    arena_free(&a);
    return made;
}

JNIEXPORT void NATIVE(transactionCompare)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_compare(POINTER(bigip_transaction, tx), CALL(call), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jbyteArray NATIVE(transactionTenantReviews)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_tenant_reviews *reviews = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_tenant_reviews(POINTER(const bigip_transaction, tx), &reviews, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray json = jni_text(env, bigip_tenant_reviews_json(reviews));
    bigip_tenant_reviews_free(reviews);
    return json;
}

JNIEXPORT jbyteArray NATIVE(runTemporaryFiles)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_temporary_files *files = NULL;
    bigip_error *error = NULL;
    if (bigip_run_temporary_files(POINTER(const bigip_run, run), CALL(call), &files, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray json = jni_text(env, bigip_temporary_files_json(files));
    bigip_temporary_files_free(files);
    return json;
}

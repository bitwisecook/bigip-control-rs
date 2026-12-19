// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "tree.h"

// The adaptor.

JNIEXPORT jlong NATIVE(driversNew)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_drivers *drivers = bigip_drivers_new();
    if (drivers == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP drivers");
    return HANDLE(drivers);
}

JNIEXPORT void NATIVE(driversAdd)(JNIEnv *env, jclass type, jlong drivers, jbyteArray authority, jlong driver) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_error *error = NULL;
    if (name != NULL && bigip_drivers_add(POINTER(bigip_drivers, drivers), name, POINTER(const bigip_driver, driver),
                                          &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(name);
}

JNIEXPORT void NATIVE(driversFree)(JNIEnv *env, jclass type, jlong drivers) {
    (void)env;
    (void)type;
    bigip_drivers_free(POINTER(bigip_drivers, drivers));
}

JNIEXPORT jlong NATIVE(adaptorOpen)(JNIEnv *env, jclass type, jlong drivers, jlong providers) {
    (void)type;
    bigip_adaptor *adaptor = NULL;
    bigip_error *error = NULL;
    if (bigip_adaptor_open(POINTER(bigip_drivers, drivers), POINTER(bigip_providers, providers), NULL,
                           &adaptor, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(adaptor);
}

JNIEXPORT void NATIVE(adaptorFree)(JNIEnv *env, jclass type, jlong adaptor) {
    (void)env;
    (void)type;
    bigip_adaptor_free(POINTER(bigip_adaptor, adaptor));
}

JNIEXPORT jlong NATIVE(adaptorDevice)(JNIEnv *env, jclass type, jlong adaptor, jbyteArray authority) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    if (name != NULL && bigip_adaptor_device(POINTER(bigip_adaptor, adaptor), name, &device, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        device = NULL;
    }
    free(name);
    return HANDLE(device);
}

JNIEXPORT jlong NATIVE(adaptorRun)(JNIEnv *env, jclass type, jlong adaptor, jbyteArray id, jlong call) {
    (void)type;
    char *name = jni_copy_text(env, id);
    bigip_run *run = NULL;
    bigip_error *error = NULL;
    if (name != NULL &&
        bigip_adaptor_run(POINTER(bigip_adaptor, adaptor), name, CALL(call), &run, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        run = NULL;
    }
    free(name);
    return HANDLE(run);
}

static jobject statuses_tree(const jni_context *c, const bigip_run_statuses *statuses) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_run_statuses_count(statuses);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, tree, i, status_tree(c, bigip_run_statuses_at(statuses, i)));
    return keep(c, tree);
}

JNIEXPORT jobjectArray NATIVE(adaptorRecover)(JNIEnv *env, jclass type, jlong adaptor, jlong call) {
    (void)type;
    bigip_run_statuses *statuses = NULL;
    TREE_OR_THROW(bigip_adaptor_recover(POINTER(bigip_adaptor, adaptor), CALL(call), &statuses, &error),
                  statuses_tree, statuses, bigip_run_statuses_free);
}

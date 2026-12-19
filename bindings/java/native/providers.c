// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"
#include "callback.h"

// Providers.

/* Copies the value that the resolver of the program gave, and overwrites each copy. */
static bool give_secret(JNIEnv *env, jobjectArray found, bigip_secret_answer *answer) {
    if ((*env)->GetArrayLength(env, found) == 0) return true; // the resolver does not have it
    jbyteArray value = (*env)->GetObjectArrayElement(env, found, 0);
    if (value == NULL) return false;
    const jsize length = (*env)->GetArrayLength(env, value);
    jbyte *data = calloc((size_t)length + 1, 1);
    bool given = false;
    if (data != NULL) {
        (*env)->GetByteArrayRegion(env, value, 0, length, data);
        given = !(*env)->ExceptionCheck(env) && bigip_secret_answer_set(answer, data, (size_t)length);
        for (volatile jbyte *byte = data; byte < data + length; ++byte) *byte = 0;
        (*env)->SetByteArrayRegion(env, value, 0, length, data);
        free(data);
    }
    (*env)->DeleteLocalRef(env, value);
    return given;
}

/* Asks the resolver of the program for one secret. Every failure is "no answer". */
static bool resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    const java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env == NULL) return false;
    bool resolved = false;
    if ((*env)->PushLocalFrame(env, 8) == JNI_OK) {
        const char *fields[] = {lookup->source, lookup->kind, lookup->location, lookup->version, lookup->application};
        const size_t count = sizeof fields / sizeof *fields;
        jobjectArray parts = jni_text_array(env, count + 2 * lookup->setting_count);
        for (size_t i = 0; i < count; ++i) jni_set_text(env, parts, i, fields[i]);
        for (size_t i = 0; i < lookup->setting_count; ++i) {
            jni_set_text(env, parts, count + 2 * i, lookup->settings[i].name);
            jni_set_text(env, parts, count + 2 * i + 1, lookup->settings[i].value);
        }
        jobject found = parts == NULL || (*env)->ExceptionCheck(env) ? NULL
            : (*env)->CallStaticObjectMethod(env, callback->type, callback->method, callback->registration, parts);
        if (found != NULL && !(*env)->ExceptionCheck(env)) resolved = give_secret(env, (jobjectArray)found, answer);
        (*env)->PopLocalFrame(env, NULL);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        resolved = false;
    }
    detach(callback, attached);
    return resolved;
}

/* Asks the credentials function of the program for a password. Every failure is "no password". */
static bool give_credentials(void *context, const char *authority, const char *account,
                             bigip_secret_answer *answer) {
    const java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env == NULL) return false;
    bool given = false;
    if ((*env)->PushLocalFrame(env, 8) == JNI_OK) {
        jbyteArray place = jni_text(env, authority);
        jbyteArray user = place == NULL ? NULL : jni_text(env, account);
        jobject found = user == NULL || (*env)->ExceptionCheck(env) ? NULL
            : (*env)->CallStaticObjectMethod(env, callback->type, callback->method, callback->registration, place, user);
        if (found != NULL && !(*env)->ExceptionCheck(env) && (*env)->GetArrayLength(env, (jobjectArray)found) != 0) {
            given = give_secret(env, (jobjectArray)found, answer);
        }
        (*env)->PopLocalFrame(env, NULL);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        given = false;
    }
    detach(callback, attached);
    return given;
}

JNIEXPORT jlong NATIVE(providersInMemory)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_providers *providers = bigip_providers_in_memory();
    if (providers == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP providers");
    return HANDLE(providers);
}

JNIEXPORT jlong NATIVE(providersJournal)(JNIEnv *env, jclass type, jbyteArray directory) {
    (void)type;
    char *path = jni_copy_text(env, directory);
    bigip_providers *providers = NULL;
    bigip_error *error = NULL;
    if (path != NULL && bigip_providers_journal(path, &providers, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        providers = NULL;
    }
    free(path);
    return HANDLE(providers);
}

JNIEXPORT void NATIVE(providersSetSecrets)(JNIEnv *env, jclass type, jlong providers, jobject registration) {
    (void)type;
    java_callback *callback = make_callback(env, "resolve", "(Ljava/lang/Object;[[B)[[B", registration);
    if (callback == NULL) return;
    char *message = NULL;
    const bigip_secret_resolver *resolver = bigip_secret_resolver_new(resolve_secret, callback, release_callback,
                                                                       &message);
    if (resolver == NULL) {
        release_callback(callback);
        fail_with(env, message);
        return;
    }
    if (!bigip_providers_set_secrets(POINTER(bigip_providers, providers), resolver)) {
        jni_throw(env, "java/lang/IllegalStateException", "Cannot give the providers the resolver");
    }
    bigip_secret_resolver_free(resolver); // the providers keep their own copy
}

JNIEXPORT void NATIVE(providersSetCredentials)(JNIEnv *env, jclass type, jlong providers, jobject registration) {
    (void)type;
    java_callback *callback = make_callback(env, "credentials", "(Ljava/lang/Object;[B[B)[[B", registration);
    if (callback == NULL) return;
    if (!bigip_providers_set_credentials(POINTER(bigip_providers, providers), give_credentials, callback,
                                         release_callback)) {
        release_callback(callback);
        jni_throw(env, "java/lang/IllegalStateException", "Cannot give the providers the credentials function");
    }
}

JNIEXPORT void NATIVE(providersFree)(JNIEnv *env, jclass type, jlong providers) {
    (void)env;
    (void)type;
    bigip_providers_free(POINTER(bigip_providers, providers));
}

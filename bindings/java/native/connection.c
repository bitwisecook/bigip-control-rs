// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_transport_Connection_Native.h"
#include "arena.h"
#include "callback.h"

// Connections.

#define CONNECTION(name) JNICALL Java_io_github_bitwisecook_bigip_transport_Connection_00024Native_##name

/* Gives a request to the exchange of the program. Every failure is "no answer". */
static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    const java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env == NULL) return false;
    bool sent = false;
    if ((*env)->PushLocalFrame(env, 8) == JNI_OK) {
        jobjectArray parts = jni_text_array(env, 3 + 2 * request->header_count);
        jni_set_text(env, parts, 0, request->method);
        jni_set_text(env, parts, 1, request->target);
        set_bytes(env, parts, 2, request->body);
        for (size_t i = 0; i < request->header_count; ++i) {
            set_bytes(env, parts, 3 + 2 * i, request->headers[i].name);
            set_bytes(env, parts, 4 + 2 * i, request->headers[i].value);
        }
        if (parts != NULL && !(*env)->ExceptionCheck(env)) {
            sent = (*env)->CallStaticBooleanMethod(env, callback->type, callback->method, callback->registration,
                                                   HANDLE(answer), parts) == JNI_TRUE;
        }
        (*env)->PopLocalFrame(env, NULL);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env); // only the JVM can throw here, for example because it has no memory
        sent = false;
    }
    detach(callback, attached);
    return sent;
}

/* Returns the connection, or 0 after it throws the error. */
/* Takes the outputs by address: the call that writes them is another argument, and C gives no order. */
static jlong connection_or_throw(JNIEnv *env, bigip_result result, bigip_connection *const *connection,
                                 bigip_error *const *error) {
    if (result == BIGIP_SUCCEEDED) return HANDLE(*connection);
    throw_error(env, *error);
    return 0;
}

JNIEXPORT jlong CONNECTION(https)(JNIEnv *env, jclass type, jbyteArray authority, jbyteArray account,
                                  jboolean verify, jbyteArray ca_file, jbyteArray ca_pem) {
    (void)type;
    arena a = {0};
    const char *place = arena_text(env, &a, authority);
    const char *user = place == NULL ? NULL : arena_text(env, &a, account);
    bigip_tls_options tls = {.insecure_skip_verify = verify != JNI_TRUE};
    bool copied = user != NULL;
    if (copied && ca_file != NULL) copied = (tls.ca_file = arena_text(env, &a, ca_file)) != NULL;
    if (copied && ca_pem != NULL) copied = (tls.ca_pem = arena_text(env, &a, ca_pem)) != NULL;
    jlong output = 0;
    if (copied) {
        bigip_connection *connection = NULL;
        bigip_error *error = NULL;
        output = connection_or_throw(env, bigip_connection_https(place, user, &tls, &connection, &error),
                                     &connection, &error);
    }
    arena_free(&a);
    return output;
}

JNIEXPORT jlong CONNECTION(ssh)(JNIEnv *env, jclass type, jbyteArray authority, jbyteArray account,
                                jbyteArray known_hosts) {
    (void)type;
    arena a = {0};
    const char *place = arena_text(env, &a, authority);
    const char *user = place == NULL ? NULL : arena_text(env, &a, account);
    const char *hosts = user == NULL ? NULL : arena_text(env, &a, known_hosts);
    jlong output = 0;
    if (hosts != NULL) {
        bigip_connection *connection = NULL;
        bigip_error *error = NULL;
        output = connection_or_throw(env, bigip_connection_ssh(place, user, hosts, &connection, &error),
                                     &connection, &error);
    }
    arena_free(&a);
    return output;
}

JNIEXPORT jlong CONNECTION(tmshOverBash)(JNIEnv *env, jclass type, jlong ssh) {
    (void)type;
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    return connection_or_throw(env, bigip_connection_tmsh_over_bash(POINTER(const bigip_connection, ssh),
                                                                     &connection, &error),
                               &connection, &error);
}

JNIEXPORT jlong CONNECTION(shellOverRest)(JNIEnv *env, jclass type, jlong https) {
    (void)type;
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    return connection_or_throw(env, bigip_connection_shell_over_rest(POINTER(const bigip_connection, https),
                                                                     &connection, &error),
                               &connection, &error);
}

JNIEXPORT jlong CONNECTION(asmShell)(JNIEnv *env, jclass type, jlong shell) {
    (void)type;
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    return connection_or_throw(env, bigip_connection_asm_shell(POINTER(const bigip_connection, shell),
                                                               &connection, &error),
                               &connection, &error);
}

JNIEXPORT jlong CONNECTION(file)(JNIEnv *env, jclass type, jbyteArray path) {
    (void)type;
    char *name = jni_copy_text(env, path);
    if (name == NULL) return 0;
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    const jlong output = connection_or_throw(env, bigip_connection_file(name, &connection, &error), &connection, &error);
    free(name);
    return output;
}

JNIEXPORT jlong CONNECTION(bytes)(JNIEnv *env, jclass type, jbyteArray name, jbyteArray content) {
    (void)type;
    char *file = jni_copy_text(env, name);
    jbyte *bytes = file == NULL ? NULL : (*env)->GetByteArrayElements(env, content, NULL);
    jlong output = 0;
    if (bytes != NULL) {
        const bigip_bytes data = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, content)};
        bigip_connection *connection = NULL;
        bigip_error *error = NULL;
        const bigip_result result = bigip_connection_bytes(file, data, &connection, &error);
        (*env)->ReleaseByteArrayElements(env, content, bytes, JNI_ABORT);
        output = connection_or_throw(env, result, &connection, &error);
    }
    free(file);
    return output;
}

JNIEXPORT jlong CONNECTION(fixture)(JNIEnv *env, jclass type, jlong device) {
    (void)type;
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    return connection_or_throw(env, bigip_connection_fixture(POINTER(const bigip_fixture_device, device),
                                                             &connection, &error),
                               &connection, &error);
}

JNIEXPORT jlong CONNECTION(exchange)(JNIEnv *env, jclass type, jobject registration, jboolean verifies) {
    (void)type;
    java_callback *callback = make_callback(env, "send", "(Ljava/lang/Object;J[[B)Z", registration);
    if (callback == NULL) return 0;
    char *message = NULL;
    const bigip_exchange *exchange = bigip_exchange_new(send_request, callback, release_callback, &message);
    if (exchange == NULL) {
        release_callback(callback);
        fail_with(env, message);
        return 0;
    }
    bigip_exchange_set_verifies_tls(exchange, verifies == JNI_TRUE);
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    const jlong output = connection_or_throw(env, bigip_connection_exchange(exchange, &connection, &error),
                                             &connection, &error);
    bigip_exchange_free(exchange); // the connection keeps its own copy
    return output;
}

JNIEXPORT jlong CONNECTION(withAccount)(JNIEnv *env, jclass type, jlong connection, jbyteArray account) {
    (void)type;
    char *user = jni_copy_text(env, account);
    if (user == NULL) return 0;
    bigip_connection *copy = NULL;
    bigip_error *error = NULL;
    const jlong output = connection_or_throw(
        env, bigip_connection_with_account(POINTER(const bigip_connection, connection), user, &copy, &error),
        &copy, &error);
    free(user);
    return output;
}

JNIEXPORT void CONNECTION(free)(JNIEnv *env, jclass type, jlong connection) {
    (void)env;
    (void)type;
    bigip_connection_free(POINTER(bigip_connection, connection));
}

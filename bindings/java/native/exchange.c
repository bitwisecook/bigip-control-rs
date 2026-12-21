// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_transport_NativeExchange_Native.h"
#include "text.h"

#include <stdint.h>

/* An exchange in Java, which stays in memory for as long as the library uses it. */
typedef struct {
    JavaVM *vm;
    jclass type;
    jobject exchange;
    jmethodID send;
} java_exchange;

/* Each thread that uses or frees an exchange is a thread of Java, so this does not attach one. */
static JNIEnv *current_env(const java_exchange *exchange) {
    void *env = NULL;
    return (*exchange->vm)->GetEnv(exchange->vm, &env, JNI_VERSION_1_8) == JNI_OK ? env : NULL;
}

static void release_exchange(void *context) {
    java_exchange *exchange = context;
    JNIEnv *env = current_env(exchange);
    if (env != NULL) {
        (*env)->DeleteGlobalRef(env, exchange->exchange);
        (*env)->DeleteGlobalRef(env, exchange->type);
    }
    free(exchange);
}

static void set_bytes(JNIEnv *env, jobjectArray array, size_t index, bigip_bytes bytes) {
    if (array == NULL || (*env)->ExceptionCheck(env)) return;
    jbyteArray value = bytes.length ? jni_bytes(env, bytes.data, bytes.length) : (*env)->NewByteArray(env, 0);
    if (value == NULL) return;
    (*env)->SetObjectArrayElement(env, array, (jsize)index, value);
    (*env)->DeleteLocalRef(env, value);
}

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    const java_exchange *exchange = context;
    JNIEnv *env = current_env(exchange);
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
            sent = (*env)->CallStaticBooleanMethod(env, exchange->type, exchange->send, exchange->exchange,
                                                   (jlong)(intptr_t)answer, parts) == JNI_TRUE;
        }
        (*env)->PopLocalFrame(env, NULL);
    }
    if (!(*env)->ExceptionCheck(env)) return sent;
    (*env)->ExceptionClear(env); // only the JVM can throw here, for example because it has no memory
    return false;
}

/* Returns NULL if Java has an exception. */
static const bigip_exchange *make_exchange(JNIEnv *env, jclass type, jobject object) {
    char *error = NULL;
    const bigip_exchange *native = NULL;
    java_exchange *exchange = calloc(1, sizeof *exchange);
    if (exchange == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP exchange");
        return NULL;
    }
    exchange->send = (*env)->GetStaticMethodID(env, type, "send", "(Lio/github/bitwisecook/bigip/transport/Exchange;J[[B)Z");
    if (exchange->send == NULL || (*env)->GetJavaVM(env, &exchange->vm) != JNI_OK) {
        free(exchange);
        return NULL;
    }
    exchange->type = (*env)->NewGlobalRef(env, type);
    exchange->exchange = (*env)->NewGlobalRef(env, object);
    if (exchange->type != NULL && exchange->exchange != NULL) {
        native = bigip_exchange_new(send_request, exchange, release_exchange, &error);
    }
    if (native == NULL) {
        release_exchange(exchange);
        jni_fail(env, type, error);
        return NULL;
    }
    jclass kind = (*env)->GetObjectClass(env, object);
    jmethodID verifies = kind == NULL ? NULL : (*env)->GetMethodID(env, kind, "verifiesTls", "()Z");
    jboolean verified = verifies == NULL ? JNI_FALSE : (*env)->CallBooleanMethod(env, object, verifies);
    if ((*env)->ExceptionCheck(env)) {
        bigip_exchange_free(native); // this releases the exchange
        return NULL;
    }
    bigip_exchange_set_verifies_tls(native, verified == JNI_TRUE);
    return native;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_transport_NativeExchange_00024Native_open(
    JNIEnv *env, jclass type, jobject object
) {
    const bigip_exchange *exchange = make_exchange(env, type, object);
    if (exchange == NULL) return 0;
    char *error = NULL;
    const bigip_session *session = bigip_session_open_driver(exchange, &error);
    bigip_exchange_free(exchange);
    if (session == NULL) jni_fail(env, type, error);
    return (jlong)(intptr_t)session;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_transport_NativeExchange_00024Native_share(
    JNIEnv *env, jclass type, jobject object
) {
    return (jlong)(intptr_t)make_exchange(env, type, object);
}

/* Returns NULL if the text has a null byte, because C would lose the remaining bytes. */
static char *copy_header(JNIEnv *env, jobjectArray headers, jsize index) {
    jbyteArray source = (*env)->GetObjectArrayElement(env, headers, index);
    char *text = jni_copy_text(env, source);
    if (text != NULL && strlen(text) != (size_t)(*env)->GetArrayLength(env, source)) {
        free(text);
        text = NULL;
    }
    (*env)->DeleteLocalRef(env, source);
    return text;
}

JNIEXPORT jboolean JNICALL Java_io_github_bitwisecook_bigip_transport_NativeExchange_00024Native_answer(
    JNIEnv *env, jclass type, jlong output, jint status, jobjectArray headers, jbyteArray body
) {
    (void)type;
    bigip_rest_answer *answer = (bigip_rest_answer *)(intptr_t)output;
    if (status < 0 || status > UINT16_MAX || !bigip_rest_answer_set_status(answer, (uint16_t)status)) return JNI_FALSE;
    const jsize count = (*env)->GetArrayLength(env, headers);
    for (jsize i = 0; i < count; i += 2) {
        char *name = copy_header(env, headers, i), *value = name == NULL ? NULL : copy_header(env, headers, i + 1);
        const bool added = value != NULL && bigip_rest_answer_add_header(answer, name, value);
        free(name);
        free(value);
        if (!added) return JNI_FALSE;
    }
    jbyte *bytes = (*env)->GetByteArrayElements(env, body, NULL);
    if (bytes == NULL) return JNI_FALSE;
    const bool added = bigip_rest_answer_add_body(answer, bytes, (size_t)(*env)->GetArrayLength(env, body));
    (*env)->ReleaseByteArrayElements(env, body, bytes, JNI_ABORT);
    return added ? JNI_TRUE : JNI_FALSE;
}

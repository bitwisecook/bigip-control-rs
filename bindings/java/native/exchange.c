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

typedef struct {
    char *data;
    size_t length;
} secret_value;

/* Gives the value that Java already got from its resolver. */
static bool give_value(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    (void)lookup;
    const secret_value *value = context;
    return bigip_secret_answer_set(answer, value->data, value->length);
}

static void refuse(JNIEnv *env, jclass type, bigip_secret_reason reason, char *error) {
    if (reason == BIGIP_SECRET_OK || reason == BIGIP_SECRET_INVALID_ARGUMENT) {
        jni_fail(env, type, error);
        return;
    }
    jmethodID method = (*env)->GetStaticMethodID(env, type, "refuse", "([B[B)V");
    if (method != NULL) {
        jbyteArray name = jni_text(env, bigip_secret_reason_name(reason));
        jbyteArray message = jni_text(env, error);
        if (!(*env)->ExceptionCheck(env)) (*env)->CallStaticVoidMethod(env, type, method, name, message);
    }
    bigip_parse_error_free(error);
}

JNIEXPORT jboolean JNICALL Java_io_github_bitwisecook_bigip_transport_NativeExchange_00024Native_writeSecret(
    JNIEnv *env, jclass type, jobject object, jobjectArray request, jbyteArray secret
) {
    enum { COMPONENT, OBJECT, FIELD, SECRET, SOURCE, VERSION, TEXTS };
    char *texts[TEXTS] = {NULL}, *error = NULL;
    secret_value value = {jni_copy_text(env, secret), 0};
    const bigip_exchange *exchange = NULL;
    const bigip_secret_resolver *resolver = NULL;
    const bigip_writer *writer = NULL;
    bigip_secret_state state = 0;
    if (value.data == NULL) goto done;
    value.length = (size_t)(*env)->GetArrayLength(env, secret);
    for (jsize i = 0; i < TEXTS; ++i) {
        jbyteArray text = (*env)->GetObjectArrayElement(env, request, i);
        if (text != NULL && (texts[i] = jni_copy_text(env, text)) == NULL) goto done;
    }
    if ((exchange = make_exchange(env, type, object)) == NULL) goto done;
    resolver = bigip_secret_resolver_new(give_value, &value, NULL, &error);
    if (resolver != NULL) writer = bigip_writer_open_driver(exchange, resolver, &error);
    if (writer == NULL) {
        jni_fail(env, type, error);
        goto done;
    }
    const bigip_secret_field field = {texts[COMPONENT], texts[OBJECT], texts[FIELD]};
    const bigip_secret_token token = {texts[SECRET], texts[SOURCE], texts[VERSION]};
    bigip_secret_reason reason = BIGIP_SECRET_OK;
    state = bigip_write_secret(writer, &field, &token, &reason, &error);
    if (state == 0) refuse(env, type, reason, error);
done:
    bigip_writer_free(writer);
    bigip_secret_resolver_free(resolver);
    bigip_exchange_free(exchange);
    for (volatile char *byte = value.data; value.length != 0; --value.length) *byte++ = '\0';
    free(value.data);
    for (size_t i = 0; i < TEXTS; ++i) free(texts[i]);
    return state == BIGIP_SECRET_STATE_ENCRYPTED ? JNI_TRUE : JNI_FALSE;
}

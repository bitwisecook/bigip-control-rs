// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Archive_Native.h"
#include "text.h"

#include <stdint.h>

#define SESSION(value) ((const bigip_session *)(intptr_t)(value))
#define RESPONSE(value) ((const bigip_rest_response *)(intptr_t)(value))

static jlong open_https(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password,
    jint port, jboolean verify_tls, bool tmsh
) {
    char *inputs[3] = {NULL};
    const jbyteArray settings[] = {host, username, password};
    const bigip_session *session = NULL;
    for (size_t i = 0; i < sizeof(settings) / sizeof(*settings); ++i) {
        inputs[i] = jni_copy_text(env, settings[i]);
        if (inputs[i] == NULL) goto cleanup;
    }
    const bigip_rest_options options = {
        .host = inputs[0], .username = inputs[1], .password = inputs[2],
        .port = (uint16_t)port, .insecure = verify_tls == JNI_FALSE,
    };
    char *error = NULL;
    session = tmsh ? bigip_session_open_tmsh_rest(&options, &error)
                   : bigip_session_open_rest(&options, &error);
    if (session == NULL) jni_fail(env, type, error);

cleanup:
    if (inputs[2] != NULL) {
        volatile char *secret = inputs[2];
        for (size_t size = strlen(inputs[2]); size != 0; --size) *secret++ = '\0';
    }
    for (size_t i = 0; i < sizeof(inputs) / sizeof(*inputs); ++i) free(inputs[i]);
    return (jlong)(intptr_t)session;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_openRest(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password,
    jint port, jboolean verify_tls
) {
    return open_https(env, type, host, username, password, port, verify_tls, false);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_openTmshOverRest(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password,
    jint port, jboolean verify_tls
) {
    return open_https(env, type, host, username, password, port, verify_tls, true);
}

static void free_strings(const char **strings, jsize count) {
    if (strings == NULL) return;
    for (jsize i = 0; i < count; ++i) free((void *)strings[i]);
    free(strings);
}

static const char **copy_strings(JNIEnv *env, jobjectArray source, jsize count) {
    const char **strings = calloc(count == 0 ? 1 : (size_t)count, sizeof(*strings));
    if (strings == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP REST parameters");
        return NULL;
    }
    for (jsize i = 0; i < count; ++i) {
        jbyteArray item = (*env)->GetObjectArrayElement(env, source, i);
        if (!(*env)->ExceptionCheck(env)) strings[i] = jni_copy_text(env, item);
        if (item != NULL) (*env)->DeleteLocalRef(env, item);
        if (strings[i] == NULL) {
            free_strings(strings, i);
            return NULL;
        }
    }
    return strings;
}

static intptr_t rest_request(
    JNIEnv *env, jclass type, jlong session, jint method, jbyteArray route,
    jobjectArray parameters, jobjectArray query, bool preview
) {
    if (parameters == NULL || query == NULL) {
        jni_throw(env, "java/lang/NullPointerException", "missing REST arguments");
        return 0;
    }
    const jsize parameter_count = (*env)->GetArrayLength(env, parameters);
    const jsize query_parts = (*env)->GetArrayLength(env, query);
    if (query_parts % 2 != 0) {
        jni_throw(env, "java/lang/IllegalArgumentException", "incomplete REST query");
        return 0;
    }
    const size_t query_count = (size_t)query_parts / 2;
    char *path = jni_copy_text(env, route);
    if (path == NULL) return 0;
    const char **keys = copy_strings(env, parameters, parameter_count);
    const char **values = NULL;
    bigip_rest_query *pairs = NULL;
    intptr_t response = 0;
    if (keys == NULL) goto cleanup;
    values = copy_strings(env, query, query_parts);
    if (values == NULL) goto cleanup;
    pairs = calloc(query_count == 0 ? 1 : query_count, sizeof(*pairs));
    if (pairs == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP REST query");
        goto cleanup;
    }
    for (size_t i = 0; i < query_count; ++i) {
        pairs[i].name = values[2 * i];
        pairs[i].value = values[2 * i + 1];
    }
    const bigip_rest_request request = {
        .route = path, .parameters = keys, .parameter_count = (size_t)parameter_count,
        .query = pairs, .query_count = query_count, .method = (bigip_rest_method)method,
    };
    char *error = NULL;
    response = preview
        ? (intptr_t)bigip_rest_request_target(&request, &error)
        : (intptr_t)bigip_session_inspect_rest(SESSION(session), &request, &error);
    if (response == 0) jni_fail(env, type, error);

cleanup:
    free(pairs);
    free_strings(values, query_parts);
    free_strings(keys, parameter_count);
    free(path);
    return response;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_inspectRest(
    JNIEnv *env, jclass type, jlong session, jint method, jbyteArray route,
    jobjectArray parameters, jobjectArray query
) {
    return (jlong)rest_request(env, type, session, method, route, parameters, query, false);
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_restRequestTarget(
    JNIEnv *env, jclass type, jbyteArray route, jobjectArray parameters, jobjectArray query
) {
    char *target = (char *)rest_request(env, type, 0, 0, route, parameters, query, true);
    if (target == NULL) return NULL;
    jbyteArray result = jni_text(env, target);
    bigip_parse_error_free(target);
    return result;
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_restStatus(
    JNIEnv *env, jclass type, jlong response
) {
    (void)env;
    (void)type;
    return (jint)bigip_rest_response_status(RESPONSE(response));
}

static jbyteArray bytes(JNIEnv *env, bigip_bytes value) {
    return value.length ? jni_bytes(env, value.data, value.length) : (*env)->NewByteArray(env, 0);
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_restBody(
    JNIEnv *env, jclass type, jlong response
) {
    (void)type;
    return bytes(env, bigip_rest_response_body(RESPONSE(response)));
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_restHeaders(
    JNIEnv *env, jclass type, jlong response
) {
    (void)type;
    const size_t count = bigip_rest_response_header_count(RESPONSE(response));
    if (count > INT_MAX / 2) {
        jni_throw(env, "java/lang/IllegalArgumentException", "too many REST headers for Java");
        return NULL;
    }
    jclass array_type = (*env)->FindClass(env, "[B");
    if (array_type == NULL) return NULL;
    jobjectArray result = (*env)->NewObjectArray(env, (jsize)(2 * count), array_type, NULL);
    if (result == NULL) return NULL;
    for (size_t i = 0; i < count; ++i) {
        bigip_rest_header header;
        if (!bigip_rest_response_header(RESPONSE(response), i, &header)) {
            jni_throw(env, "java/io/IOException", "missing native REST header");
            return NULL;
        }
        const bigip_bytes parts[] = {header.name, header.value};
        for (size_t part = 0; part < 2; ++part) {
            jbyteArray value = bytes(env, parts[part]);
            if (value == NULL || (*env)->ExceptionCheck(env)) return NULL;
            (*env)->SetObjectArrayElement(env, result, (jsize)(2 * i + part), value);
            (*env)->DeleteLocalRef(env, value);
            if ((*env)->ExceptionCheck(env)) return NULL;
        }
    }
    return result;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_freeRest(
    JNIEnv *env, jclass type, jlong response
) {
    (void)env;
    (void)type;
    bigip_rest_response_free(RESPONSE(response));
}

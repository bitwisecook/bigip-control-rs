// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "org_tcllsp_bigip_Endpoint_Native.h"
#include "../../c/bigip.h"

#include <stdlib.h>
#include <string.h>

static jbyteArray bytes(JNIEnv *env, const void *value, size_t size) {
    if (value == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray array = (*env)->NewByteArray(env, (jsize)size);
    if (array != NULL) (*env)->SetByteArrayRegion(env, array, 0, (jsize)size, value);
    return array;
}

static jbyteArray text(JNIEnv *env, const char *value) {
    return value == NULL ? NULL : bytes(env, value, strlen(value));
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Endpoint_00024Native_parse(
    JNIEnv *env, jclass type, jbyteArray source
) {
    const jsize length = (*env)->GetArrayLength(env, source);
    char *input = malloc((size_t)length + 1);
    if (input == NULL) {
        jclass exception = (*env)->FindClass(env, "java/lang/OutOfMemoryError");
        if (exception != NULL) (*env)->ThrowNew(env, exception, "BIG-IP destination");
        return NULL;
    }
    (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)input);
    if ((*env)->ExceptionCheck(env)) {
        free(input);
        return NULL;
    }
    input[length] = '\0';
    char *error = NULL;
    const bigip_endpoint *endpoint = bigip_endpoint_parse(input, &error);
    free(input);
    if (endpoint == NULL) {
        jmethodID invalid = (*env)->GetStaticMethodID(env, type, "invalid", "([B)V");
        if (invalid != NULL) {
            jbyteArray message = text(env, error);
            if (!(*env)->ExceptionCheck(env)) (*env)->CallStaticVoidMethod(env, type, invalid, message);
        }
        bigip_parse_error_free(error);
        return NULL;
    }
    jmethodID decode = (*env)->GetStaticMethodID(
        env, type, "decode", "([B[B[BJI[B)Lorg/tcllsp/bigip/Endpoint;");
    jobject result = NULL;
    if (decode != NULL) {
        const size_t width = endpoint->family == 4 ? 4 : 16;
        jbyteArray address = endpoint->family == 0 ? NULL : bytes(env, endpoint->ip_bytes, width);
        jbyteArray name = endpoint->family == 0 ? text(env, endpoint->address) : NULL;
        jbyteArray folder = text(env, endpoint->folder);
        jbyteArray spelling = text(env, endpoint->port_spelling);
        const jlong domain = endpoint->has_route_domain ? (jlong)endpoint->route_domain : -1;
        if (!(*env)->ExceptionCheck(env)) {
            result = (*env)->CallStaticObjectMethod(env, type, decode, name, address,
                                                   folder, domain, (jint)endpoint->port, spelling);
        }
    }
    bigip_endpoint_free(endpoint);
    return result;
}

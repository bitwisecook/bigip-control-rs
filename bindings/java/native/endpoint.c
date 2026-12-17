// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_model_Endpoint_Native.h"
#include "../../c/bigip.h"

#include "text.h"

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_model_Endpoint_00024Native_parse(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *input = jni_copy_text(env, source);
    if (input == NULL) return NULL;
    char *error = NULL;
    const bigip_endpoint *endpoint = bigip_endpoint_parse(input, &error);
    free(input);
    if (endpoint == NULL) {
        jmethodID invalid = (*env)->GetStaticMethodID(env, type, "invalid", "([B)V");
        if (invalid != NULL) {
            jbyteArray message = jni_text(env, error);
            if (!(*env)->ExceptionCheck(env)) (*env)->CallStaticVoidMethod(env, type, invalid, message);
        }
        bigip_parse_error_free(error);
        return NULL;
    }
    jmethodID decode = (*env)->GetStaticMethodID(
        env, type, "decode", "([B[B[BJI[B)Lio/github/bitwisecook/bigip/model/Endpoint;");
    jobject result = NULL;
    if (decode != NULL) {
        const size_t width = endpoint->family == 4 ? 4 : 16;
        jbyteArray address = endpoint->family == 0 ? NULL : jni_bytes(env, endpoint->ip_bytes, width);
        jbyteArray name = endpoint->family == 0 ? jni_text(env, endpoint->address) : NULL;
        jbyteArray folder = jni_text(env, endpoint->folder);
        jbyteArray spelling = jni_text(env, endpoint->port_spelling);
        const jlong domain = endpoint->has_route_domain ? (jlong)endpoint->route_domain : -1;
        if (!(*env)->ExceptionCheck(env)) {
            result = (*env)->CallStaticObjectMethod(env, type, decode, name, address,
                                                   folder, domain, (jint)endpoint->port, spelling);
        }
    }
    bigip_endpoint_free(endpoint);
    return result;
}

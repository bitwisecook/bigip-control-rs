// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_model_Endpoint_Native.h"
#include "io_github_bitwisecook_bigip_model_MonitorPolicy_Native.h"
#include "text.h"

/* Copies and frees an endpoint. */
static jobject take_endpoint(JNIEnv *env, jclass type, const bigip_endpoint *endpoint) {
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

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_model_Endpoint_00024Native_parse(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *input = jni_copy_text(env, source);
    if (input == NULL) return NULL;
    char *error = NULL;
    const bigip_endpoint *endpoint = bigip_endpoint_parse(input, &error);
    free(input);
    if (endpoint != NULL) return take_endpoint(env, type, endpoint);
    jni_throw(env, "java/lang/IllegalArgumentException", error);
    bigip_parse_error_free(error);
    return NULL;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_model_Endpoint_00024Native_poolMember(
    JNIEnv *env, jclass type, jbyteArray name, jbyteArray address
) {
    char *member = jni_copy_text(env, name);
    char *configured = member == NULL || address == NULL ? NULL : jni_copy_text(env, address);
    const bigip_endpoint *endpoint =
        (*env)->ExceptionCheck(env) ? NULL : bigip_pool_member_endpoint(member, configured);
    free(member);
    free(configured);
    return endpoint == NULL ? NULL : take_endpoint(env, type, endpoint);
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_model_MonitorPolicy_00024Native_parse(
    JNIEnv *env, jclass type, jbyteArray source, jintArray numbers
) {
    (void)type;
    char *input = jni_copy_text(env, source);
    if (input == NULL) return NULL;
    char *error = NULL;
    const bigip_monitor_policy *policy = bigip_monitor_policy_parse(input, &error);
    free(input);
    if (policy == NULL) {
        jni_throw(env, "java/lang/IllegalArgumentException", error);
        bigip_parse_error_free(error);
        return NULL;
    }
    jobjectArray monitors = jni_text_array(env, policy->monitor_count);
    for (size_t i = 0; i < policy->monitor_count; ++i) jni_set_text(env, monitors, i, policy->monitors[i]);
    const jint values[] = {(jint)policy->mode, policy->minimum > INT_MAX ? INT_MAX : (jint)policy->minimum};
    if (!(*env)->ExceptionCheck(env)) (*env)->SetIntArrayRegion(env, numbers, 0, 2, values);
    bigip_monitor_policy_free(policy);
    return monitors;
}

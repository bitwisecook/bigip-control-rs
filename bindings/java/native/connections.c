// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_profile_ConnectionSample_Native.h"
#include "statistics.h"

#define SAMPLE "io/github/bitwisecook/bigip/profile/ConnectionSample"
#define SOCKET_TYPE "L" SAMPLE "$NativeSocket;"

static jobject connection_socket(
    JNIEnv *env, jclass type, jmethodID constructor, const bigip_connection_endpoint *endpoint
) {
    if (endpoint->family == 0 || (*env)->ExceptionCheck(env)) return NULL;
    size_t length = endpoint->family == 4 ? 4 : 16;
    jbyteArray address = jni_bytes(env, endpoint->ip_bytes, length);
    if (address == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jlong domain = endpoint->has_route_domain ? (jlong)endpoint->route_domain : -1;
    jint port = endpoint->has_port ? (jint)endpoint->port : -1;
    return (*env)->NewObject(env, type, constructor, address, domain, port);
}

static jobject connection_row(
    JNIEnv *env, jclass type, jmethodID constructor, jclass socket, jmethodID socket_constructor,
    const bigip_connection_row *row
) {
    jobject client = connection_socket(env, socket, socket_constructor, &row->client);
    jobject listener = connection_socket(env, socket, socket_constructor, &row->listener);
    jobject appliance = connection_socket(env, socket, socket_constructor, &row->appliance);
    jobject origin = connection_socket(env, socket, socket_constructor, &row->origin);
    if (client == NULL || listener == NULL || (*env)->ExceptionCheck(env)) return NULL;
    const bigip_optional_counter counters[] = {
        row->client_leg.bytes_received, row->client_leg.bytes_sent,
        row->client_leg.packets_received, row->client_leg.packets_sent,
        row->origin_leg.bytes_received, row->origin_leg.bytes_sent,
        row->origin_leg.packets_received, row->origin_leg.packets_sent,
        row->idle_seconds, row->tmm,
    };
    jlongArray values = counter_array(env, counters, sizeof(counters) / sizeof(*counters));
    if (values == NULL) return NULL;
    jbyteArray slot = row->has_slot ? optional_text(env, row->slot) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    jint protocol = row->ip_protocol.present ? (jint)row->ip_protocol.value : -1;
    return (*env)->NewObject(env, type, constructor, client, listener, appliance, origin, protocol, values, slot);
}

static jobjectArray connection_rows(JNIEnv *env, const bigip_connection_sample *sample, size_t count) {
    jclass socket = (*env)->FindClass(env, SAMPLE "$NativeSocket");
    if (socket == NULL) return NULL;
    jmethodID socket_constructor = (*env)->GetMethodID(env, socket, "<init>", "([BJI)V");
    if (socket_constructor == NULL) return NULL;
    jclass row = (*env)->FindClass(env, SAMPLE "$NativeRow");
    if (row == NULL) return NULL;
    jmethodID row_constructor = (*env)->GetMethodID(env, row, "<init>",
        "(" SOCKET_TYPE SOCKET_TYPE SOCKET_TYPE SOCKET_TYPE "I[J[B)V");
    if (row_constructor == NULL) return NULL;
    jobjectArray rows = (*env)->NewObjectArray(env, (jsize)count, row, NULL);
    if (rows == NULL) return NULL;
    for (size_t index = 0; index < count; ++index) {
        bigip_connection_row fields;
        if (!bigip_connection_sample_row(sample, index, &fields)) {
            jni_throw(env, "java/lang/IllegalStateException", "Invalid BIG-IP connection index");
            return NULL;
        }
        if ((*env)->PushLocalFrame(env, 16) < 0) return NULL;
        jobject result = connection_row(env, row, row_constructor, socket, socket_constructor, &fields);
        if (result != NULL) (*env)->SetObjectArrayElement(env, rows, (jsize)index, result);
        (*env)->PopLocalFrame(env, NULL);
        if (result == NULL || (*env)->ExceptionCheck(env)) return NULL;
    }
    return rows;
}

static jobject sample_result(JNIEnv *env, const bigip_connection_sample *sample) {
    bigip_connection_info info;
    if (!bigip_connection_sample_info(sample, &info) || info.count > INT_MAX) {
        jni_throw(env, "java/lang/IllegalStateException", "Invalid BIG-IP connection count");
        return NULL;
    }
    jclass result = (*env)->FindClass(env, SAMPLE "$NativeSample");
    if (result == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, result, "<init>",
        "([B[B[BI[B[L" SAMPLE "$NativeRow;)V");
    if (constructor == NULL) return NULL;
    jbyteArray member = optional_text(env, info.device.member);
    if (member == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray version = optional_text(env, info.device.version);
    if (version == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray build = optional_text(env, info.device.build);
    if (build == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray warning = info.has_warning ? optional_text(env, info.warning) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    jobjectArray rows = connection_rows(env, sample, info.count);
    if (rows == NULL) return NULL;
    return (*env)->NewObject(env, result, constructor, member, version, build, (jint)info.listener_port, warning, rows);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_profile_ConnectionSample_00024Native_sample(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jint port, jlong call
) {
    (void)type;
    bigip_connection_sample *sample = NULL;
    bigip_error *error = NULL;
    if (bigip_driver_sample_connections(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                        (uint16_t)port, CALL(call), &sample, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jobject result = sample_result(env, sample);
    bigip_connection_sample_free(sample);
    return result;
}

// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_profile_RuleTiming_Native.h"
#include "statistics.h"

static jobject timing_result(JNIEnv *env, const bigip_rule_timing *timing) {
    size_t count = bigip_rule_timing_event_count(timing);
    if (count > INT_MAX) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Too many BIG-IP timing rows");
        return NULL;
    }
    jclass result = (*env)->FindClass(env, "io/github/bitwisecook/bigip/profile/RuleTiming$NativeTiming");
    if (result == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, result, "<init>", "([J[[B[[J[B)V");
    if (constructor == NULL) return NULL;
    jclass byte_array = (*env)->FindClass(env, "[B");
    if (byte_array == NULL) return NULL;
    jclass long_array = (*env)->FindClass(env, "[J");
    if (long_array == NULL) return NULL;
    jobjectArray names = (*env)->NewObjectArray(env, (jsize)count, byte_array, NULL);
    if (names == NULL) return NULL;
    jobjectArray counters = (*env)->NewObjectArray(env, (jsize)count, long_array, NULL);
    if (counters == NULL) return NULL;
    bigip_optional_counter generation = bigip_rule_timing_generation(timing);
    jlongArray revision = counter_array(env, &generation, 1);
    if (revision == NULL) return NULL;
    bigip_bytes warning;
    jbyteArray message = bigip_rule_timing_warning(timing, &warning) ? optional_text(env, warning) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    for (size_t i = 0; i < count; ++i) {
        bigip_timing_event row;
        if (!bigip_rule_timing_event(timing, i, &row)) {
            jni_throw(env, "java/lang/IllegalStateException", "Invalid BIG-IP timing row index");
            return NULL;
        }
        const bigip_optional_counter fields[] = {row.priority, row.executions, row.failures, row.aborts,
            row.min_cycles, row.avg_cycles, row.max_cycles};
        jbyteArray name = jni_bytes(env, row.event.data, row.event.length);
        if (name == NULL) return NULL;
        jlongArray values = counter_array(env, fields, sizeof(fields) / sizeof(*fields));
        if (values == NULL) return NULL;
        (*env)->SetObjectArrayElement(env, names, (jsize)i, name);
        if (!(*env)->ExceptionCheck(env)) (*env)->SetObjectArrayElement(env, counters, (jsize)i, values);
        (*env)->DeleteLocalRef(env, name);
        (*env)->DeleteLocalRef(env, values);
        if ((*env)->ExceptionCheck(env)) return NULL;
    }
    return (*env)->NewObject(env, result, constructor, revision, names, counters, message);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_profile_RuleTiming_00024Native_parse(
    JNIEnv *env, jclass type, jbyteArray rule, jbyteArray document
) {
    char *path = jni_copy_text(env, rule);
    if (path == NULL) return NULL;
    jsize length = (*env)->GetArrayLength(env, document);
    jbyte *data = length == 0 ? NULL : (*env)->GetByteArrayElements(env, document, NULL);
    if (length != 0 && data == NULL) {
        free(path);
        return NULL;
    }
    char *error = NULL;
    const bigip_rule_timing *timing = bigip_parse_rule_timing(path,
        (bigip_bytes){(const uint8_t *)data, (size_t)length}, &error);
    if (data != NULL) (*env)->ReleaseByteArrayElements(env, document, data, JNI_ABORT);
    free(path);
    if (timing == NULL) {
        jni_fail(env, type, error);
        return NULL;
    }
    jobject result = timing_result(env, timing);
    bigip_rule_timing_free(timing);
    return result;
}

static jobject sample_result(JNIEnv *env, const bigip_timing_sample *sample) {
    bigip_timing_device identity;
    if (!bigip_timing_sample_device(sample, &identity)) {
        jni_throw(env, "java/lang/IllegalStateException", "Missing timing device identity");
        return NULL;
    }
    jclass result = (*env)->FindClass(env, "io/github/bitwisecook/bigip/profile/RuleTiming$NativeSample");
    if (result == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, result, "<init>",
        "([B[B[BLio/github/bitwisecook/bigip/profile/RuleTiming$NativeTiming;)V");
    if (constructor == NULL) return NULL;
    jbyteArray member = jni_bytes(env, identity.member.data, identity.member.length);
    if (member == NULL) return NULL;
    jbyteArray version = jni_bytes(env, identity.version.data, identity.version.length);
    if (version == NULL) return NULL;
    jbyteArray build = jni_bytes(env, identity.build.data, identity.build.length);
    if (build == NULL) return NULL;
    jobject timing = timing_result(env, bigip_timing_sample_rule(sample));
    if (timing == NULL) return NULL;
    return (*env)->NewObject(env, result, constructor, member, version, build, timing);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_profile_RuleTiming_00024Native_sample(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jbyteArray rule, jlong call
) {
    (void)type;
    char *path = jni_copy_text(env, rule);
    if (path == NULL) return NULL;
    bigip_timing_sample *sample = NULL;
    bigip_error *error = NULL;
    jobject result = NULL;
    if (bigip_driver_sample_rule_timing(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                        path, CALL(call), &sample, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else {
        result = sample_result(env, sample);
    }
    free(path);
    bigip_timing_sample_free(sample);
    return result;
}

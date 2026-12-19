// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"
#include "callback.h"

// Profiles.

/* Gives a request to the driver of the program. Every failure is "no answer". */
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

JNIEXPORT jlong NATIVE(profilesNew)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_profiles *profiles = bigip_profiles_new();
    if (profiles == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP profiles");
    return HANDLE(profiles);
}

JNIEXPORT void NATIVE(profilesFree)(JNIEnv *env, jclass type, jlong profiles) {
    (void)env;
    (void)type;
    bigip_profiles_free(POINTER(bigip_profiles, profiles));
}

JNIEXPORT void NATIVE(profilesAddFixture)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority,
                                         jlong fixture) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_error *error = NULL;
    if (name != NULL && bigip_profiles_add_fixture(POINTER(bigip_profiles, profiles), name,
                                                   POINTER(bigip_fixture_device, fixture), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(name);
}

JNIEXPORT void NATIVE(profilesAddDriver)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority,
                                        jobject registration, jboolean verifies) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    java_callback *callback = name == NULL ? NULL
        : make_callback(env, "send", "(Ljava/lang/Object;J[[B)Z", registration);
    if (callback == NULL) {
        free(name);
        return;
    }
    char *message = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, callback, release_callback, &message);
    if (driver == NULL) {
        release_callback(callback);
        fail_with(env, message);
        free(name);
        return;
    }
    bigip_rest_driver_set_verifies_tls(driver, verifies == JNI_TRUE);
    bigip_error *error = NULL;
    if (bigip_profiles_add_driver(POINTER(bigip_profiles, profiles), name, driver, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    bigip_rest_driver_free(driver); // the profiles keep their own copy
    free(name);
}

JNIEXPORT void NATIVE(profilesAddArchive)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority,
                                         jbyteArray name, jbyteArray content) {
    (void)type;
    char *place = jni_copy_text(env, authority);
    char *file = place == NULL ? NULL : jni_copy_text(env, name);
    jbyte *bytes = file == NULL ? NULL : (*env)->GetByteArrayElements(env, content, NULL);
    if (bytes != NULL) {
        const bigip_bytes data = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, content)};
        bigip_error *error = NULL;
        const bigip_result result = bigip_profiles_add_archive(POINTER(bigip_profiles, profiles), place, file,
                                                               data, &error);
        (*env)->ReleaseByteArrayElements(env, content, bytes, JNI_ABORT);
        if (result != BIGIP_SUCCEEDED) throw_error(env, error);
    }
    free(place);
    free(file);
}

JNIEXPORT jlong NATIVE(profileFixture)(JNIEnv *env, jclass type, jlong fixture) {
    (void)type;
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    if (bigip_profile_fixture(POINTER(bigip_fixture_device, fixture), &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(profile);
}

JNIEXPORT jlong NATIVE(profileFixtureTmsh)(JNIEnv *env, jclass type, jlong fixture) {
    (void)type;
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    if (bigip_profile_fixture_tmsh(POINTER(bigip_fixture_device, fixture), &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(profile);
}

JNIEXPORT jlong NATIVE(profileDriver)(JNIEnv *env, jclass type, jobject registration, jboolean verifies) {
    (void)type;
    java_callback *callback = make_callback(env, "send", "(Ljava/lang/Object;J[[B)Z", registration);
    if (callback == NULL) return 0;
    char *message = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, callback, release_callback, &message);
    if (driver == NULL) {
        release_callback(callback);
        fail_with(env, message);
        return 0;
    }
    bigip_rest_driver_set_verifies_tls(driver, verifies == JNI_TRUE);
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    if (bigip_profile_driver(driver, &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        profile = NULL;
    }
    bigip_rest_driver_free(driver); // the profile keeps its own copy
    return HANDLE(profile);
}

JNIEXPORT jlong NATIVE(profileOrdered)(JNIEnv *env, jclass type, jlongArray parts) {
    (void)type;
    const jsize count = (*env)->GetArrayLength(env, parts);
    jlong *values = count == 0 ? NULL : (*env)->GetLongArrayElements(env, parts, NULL);
    if (count != 0 && values == NULL) return 0;
    const bigip_profile **pointers = count == 0 ? NULL : calloc((size_t)count, sizeof(*pointers));
    if (count != 0 && pointers == NULL) {
        (*env)->ReleaseLongArrayElements(env, parts, values, JNI_ABORT);
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP profiles");
        return 0;
    }
    for (jsize i = 0; i < count; ++i) pointers[i] = POINTER(const bigip_profile, values[i]);
    if (values != NULL) (*env)->ReleaseLongArrayElements(env, parts, values, JNI_ABORT);
    static const bigip_profile *const none[1] = {NULL};
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    // An empty list gives a valid array: the open refuses it with bigip.profile.drivers.
    if (bigip_profile_ordered(count == 0 ? none : pointers, (size_t)count, &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        profile = NULL;
    }
    free(pointers);
    return HANDLE(profile);
}

JNIEXPORT void NATIVE(profileFree)(JNIEnv *env, jclass type, jlong profile) {
    (void)env;
    (void)type;
    bigip_profile_free(POINTER(bigip_profile, profile));
}

JNIEXPORT void NATIVE(profilesAdd)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority, jlong profile) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_error *error = NULL;
    if (name != NULL && bigip_profiles_add(POINTER(bigip_profiles, profiles), name,
                                           POINTER(const bigip_profile, profile), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(name);
}

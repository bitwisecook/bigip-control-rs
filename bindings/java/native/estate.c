// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Estate_Native.h"
#include "plan-object.h"

#define ESTATE "io/github/bitwisecook/bigip/adaptor/Estate"

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_check(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *bytes = jni_copy_text(env, source);
    if (bytes == NULL) return 0;
    bigip_bytes document = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, source)};
    char *error = NULL;
    const bigip_fixture_check *check = bigip_fixture_preflight(document, &error);
    free(bytes);
    if (check == NULL) jni_fail(env, type, error);
    return (jlong)(intptr_t)check;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_freeCheck(
    JNIEnv *env, jclass type, jlong check
) {
    (void)env;
    (void)type;
    bigip_fixture_check_free((const bigip_fixture_check *)(intptr_t)check);
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_blockerCount(
    JNIEnv *env, jclass type, jlong check
) {
    (void)type;
    size_t count;
    if (!valid_plan_view(env, bigip_fixture_blocker_count((const bigip_fixture_check *)(intptr_t)check, &count)
                             && count <= INT_MAX)) return 0;
    return (jint)count;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_blocker(
    JNIEnv *env, jclass type, jlong check, jint index
) {
    bigip_fixture_blocker blocker;
    if (!valid_plan_view(env, bigip_fixture_blocker_at((const bigip_fixture_check *)(intptr_t)check, (size_t)index,
                                                     &blocker))) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decodeBlocker", "(" IDENTITY "[B)L" ESTATE "$Blocker;");
    if (decode == NULL) return NULL;
    jbyteArray reason = plan_text(env, blocker.reason);
    if (reason == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jobject object = blocker.has_object ? plan_identity(env, &blocker.object) : NULL;
    if ((blocker.has_object && object == NULL) || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, object, reason);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_start(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *bytes = jni_copy_text(env, source);
    if (bytes == NULL) return 0;
    bigip_bytes document = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, source)};
    char *error = NULL;
    const bigip_fixture_outcome *outcome = bigip_fixture_rehearse(document, &error);
    free(bytes);
    if (outcome == NULL) jni_fail(env, type, error);
    return (jlong)(intptr_t)outcome;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_freeOutcome(
    JNIEnv *env, jclass type, jlong outcome
) {
    (void)env;
    (void)type;
    bigip_fixture_outcome_free((const bigip_fixture_outcome *)(intptr_t)outcome);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_info(
    JNIEnv *env, jclass type, jlong outcome
) {
    bigip_fixture_info info;
    if (!valid_plan_view(env, bigip_fixture_outcome_info((const bigip_fixture_outcome *)(intptr_t)outcome, &info) &&
                         info.write_count <= INT_MAX && info.pending_count <= INT_MAX &&
                         info.observation_count <= INT_MAX)) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decodeInfo", "(I[BIII)L" ESTATE "$Info;");
    if (decode == NULL) return NULL;
    jbyteArray failure = info.failure.length ? plan_text(env, info.failure) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, (jint)info.mode, failure,
                                         (jint)info.write_count, (jint)info.pending_count, (jint)info.observation_count);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_write(
    JNIEnv *env, jclass type, jlong outcome, jint index
) {
    (void)type;
    bigip_fixture_receipt write;
    if (!valid_plan_view(env, bigip_fixture_write_at((const bigip_fixture_outcome *)(intptr_t)outcome, (size_t)index,
                                                   &write))) return NULL;
    jclass receipt = (*env)->FindClass(env, ESTATE "$Receipt");
    if (receipt == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, receipt, "<init>", "(" IDENTITY "ZZ)V");
    if (constructor == NULL) return NULL;
    jobject object = plan_identity(env, &write.object);
    if (object == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->NewObject(env, receipt, constructor, object, (jboolean)write.restoring, (jboolean)write.applied);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_pending(
    JNIEnv *env, jclass type, jlong outcome, jint index
) {
    (void)type;
    bigip_plan_object object;
    if (!valid_plan_view(env, bigip_fixture_pending_at((const bigip_fixture_outcome *)(intptr_t)outcome,
                                                     (size_t)index, &object))) return NULL;
    return plan_identity(env, &object);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_observation(
    JNIEnv *env, jclass type, jlong outcome, jint index
) {
    bigip_fixture_observation value;
    if (!valid_plan_view(env, bigip_fixture_observation_at((const bigip_fixture_outcome *)(intptr_t)outcome,
                                                         (size_t)index, &value))) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decodeObservation",
                                               "(" IDENTITY "I[B[BZ[B)L" ESTATE "$Observation;");
    if (decode == NULL) return NULL;
    jobject object = plan_identity(env, &value.object);
    if (object == NULL || (*env)->ExceptionCheck(env)) return NULL;
    const bool present = value.state == BIGIP_READ_PRESENT;
    jbyteArray revision = present || value.state == BIGIP_READ_VERSIONED_ABSENT ? plan_text(env, value.revision) : NULL;
    jbyteArray owner = value.has_owner ? plan_text(env, value.owner) : NULL;
    jbyteArray configuration = present ? plan_text(env, value.configuration_json) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, object, (jint)value.state, revision, owner,
                                         (jboolean)value.restorable, configuration);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_preview(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *bytes = jni_copy_text(env, source);
    if (bytes == NULL) return 0;
    bigip_bytes document = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, source)};
    char *error = NULL;
    const bigip_estate_preview *preview = bigip_fixture_preview(document, &error);
    free(bytes);
    if (preview == NULL) jni_fail(env, type, error);
    return (jlong)(intptr_t)preview;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_freePreview(
    JNIEnv *env, jclass type, jlong preview
) {
    (void)env;
    (void)type;
    bigip_fixture_preview_free((const bigip_estate_preview *)(intptr_t)preview);
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_previewCount(
    JNIEnv *env, jclass type, jlong preview
) {
    (void)type;
    size_t count;
    if (!valid_plan_view(env, bigip_fixture_preview_count((const bigip_estate_preview *)(intptr_t)preview, &count)
                             && count <= INT_MAX)) return 0;
    return (jint)count;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_previewStep(
    JNIEnv *env, jclass type, jlong preview, jint index
) {
    bigip_preview_step step;
    if (!valid_plan_view(env, bigip_fixture_preview_at((const bigip_estate_preview *)(intptr_t)preview, (size_t)index, &step)
                             && step.requires_count <= INT_MAX)) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decodeStep", "(" IDENTITY "IZI[B)L" ESTATE "$StepInfo;");
    if (decode == NULL) return NULL;
    jobject object = plan_identity(env, &step.object);
    if (object == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray reason = step.reason.length ? plan_text(env, step.reason) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, object, (jint)step.action,
                                         (jboolean)step.activation, (jint)step.requires_count, reason);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_previewDependency(
    JNIEnv *env, jclass type, jlong preview, jint step, jint index
) {
    (void)type;
    bigip_plan_object object;
    if (!valid_plan_view(env, bigip_fixture_preview_dependency_at((const bigip_estate_preview *)(intptr_t)preview,
                                                                 (size_t)step, (size_t)index, &object))) return NULL;
    return plan_identity(env, &object);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_previewReaders(
    JNIEnv *env, jclass type, jbyteArray source, jobjectArray names, jlongArray sessions, jlongArray archives
) {
    char *bytes = jni_copy_text(env, source);
    if (bytes == NULL) return 0;
    const jsize count = (*env)->GetArrayLength(env, names);
    bigip_estate_reader *readers = calloc(count == 0 ? 1 : (size_t)count, sizeof(*readers));
    if (readers == NULL) {
        free(bytes);
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP estate readers");
        return 0;
    }
    const bigip_estate_preview *preview = NULL;
    jsize read = 0;
    while (read < count) {
        jlong session, archive;
        (*env)->GetLongArrayRegion(env, sessions, read, 1, &session);
        if ((*env)->ExceptionCheck(env)) break;
        (*env)->GetLongArrayRegion(env, archives, read, 1, &archive);
        if ((*env)->ExceptionCheck(env)) break;
        jbyteArray name = (*env)->GetObjectArrayElement(env, names, read);
        if (name == NULL) break;
        size_t length = (size_t)(*env)->GetArrayLength(env, name);
        char *authority = jni_copy_text(env, name);
        (*env)->DeleteLocalRef(env, name);
        if (authority == NULL) break;
        readers[read++] = (bigip_estate_reader){
            {(const uint8_t *)authority, length},
            (const bigip_session *)(intptr_t)session,
            (const bigip_archive *)(intptr_t)archive
        };
    }
    if (read == count) {
        const bigip_bytes document = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, source)};
        char *error = NULL;
        preview = bigip_estate_preview_readers(document, readers, (size_t)count, &error);
        if (preview == NULL) jni_fail(env, type, error);
    } else if (!(*env)->ExceptionCheck(env)) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid estate reader authority");
    }
    while (read > 0) free((void *)readers[--read].authority.data);
    free(readers);
    free(bytes);
    return (jlong)(intptr_t)preview;
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_diagnosticCount(
    JNIEnv *env, jclass type, jlong preview
) {
    (void)type;
    size_t count;
    if (!valid_plan_view(env, bigip_estate_preview_diagnostic_count(
            (const bigip_estate_preview *)(intptr_t)preview, &count) && count <= INT_MAX)) return 0;
    return (jint)count;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_diagnostic(
    JNIEnv *env, jclass type, jlong preview, jint index
) {
    bigip_preview_diagnostic value;
    if (!valid_plan_view(env, bigip_estate_preview_diagnostic_at(
            (const bigip_estate_preview *)(intptr_t)preview, (size_t)index, &value))) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decodeDiagnostic",
                                               "(" IDENTITY "[B[B[B)L" ESTATE "$ReadDiagnostic;");
    if (decode == NULL) return NULL;
    jobject object = plan_identity(env, &value.object);
    if (object == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray message = plan_text(env, value.message);
    if (message == NULL) return NULL;
    jbyteArray classification = value.classification.length ? plan_text(env, value.classification) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    jbyteArray delivery = value.delivery.length ? plan_text(env, value.delivery) : NULL;
    if ((*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, object, message, classification, delivery);
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Estate_00024Native_secrets(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *bytes = jni_copy_text(env, source);
    if (bytes == NULL) return NULL;
    bigip_bytes manifest = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, source)};
    char *error = NULL;
    const bigip_estate_secrets *secrets = bigip_estate_secrets_new(manifest, &error);
    free(bytes);
    if (secrets == NULL) {
        jni_fail(env, type, error);
        return NULL;
    }
    size_t count = 0;
    bigip_estate_secret item;
    while (bigip_estate_secret_at(secrets, count, &item)) ++count;
    jobjectArray output = jni_text_array(env, 4 * count + 1);
    jni_set_text(env, output, 0, bigip_estate_secrets_application(secrets));
    for (size_t i = 0; i < count && bigip_estate_secret_at(secrets, i, &item); ++i) {
        const char *fields[] = {item.authority, item.token.secret, item.token.source, item.token.version};
        for (size_t j = 0; j < 4; ++j) jni_set_text(env, output, 4 * i + j + 1, fields[j]);
    }
    bigip_estate_secrets_free(secrets);
    return output;
}

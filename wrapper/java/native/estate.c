// SPDX-License-Identifier: MIT

#include "org_tcllsp_bigip_Estate_Native.h"
#include "plan-object.h"

#define ESTATE "org/tcllsp/bigip/Estate"

JNIEXPORT jlong JNICALL Java_org_tcllsp_bigip_Estate_00024Native_check(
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

JNIEXPORT void JNICALL Java_org_tcllsp_bigip_Estate_00024Native_freeCheck(
    JNIEnv *env, jclass type, jlong check
) {
    (void)env;
    (void)type;
    bigip_fixture_check_free((const bigip_fixture_check *)(intptr_t)check);
}

JNIEXPORT jint JNICALL Java_org_tcllsp_bigip_Estate_00024Native_blockerCount(
    JNIEnv *env, jclass type, jlong check
) {
    (void)type;
    size_t count;
    if (!valid_plan_view(env, bigip_fixture_blocker_count((const bigip_fixture_check *)(intptr_t)check, &count)
                             && count <= INT_MAX)) return 0;
    return (jint)count;
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_blocker(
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

JNIEXPORT jlong JNICALL Java_org_tcllsp_bigip_Estate_00024Native_start(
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

JNIEXPORT void JNICALL Java_org_tcllsp_bigip_Estate_00024Native_freeOutcome(
    JNIEnv *env, jclass type, jlong outcome
) {
    (void)env;
    (void)type;
    bigip_fixture_outcome_free((const bigip_fixture_outcome *)(intptr_t)outcome);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_info(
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

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_write(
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

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_pending(
    JNIEnv *env, jclass type, jlong outcome, jint index
) {
    (void)type;
    bigip_plan_object object;
    if (!valid_plan_view(env, bigip_fixture_pending_at((const bigip_fixture_outcome *)(intptr_t)outcome,
                                                     (size_t)index, &object))) return NULL;
    return plan_identity(env, &object);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_observation(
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

JNIEXPORT jlong JNICALL Java_org_tcllsp_bigip_Estate_00024Native_preview(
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

JNIEXPORT void JNICALL Java_org_tcllsp_bigip_Estate_00024Native_freePreview(
    JNIEnv *env, jclass type, jlong preview
) {
    (void)env;
    (void)type;
    bigip_fixture_preview_free((const bigip_estate_preview *)(intptr_t)preview);
}

JNIEXPORT jint JNICALL Java_org_tcllsp_bigip_Estate_00024Native_previewCount(
    JNIEnv *env, jclass type, jlong preview
) {
    (void)type;
    size_t count;
    if (!valid_plan_view(env, bigip_fixture_preview_count((const bigip_estate_preview *)(intptr_t)preview, &count)
                             && count <= INT_MAX)) return 0;
    return (jint)count;
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_previewStep(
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

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Estate_00024Native_previewDependency(
    JNIEnv *env, jclass type, jlong preview, jint step, jint index
) {
    (void)type;
    bigip_plan_object object;
    if (!valid_plan_view(env, bigip_fixture_preview_dependency_at((const bigip_estate_preview *)(intptr_t)preview,
                                                                 (size_t)step, (size_t)index, &object))) return NULL;
    return plan_identity(env, &object);
}

// SPDX-License-Identifier: MIT

#include "org_tcllsp_bigip_Application_Native.h"
#include "text.h"

#define APPLICATION "org/tcllsp/bigip/Application"
#define IDENTITY "L" APPLICATION "$ObjectIdentity;"

static jbyteArray plan_text(JNIEnv *env, bigip_bytes text) {
    return jni_bytes(env, text.length ? text.data : (const uint8_t *)"", text.length);
}

static bool valid_view(JNIEnv *env, bool valid) {
    if (!valid) jni_throw(env, "java/lang/IllegalStateException", "Invalid native release plan view");
    return valid;
}

static jobject plan_identity(JNIEnv *env, jclass type, const bigip_plan_object *object) {
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "identity", "([B[BI[B)" IDENTITY);
    if (decode == NULL) return NULL;
    jbyteArray authority = plan_text(env, object->authority);
    jbyteArray partition = plan_text(env, object->partition);
    jbyteArray name = plan_text(env, object->name);
    if (authority == NULL || partition == NULL || name == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, authority, partition, (jint)object->kind, name);
}

JNIEXPORT jlong JNICALL Java_org_tcllsp_bigip_Application_00024Native_open(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *bytes = jni_copy_text(env, source);
    if (bytes == NULL) return 0;
    bigip_bytes document = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, source)};
    char *error = NULL;
    const bigip_release_plan *plan = bigip_plan_release(document, &error);
    free(bytes);
    if (plan == NULL) jni_fail(env, type, error);
    return (jlong)(intptr_t)plan;
}

JNIEXPORT void JNICALL Java_org_tcllsp_bigip_Application_00024Native_free(
    JNIEnv *env, jclass type, jlong plan
) {
    (void)env;
    (void)type;
    bigip_release_plan_free((const bigip_release_plan *)(intptr_t)plan);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Application_00024Native_info(
    JNIEnv *env, jclass type, jlong plan
) {
    bigip_release_info info;
    if (!valid_view(env, bigip_release_plan_info((const bigip_release_plan *)(intptr_t)plan, &info) &&
                         info.stage_count <= INT_MAX)) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "planInfo", "([B[B[BI)L" APPLICATION "$PlanInfo;");
    if (decode == NULL) return NULL;
    jbyteArray application = plan_text(env, info.application);
    jbyteArray blue = plan_text(env, info.blue_revision);
    jbyteArray green = plan_text(env, info.green_revision);
    if (application == NULL || blue == NULL || green == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, application, blue, green, (jint)info.stage_count);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Application_00024Native_stage(
    JNIEnv *env, jclass type, jlong plan, jint index
) {
    bigip_release_stage stage;
    if (!valid_view(env, bigip_release_stage_at((const bigip_release_plan *)(intptr_t)plan, (size_t)index, &stage) &&
                         stage.number <= INT_MAX && stage.allocation_count <= INT_MAX && stage.step_count <= INT_MAX)) {
        return NULL;
    }
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "stageInfo", "(IZ[BII)L" APPLICATION "$StageInfo;");
    if (decode == NULL) return NULL;
    jbyteArray revision = plan_text(env, stage.estate_revision);
    if (revision == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, (jint)stage.number, (jboolean)stage.promotion,
                                         revision, (jint)stage.allocation_count, (jint)stage.step_count);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Application_00024Native_allocation(
    JNIEnv *env, jclass type, jlong plan, jint stage, jint index
) {
    bigip_release_allocation allocation;
    if (!valid_view(env, bigip_release_allocation_at((const bigip_release_plan *)(intptr_t)plan, (size_t)stage,
                  (size_t)index, &allocation) && allocation.before_count <= INT_MAX && allocation.after_count <= INT_MAX)) {
        return NULL;
    }
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "allocationInfo", "([B" IDENTITY "II)L" APPLICATION "$AllocationInfo;");
    if (decode == NULL) return NULL;
    jbyteArray site = plan_text(env, allocation.site);
    if (site == NULL || (*env)->ExceptionCheck(env)) return NULL;
    jobject ingress = plan_identity(env, type, &allocation.ingress);
    if (ingress == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, site, ingress,
                                         (jint)allocation.before_count, (jint)allocation.after_count);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Application_00024Native_target(
    JNIEnv *env, jclass type, jlong plan, jint stage, jint allocation, jboolean after, jint index
) {
    bigip_release_target target;
    if (!valid_view(env, bigip_release_target_at((const bigip_release_plan *)(intptr_t)plan, (size_t)stage,
                         (size_t)allocation, after != JNI_FALSE, (size_t)index, &target))) return NULL;
    jclass result = (*env)->FindClass(env, APPLICATION "$WeightedTarget");
    if (result == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, result, "<init>", "(" IDENTITY "I)V");
    if (constructor == NULL) return NULL;
    jobject object = plan_identity(env, type, &target.object);
    if (object == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->NewObject(env, result, constructor, object, (jint)target.basis_points);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Application_00024Native_step(
    JNIEnv *env, jclass type, jlong plan, jint stage, jint index
) {
    bigip_release_step step;
    if (!valid_view(env, bigip_release_step_at((const bigip_release_plan *)(intptr_t)plan, (size_t)stage,
                         (size_t)index, &step) && step.requires_count <= INT_MAX)) return NULL;
    jclass result = (*env)->FindClass(env, APPLICATION "$StepInfo");
    if (result == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, result, "<init>", "(" IDENTITY "ZI)V");
    if (constructor == NULL) return NULL;
    jobject object = plan_identity(env, type, &step.object);
    if (object == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->NewObject(env, result, constructor, object, (jboolean)step.activation, (jint)step.requires_count);
}

JNIEXPORT jobject JNICALL Java_org_tcllsp_bigip_Application_00024Native_dependency(
    JNIEnv *env, jclass type, jlong plan, jint stage, jint step, jint index
) {
    bigip_plan_object dependency;
    if (!valid_view(env, bigip_release_dependency_at((const bigip_release_plan *)(intptr_t)plan, (size_t)stage,
                         (size_t)step, (size_t)index, &dependency))) return NULL;
    return plan_identity(env, type, &dependency);
}

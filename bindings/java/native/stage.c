// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

JNIEXPORT jlong NATIVE(estateOpen)(JNIEnv *env, jclass type, jlong adaptor) {
    (void)type;
    bigip_estate *estate = NULL;
    bigip_error *error = NULL;
    if (bigip_estate_open(POINTER(const bigip_adaptor, adaptor), NULL, 0, &estate, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
    return HANDLE(estate);
}

JNIEXPORT void NATIVE(estateFree)(JNIEnv *env, jclass type, jlong estate) {
    (void)env;
    (void)type;
    bigip_estate_free(POINTER(bigip_estate, estate));
}

JNIEXPORT jlong NATIVE(estateStage)(JNIEnv *env, jclass type, jlong estate, jbyteArray release,
                                    jbyteArray name, jobjectArray authorities, jbyteArray policy) {
    (void)type;
    arena memory = {0};
    const char *release_text = arena_text(env, &memory, release);
    const char *name_text = arena_text(env, &memory, name);
    size_t count = 0;
    const char **names = arena_texts(env, &memory, authorities, &count);
    const char *policy_text = arena_text(env, &memory, policy);
    bigip_estate_tx *stage = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) &&
        bigip_estate_transaction(POINTER(const bigip_estate, estate), release_text, name_text, names,
                                count, policy_text, &stage, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
    arena_free(&memory);
    return HANDLE(stage);
}

JNIEXPORT void NATIVE(estateStageFree)(JNIEnv *env, jclass type, jlong stage) {
    (void)env;
    (void)type;
    bigip_estate_transaction_free(POINTER(bigip_estate_tx, stage));
}

JNIEXPORT jbyteArray NATIVE(estateStageId)(JNIEnv *env, jclass type, jlong stage) {
    (void)type;
    return jni_text(env, bigip_estate_transaction_id(POINTER(const bigip_estate_tx, stage)));
}

JNIEXPORT void NATIVE(estateStageUseDraft)(JNIEnv *env, jclass type, jlong stage, jlong draft) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_estate_transaction_use_draft(POINTER(bigip_estate_tx, stage),
                                         POINTER(const bigip_transaction, draft), &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
}

static jbyteArray stage_json(JNIEnv *env, bigip_result result, char *json, bigip_error *error) {
    if (result != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray bytes = jni_text(env, json);
    bigip_text_free(json);
    return bytes;
}

JNIEXPORT jbyteArray NATIVE(estateStagePreview)(JNIEnv *env, jclass type, jlong stage, jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_estate_transaction_preview(POINTER(bigip_estate_tx, stage),
                                                               CALL(call), &json, &error);
    return stage_json(env, result, json, error);
}

JNIEXPORT jlong NATIVE(estateStagePrepare)(JNIEnv *env, jclass type, jlong stage, jlong call) {
    (void)type;
    bigip_prepared_estate *prepared = NULL;
    bigip_error *error = NULL;
    if (bigip_estate_transaction_prepare(POINTER(bigip_estate_tx, stage), CALL(call),
                                        &prepared, &error) != BIGIP_SUCCEEDED)
        throw_error(env, error);
    return HANDLE(prepared);
}

JNIEXPORT void NATIVE(estatePreparedFree)(JNIEnv *env, jclass type, jlong prepared) {
    (void)env;
    (void)type;
    bigip_prepared_estate_free(POINTER(bigip_prepared_estate, prepared));
}

JNIEXPORT jbyteArray NATIVE(estatePreparedCommit)(JNIEnv *env, jclass type, jlong prepared, jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_prepared_estate_commit(POINTER(bigip_prepared_estate, prepared),
                                                           CALL(call), &json, &error);
    return stage_json(env, result, json, error);
}

JNIEXPORT jbyteArray NATIVE(estatePreparedStop)(JNIEnv *env, jclass type, jlong prepared, jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_prepared_estate_stop(POINTER(bigip_prepared_estate, prepared),
                                                         CALL(call), &json, &error);
    return stage_json(env, result, json, error);
}

JNIEXPORT jbyteArray NATIVE(estateStatus)(JNIEnv *env, jclass type, jlong estate, jbyteArray id, jlong call) {
    (void)type;
    char *name = jni_copy_text(env, id);
    if (name == NULL) return NULL;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_estate_status(POINTER(const bigip_estate, estate), name,
                                                  CALL(call), &json, &error);
    free(name);
    return stage_json(env, result, json, error);
}

JNIEXPORT jbyteArray NATIVE(estateRecover)(JNIEnv *env, jclass type, jlong estate, jlong call) {
    (void)type;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_estate_recover(POINTER(const bigip_estate, estate),
                                                   CALL(call), &json, &error);
    return stage_json(env, result, json, error);
}

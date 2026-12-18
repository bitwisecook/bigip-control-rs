// SPDX-License-Identifier: MIT

#ifndef BIGIP_JNI_PLAN_OBJECT_H
#define BIGIP_JNI_PLAN_OBJECT_H

#include "text.h"

#define IDENTITY_CLASS "io/github/bitwisecook/bigip/model/ObjectIdentity"
#define IDENTITY "L" IDENTITY_CLASS ";"

static inline jbyteArray plan_text(JNIEnv *env, bigip_bytes text) {
    return jni_bytes(env, text.length ? text.data : (const uint8_t *)"", text.length);
}

static inline bool valid_plan_view(JNIEnv *env, bool valid) {
    if (!valid) jni_throw(env, "java/lang/IllegalStateException", "Invalid native plan result");
    return valid;
}

static inline jobject plan_identity(JNIEnv *env, const bigip_plan_object *object) {
    jclass type = (*env)->FindClass(env, IDENTITY_CLASS);
    if (type == NULL) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "fromNative", "([B[B[B)" IDENTITY);
    if (decode == NULL) return NULL;
    jbyteArray authority = plan_text(env, object->authority);
    jbyteArray kind = plan_text(env, object->kind);
    jbyteArray name = plan_text(env, object->name);
    if (authority == NULL || kind == NULL || name == NULL || (*env)->ExceptionCheck(env)) return NULL;
    return (*env)->CallStaticObjectMethod(env, type, decode, authority, kind, name);
}

#endif

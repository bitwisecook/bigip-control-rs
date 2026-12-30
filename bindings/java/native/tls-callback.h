// SPDX-License-Identifier: MIT

#ifndef BIGIP_JNI_TLS_CALLBACK_H
#define BIGIP_JNI_TLS_CALLBACK_H

#include "arena.h"

typedef struct {
    JNIEnv *env;
    jobject invocation;
    jmethodID run;
} tls_inspection_callback;

bool tls_inspection_init(tls_inspection_callback *callback, JNIEnv *env, jobject invocation);
jobject tls_invoke_inspector(tls_inspection_callback *callback, uint64_t token,
                             const bigip_tls_inspection_summary *summary);

#endif

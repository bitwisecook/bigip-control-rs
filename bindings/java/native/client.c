// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_Client_Native.h"
#include "text.h"

enum {
    REQUEST_PREFIX_BYTES = 16 * 1024 * 1024 + 1,
    MAX_RESPONSE_BYTES = 64 * 1024 * 1024,
};

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_Client_00024Native_invoke(
    JNIEnv *env, jclass type, jbyteArray request
) {
    (void)type;
    const jsize available = (*env)->GetArrayLength(env, request);
    const jsize length = available < REQUEST_PREFIX_BYTES ? available : REQUEST_PREFIX_BYTES;
    uint8_t *input = length == 0 ? NULL : malloc((size_t)length);
    if (length != 0 && input == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP native protocol input");
        return NULL;
    }
    if (length != 0) (*env)->GetByteArrayRegion(env, request, 0, length, (jbyte *)input);

    char *reply = NULL;
    bigip_error *error = NULL;
    jbyteArray result = NULL;
    if (!(*env)->ExceptionCheck(env)) {
        if (bigip_protocol_invoke(input, (size_t)length, &reply, &error) != BIGIP_SUCCEEDED || reply == NULL) {
            const char *code = error == NULL ? NULL : bigip_error_code(error);
            jni_throw(env, "java/io/IOException", code == NULL ? "BIG-IP native protocol request failed" : code);
        } else {
            const size_t size = strlen(reply);
            /* The Java client adds the final newline. The limit includes it. */
            if (size >= MAX_RESPONSE_BYTES) {
                jni_throw(env, "java/io/IOException", "BIG-IP response is too large");
            } else {
                result = jni_bytes(env, reply, size);
            }
        }
    }

    for (jsize i = 0; i < length; ++i) ((volatile uint8_t *)input)[i] = 0;
    free(input);
    bigip_text_free(reply);
    bigip_error_free(error);
    return result;
}

// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Archive_Native.h"
#include "../../c/bigip.h"
#include "text.h"

#include <stdint.h>

#define SESSION(value) ((const bigip_session *)(intptr_t)(value))
#define ARCHIVE(value) ((const bigip_archive *)(intptr_t)(value))
#define READ(value) ((const bigip_archive_read *)(intptr_t)(value))
#define VALUE(value) ((const bigip_archive_value *)(intptr_t)(value))

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_open(
    JNIEnv *env, jclass type, jbyteArray path, jint format, jbyteArray passphrase
) {
    char *name = jni_copy_text(env, path);
    if (name == NULL) return 0;
    char *password = passphrase == NULL ? NULL : jni_copy_text(env, passphrase);
    if (passphrase != NULL && password == NULL) {
        free(name);
        return 0;
    }

    char *error = NULL;
    const bigip_archive *archive = bigip_archive_open(name, (bigip_archive_format)format, password, &error);
    if (password != NULL) {
        volatile char *secret = password;
        for (size_t size = strlen(password); size != 0; --size) *secret++ = '\0';
    }
    free(password);
    free(name);
    if (archive == NULL) jni_fail(env, type, error);
    return (jlong)(intptr_t)archive;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_free(
    JNIEnv *env, jclass type, jlong archive
) {
    (void)env;
    (void)type;
    bigip_archive_free(ARCHIVE(archive));
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_openSsh(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password,
    jbyteArray known_hosts, jint port
) {
    char *inputs[4] = {NULL};
    const jbyteArray settings[] = {host, username, password, known_hosts};
    const bigip_session *session = NULL;
    for (size_t i = 0; i < sizeof(settings) / sizeof(*settings); ++i) {
        inputs[i] = jni_copy_text(env, settings[i]);
        if (inputs[i] == NULL) goto cleanup;
    }
    const bigip_ssh_options options = {
        .host = inputs[0], .username = inputs[1], .password = inputs[2],
        .known_hosts = inputs[3], .port = (uint16_t)port,
    };
    char *error = NULL;
    session = bigip_session_open_ssh(&options, &error);
    if (session == NULL) jni_fail(env, type, error);

cleanup:
    if (inputs[2] != NULL) {
        volatile char *secret = inputs[2];
        for (size_t size = strlen(inputs[2]); size != 0; --size) *secret++ = '\0';
    }
    for (size_t i = 0; i < sizeof(inputs) / sizeof(*inputs); ++i) free(inputs[i]);
    return (jlong)(intptr_t)session;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_freeSession(
    JNIEnv *env, jclass type, jlong session
) {
    (void)env;
    (void)type;
    bigip_session_free(SESSION(session));
}

static jlong read_object(
    JNIEnv *env, jclass type, jlong handle, bool connected, jbyteArray kind_text, jbyteArray name,
    jobjectArray selected
) {
    if (selected == NULL) {
        jni_throw(env, "java/lang/NullPointerException", "missing BIG-IP field names");
        return 0;
    }
    char *kind = jni_copy_text(env, kind_text);
    if (kind == NULL) return 0;
    char *path = jni_copy_text(env, name);
    if (path == NULL) {
        free(kind);
        return 0;
    }

    const jsize count = (*env)->GetArrayLength(env, selected);
    const char **fields = calloc(count == 0 ? 1 : (size_t)count, sizeof(*fields));
    if (fields == NULL) {
        free(path);
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP field names");
        return 0;
    }
    jsize copied = 0;
    while (copied < count) {
        jbyteArray field = (*env)->GetObjectArrayElement(env, selected, copied);
        if ((*env)->ExceptionCheck(env)) break;
        fields[copied] = jni_copy_text(env, field);
        if (field != NULL) (*env)->DeleteLocalRef(env, field);
        if (fields[copied] == NULL) break;
        ++copied;
    }
    const bigip_archive_read *read = NULL;
    if (copied == count) {
        char *error = NULL;
        read = connected
            ? bigip_session_read_object(SESSION(handle), kind, path, fields, (size_t)count, &error)
            : bigip_archive_read_object(ARCHIVE(handle), kind, path, fields, (size_t)count, &error);
        if (read == NULL) jni_fail(env, type, error);
    }
    for (jsize index = 0; index < copied; ++index) free((void *)fields[index]);
    free(fields);
    free(path);
    free(kind);
    return (jlong)(intptr_t)read;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_read(
    JNIEnv *env, jclass type, jlong archive, jbyteArray kind, jbyteArray name, jobjectArray selected
) {
    return read_object(env, type, archive, false, kind, name, selected);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_readSession(
    JNIEnv *env, jclass type, jlong session, jbyteArray kind, jbyteArray name, jobjectArray selected
) {
    return read_object(env, type, session, true, kind, name, selected);
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_state(
    JNIEnv *env, jclass type, jlong read
) {
    (void)env;
    (void)type;
    return (jint)bigip_read_state(READ(read));
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_freeRead(
    JNIEnv *env, jclass type, jlong read
) {
    (void)env;
    (void)type;
    bigip_archive_read_free(READ(read));
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_value(
    JNIEnv *env, jclass type, jlong read
) {
    (void)env;
    (void)type;
    return (jlong)(intptr_t)bigip_archive_read_value(READ(read));
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_revision(
    JNIEnv *env, jclass type, jlong read
) {
    (void)type;
    return jni_text(env, bigip_archive_read_revision(READ(read)));
}

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_kind(
    JNIEnv *env, jclass type, jlong value
) {
    (void)env;
    (void)type;
    return (jint)bigip_archive_value_kind(VALUE(value));
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_text(
    JNIEnv *env, jclass type, jlong value
) {
    (void)type;
    return jni_text(env, bigip_archive_value_text(VALUE(value)));
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_unsigned(
    JNIEnv *env, jclass type, jlong value
) {
    (void)env;
    (void)type;
    uint64_t number = 0;
    bigip_archive_value_unsigned(VALUE(value), &number);
    jlong bits;
    memcpy(&bits, &number, sizeof(bits));
    return bits;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_size(
    JNIEnv *env, jclass type, jlong value
) {
    (void)env;
    (void)type;
    return (jlong)bigip_archive_value_size(VALUE(value));
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_at(
    JNIEnv *env, jclass type, jlong value, jint index
) {
    (void)env;
    (void)type;
    return (jlong)(intptr_t)bigip_archive_value_at(VALUE(value), (size_t)index);
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_fieldName(
    JNIEnv *env, jclass type, jlong value, jint index
) {
    (void)type;
    return jni_text(env, bigip_archive_value_field_name(VALUE(value), (size_t)index));
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_Archive_00024Native_fieldAt(
    JNIEnv *env, jclass type, jlong value, jint index
) {
    (void)env;
    (void)type;
    const char *name = bigip_archive_value_field_name(VALUE(value), (size_t)index);
    return (jlong)(intptr_t)bigip_archive_value_field(VALUE(value), name);
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_secret_SecretMap_Native.h"
#include "text.h"

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_secret_SecretMap_00024Native_parse(
    JNIEnv *env, jclass type, jbyteArray source
) {
    char *text = jni_copy_text(env, source);
    if (text == NULL) return NULL;
    char *error = NULL;
    const bigip_secret_map *map = bigip_secret_map_parse(text, &error);
    free(text);
    if (map == NULL) {
        jni_fail(env, type, error);
        return NULL;
    }
    size_t sources = 0, names = 0;
    bigip_secret_map_source row;
    while (bigip_secret_map_source_at(map, sources, &row)) ++sources;
    while (bigip_secret_map_name_at(map, names) != NULL) ++names;
    jobjectArray output = jni_text_array(env, 2 * sources + names + 2);
    size_t next = 0;
    jni_set_text(env, output, next++, bigip_secret_map_json(map));
    for (size_t i = 0; i < sources && bigip_secret_map_source_at(map, i, &row); ++i) {
        jni_set_text(env, output, next++, row.name);
        jni_set_text(env, output, next++, row.kind);
    }
    ++next; // the null between the two lists
    for (size_t i = 0; i < names; ++i) jni_set_text(env, output, next++, bigip_secret_map_name_at(map, i));
    bigip_secret_map_free(map);
    return output;
}

/* Copies an optional text. Returns false if Java has an exception. */
static bool copy_optional(JNIEnv *env, jbyteArray source, char **output) {
    *output = source == NULL ? NULL : jni_copy_text(env, source);
    return source == NULL || *output != NULL;
}

static jobjectArray copy_lookup(JNIEnv *env, const bigip_secret_lookup *lookup) {
    const char *fields[] = {lookup->source, lookup->kind, lookup->location, lookup->version, lookup->application};
    const size_t count = sizeof fields / sizeof *fields;
    jobjectArray output = jni_text_array(env, count + 2 * lookup->setting_count);
    for (size_t i = 0; i < count; ++i) jni_set_text(env, output, i, fields[i]);
    for (size_t i = 0; i < lookup->setting_count; ++i) {
        jni_set_text(env, output, count + 2 * i, lookup->settings[i].name);
        jni_set_text(env, output, count + 2 * i + 1, lookup->settings[i].value);
    }
    return output;
}

static void refuse(JNIEnv *env, jclass type, bigip_secret_reason reason, const char *error) {
    jmethodID method = (*env)->GetStaticMethodID(env, type, "refuse", "([B[B)V");
    if (method == NULL) return;
    jbyteArray name = jni_text(env, bigip_secret_reason_name(reason));
    jbyteArray message = jni_text(env, error);
    if (!(*env)->ExceptionCheck(env)) (*env)->CallStaticVoidMethod(env, type, method, name, message);
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_secret_SecretMap_00024Native_lookup(
    JNIEnv *env, jclass type, jbyteArray source, jbyteArray application, jbyteArray secret,
    jbyteArray secret_source, jbyteArray version
) {
    char *text = NULL, *user = NULL, *location = NULL, *place = NULL, *selected = NULL, *error = NULL;
    const bigip_secret_map *map = NULL;
    jobjectArray output = NULL;
    if ((text = jni_copy_text(env, source)) == NULL || (user = jni_copy_text(env, application)) == NULL ||
        (location = jni_copy_text(env, secret)) == NULL || !copy_optional(env, secret_source, &place) ||
        !copy_optional(env, version, &selected)) goto done;
    map = bigip_secret_map_parse(text, &error);
    if (map == NULL) {
        jni_fail(env, type, error);
        goto done;
    }
    const bigip_secret_token token = {location, place, selected};
    bigip_secret_reason reason;
    const bigip_secret_lookup *lookup = bigip_secret_map_lookup(map, user, &token, &reason, &error);
    if (lookup == NULL) {
        refuse(env, type, reason, error);
        bigip_parse_error_free(error);
        goto done;
    }
    output = copy_lookup(env, lookup);
    bigip_secret_lookup_free(lookup);
done:
    bigip_secret_map_free(map);
    free(text);
    free(user);
    free(location);
    free(place);
    free(selected);
    return output;
}

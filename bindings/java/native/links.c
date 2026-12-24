// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"

// The links of a view, and the reasons why a view has no value.

/* Object[]{Long complete, Object[]{name, key, field, reason, error}...}. */
static jobject links_tree(const jni_context *c, const bigip_links *links) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_links_count(links);
    jobjectArray tree = objects(c, 2);
    jobjectArray entries = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) {
        const bigip_key *key = bigip_links_key_at(links, i);
        const bigip_error *error = bigip_links_error_at(links, i);
        jobjectArray entry = objects(c, 5);
        put(c, entry, 0, text(c, bigip_links_name_at(links, i)));
        if (key != NULL) put(c, entry, 1, key_tree(c, key));
        put(c, entry, 2, text(c, bigip_links_field_at(links, i)));
        put(c, entry, 3, text(c, bigip_links_reason_at(links, i)));
        if (error != NULL) put(c, entry, 4, error_tree(c, error));
        put(c, entries, i, entry);
    }
    put(c, tree, 0, box(c, bigip_links_complete(links) ? 1 : 0));
    put(c, tree, 1, entries);
    return keep(c, tree);
}

static jobjectArray take_links(JNIEnv *env, bigip_result result, bigip_links *links, bigip_error *error) {
    jni_context c;
    jobject tree = NULL;
    if (result != BIGIP_SUCCEEDED) throw_error(env, error);
    else if (context_init(env, &c)) tree = links_tree(&c, links);
    bigip_links_free(links);
    return tree;
}

JNIEXPORT jobjectArray NATIVE(viewLinks)(JNIEnv *env, jclass type, jlong view, jobjectArray key_texts,
                                         jbyteArray field, jbyteArray through, jbyteArray kind) {
    (void)type;
    arena a = {0};
    jobjectArray tree = NULL;
    const char *name = arena_text(env, &a, field);
    const char *part = arena_text(env, &a, through);
    const char *wanted = arena_text(env, &a, kind);
    bigip_key *key = (*env)->ExceptionCheck(env) ? NULL : key_of(env, 0, key_texts);
    if (key != NULL) {
        bigip_links *links = NULL;
        bigip_error *error = NULL;
        const bigip_result result = bigip_view_links(POINTER(const bigip_view, view), key, name, part,
                                                     wanted, &links, &error);
        tree = take_links(env, result, links, error);
    }
    bigip_key_free(key);
    arena_free(&a);
    return tree;
}

JNIEXPORT jobjectArray NATIVE(viewUsers)(JNIEnv *env, jclass type, jlong view, jobjectArray key_texts) {
    (void)type;
    bigip_key *key = key_of(env, 0, key_texts);
    if (key == NULL) return NULL;
    bigip_links *links = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_view_users(POINTER(const bigip_view, view), key, &links, &error);
    jobjectArray tree = take_links(env, result, links, error);
    bigip_key_free(key);
    return tree;
}

JNIEXPORT void NATIVE(viewCheckField)(JNIEnv *env, jclass type, jlong view, jobjectArray key_texts,
                                      jbyteArray field) {
    (void)type;
    arena a = {0};
    const char *name = arena_text(env, &a, field);
    bigip_key *key = name == NULL ? NULL : key_of(env, 0, key_texts);
    bigip_error *error = NULL;
    if (key != NULL && bigip_view_check_field(POINTER(const bigip_view, view), key, name, &error)
                           != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    bigip_key_free(key);
    arena_free(&a);
}

JNIEXPORT void NATIVE(viewCheckParts)(JNIEnv *env, jclass type, jlong view, jobjectArray key_texts,
                                      jbyteArray field, jbyteArray kind) {
    (void)type;
    arena a = {0};
    const char *name = arena_text(env, &a, field);
    const char *part = arena_text(env, &a, kind);
    bigip_key *key = name == NULL || part == NULL ? NULL : key_of(env, 0, key_texts);
    bigip_error *error = NULL;
    if (key != NULL && bigip_view_check_parts(POINTER(const bigip_view, view), key, name, part, &error)
                           != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    bigip_key_free(key);
    arena_free(&a);
}

JNIEXPORT void NATIVE(viewCheckKind)(JNIEnv *env, jclass type, jlong view, jbyteArray kind) {
    (void)type;
    char *name = jni_copy_text(env, kind);
    bigip_error *error = NULL;
    if (name != NULL && bigip_view_check_kind(POINTER(const bigip_view, view), name, &error)
                            != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(name);
}

JNIEXPORT void NATIVE(viewCheckObject)(JNIEnv *env, jclass type, jlong view, jbyteArray kind,
                                       jbyteArray name) {
    (void)type;
    arena a = {0};
    const char *kind_text = arena_text(env, &a, kind);
    const char *name_text = arena_text(env, &a, name);
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env)
        && bigip_view_check_object(POINTER(const bigip_view, view), kind_text, name_text, &error)
               != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    arena_free(&a);
}

JNIEXPORT jboolean NATIVE(viewIsPair)(JNIEnv *env, jclass type, jlong view, jobjectArray certificate,
                                      jlong key_view, jobjectArray key) {
    (void)type;
    bool pair = false;
    bigip_error *error = NULL;
    bigip_key *first = key_of(env, 0, certificate);
    bigip_key *second = first == NULL ? NULL : key_of(env, 0, key);
    if (second != NULL && bigip_view_is_pair(POINTER(const bigip_view, view), first,
                                             POINTER(const bigip_view, key_view), second, &pair, &error)
                              != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    bigip_key_free(first);
    bigip_key_free(second);
    return pair ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jobjectArray NATIVE(viewRefused)(JNIEnv *env, jclass type, jlong view) {
    (void)type;
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    const bigip_view *from = POINTER(const bigip_view, view);
    const size_t count = bigip_view_refused_count(from);
    jobjectArray kinds = objects(&c, count);
    for (size_t i = 0; i < count && !failed(&c); ++i) put(&c, kinds, i, text(&c, bigip_view_refused_at(from, i)));
    return kinds;
}

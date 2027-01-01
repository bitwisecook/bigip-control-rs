/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "io_github_bitwisecook_bigip_adaptor_Native.h"
#include "arena.h"
#include "../../c/bigip/association.h"

static jobject identity_tree(const jni_context *c, const char *scope, const char *name, const bigip_key *key) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, scope));
    put(c, tree, 1, key == NULL ? text(c, name) : key_tree(c, key));
    return keep(c, tree);
}

static jobject lookup_tree(const jni_context *c, const bigip_association_lookup *lookup) {
    if (lookup->by == BIGIP_ASSOCIATION_BY_WORKLOAD) {
        return identity_tree(c, lookup->workload.provider, lookup->workload.name, NULL);
    }
    return identity_tree(c, lookup->object.authority, NULL, lookup->object.key);
}

static void missing_view(const jni_context *c) {
    if (!failed(c)) jni_throw(c->env, "java/lang/IllegalStateException", "Missing native association evidence");
}

static jobject row_tree(const jni_context *c, const bigip_association_report *report, size_t source, size_t index) {
    bigip_workload_association row;
    if (!bigip_association_report_association_at(report, source, index, &row)) {
        missing_view(c);
        return NULL;
    }
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, identity_tree(c, row.workload.provider, row.workload.name, NULL));
    put(c, tree, 1, identity_tree(c, row.object.authority, NULL, row.object.key));
    put(c, tree, 2, text(c, row.ambiguity));
    return keep(c, tree);
}

static jobject source_tree(const jni_context *c, const bigip_association_report *report, size_t index) {
    bigip_association_evidence source;
    size_t count;
    if (!bigip_association_report_source_at(report, index, &source, &count)) {
        missing_view(c);
        return NULL;
    }
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 4), rows = objects(c, count);
    put(c, tree, 0, text(c, source.source));
    put(c, tree, 1, text(c, source.revision));
    put(c, tree, 2, text(c, source.partial_reason));
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, rows, i, row_tree(c, report, index, i));
    put(c, tree, 3, rows);
    return keep(c, tree);
}

static jobject report_tree(const jni_context *c, const bigip_association_report *report) {
    bigip_association_lookup lookup;
    if (!bigip_association_report_lookup(report, &lookup)) {
        missing_view(c);
        return NULL;
    }
    if (!frame(c)) return NULL;
    size_t count = bigip_association_report_count(report);
    jobjectArray tree = objects(c, 2), sources = objects(c, count);
    put(c, tree, 0, lookup_tree(c, &lookup));
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, sources, i, source_tree(c, report, i));
    put(c, tree, 1, sources);
    return keep(c, tree);
}

typedef struct {
    const jni_context *jni;
    jobject resolver;
    jmethodID observe;
} provider;

/* The association ABI invokes this on the JNI caller thread. Borrowed answer data never leaves it. */
static bool observe(void *context, const bigip_association_lookup *lookup, bigip_association_answer *answer) {
    const provider *p = context;
    const jni_context *c = p->jni;
    JNIEnv *env = c->env;
    if (!bigip_association_answer_active(answer) || !frame(c)) return false;
    jobject tree = lookup_tree(c, lookup);
    bool ok = tree != NULL && !failed(c)
        && (*env)->CallBooleanMethod(env, p->resolver, p->observe, tree, HANDLE(answer)) == JNI_TRUE;
    ok = !failed(c) && ok;
    keep(c, NULL);
    return ok;
}

JNIEXPORT jobjectArray NATIVE(estateWorkloadAssociations)(JNIEnv *env, jclass type, jlong estate,
    jobjectArray selector, jobjectArray selected_key, jobject resolver, jlong call) {
    (void)type;
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    jclass resolver_type = (*env)->GetObjectClass(env, resolver);
    jmethodID method = resolver_type == NULL ? NULL
        : (*env)->GetMethodID(env, resolver_type, "observe", "([Ljava/lang/Object;J)Z");
    if (method == NULL) return NULL;

    arena memory = {0};
    size_t count;
    const char **fields = arena_texts(env, &memory, selector, &count);
    bigip_association_lookup lookup = {0};
    bigip_key *key = NULL;
    if (fields != NULL && count == 2 && selected_key == NULL) {
        lookup.by = BIGIP_ASSOCIATION_BY_WORKLOAD;
        lookup.workload = (bigip_workload_id){fields[0], fields[1]};
    } else if (fields != NULL && count == 1 && selected_key != NULL) {
        key = key_of(env, 0, selected_key);
        lookup.by = BIGIP_ASSOCIATION_BY_OBJECT;
        lookup.object = (bigip_association_object){fields[0], key};
    }
    provider context = {&c, resolver, method};
    const bigip_association_resolver callbacks = {&context, observe};
    bigip_association_report *report = NULL;
    bigip_error *error = NULL;
    jobjectArray tree = NULL;
    if (!failed(&c)) {
        if (bigip_estate_workload_associations(POINTER(const bigip_estate, estate), &lookup, &callbacks,
                CALL(call), &report, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else {
            tree = report_tree(&c, report);
        }
    }
    bigip_association_report_free(report);
    bigip_key_free(key);
    arena_free(&memory);
    return tree;
}

JNIEXPORT jboolean NATIVE(associationActive)(JNIEnv *env, jclass type, jlong answer) {
    (void)env;
    (void)type;
    return bigip_association_answer_active(POINTER(const bigip_association_answer, answer)) ? JNI_TRUE : JNI_FALSE;
}

static bool read_row(JNIEnv *env, arena *memory, jobjectArray rows, jsize index, bigip_workload_association *row) {
    if ((*env)->PushLocalFrame(env, 16) != JNI_OK) return false;
    jobjectArray entry = (*env)->GetObjectArrayElement(env, rows, index);
    bool ok = entry != NULL && (*env)->GetArrayLength(env, entry) == 2;
    size_t count = 0;
    const char **fields = NULL;
    if (ok) {
        jobjectArray words = (*env)->GetObjectArrayElement(env, entry, 0);
        fields = arena_texts(env, memory, words, &count);
        ok = fields != NULL && count == 4;
    }
    if (ok) {
        jobjectArray key = (*env)->GetObjectArrayElement(env, entry, 1);
        row->object.key = key_of(env, 0, key);
        ok = row->object.key != NULL && !(*env)->ExceptionCheck(env);
    }
    if (ok) {
        row->workload = (bigip_workload_id){fields[0], fields[1]};
        row->object.authority = fields[2];
        row->ambiguity = fields[3];
    }
    (*env)->PopLocalFrame(env, NULL);
    return ok;
}

JNIEXPORT jboolean NATIVE(associationAdd)(JNIEnv *env, jclass type, jlong handle,
    jobjectArray evidence, jobjectArray rows) {
    (void)type;
    bigip_association_answer *answer = POINTER(bigip_association_answer, handle);
    if (!bigip_association_answer_active(answer)) return JNI_FALSE;
    arena memory = {0};
    size_t fields;
    const char **text = arena_texts(env, &memory, evidence, &fields);
    bool ok = text != NULL && fields == 3 && rows != NULL;
    size_t count = ok ? (size_t)(*env)->GetArrayLength(env, rows) : 0;
    bigip_workload_association *entries = NULL;
    if (ok && count != 0) {
        entries = arena_keep(env, &memory, calloc(count, sizeof(*entries)));
        ok = entries != NULL;
    }
    size_t read = 0;
    while (ok && read < count) {
        if (!bigip_association_answer_active(answer)) {
            ok = false;
            break;
        }
        ok = read_row(env, &memory, rows, (jsize)read, &entries[read]);
        ++read;
    }
    if (ok) {
        const bigip_association_evidence source = {text[0], text[1], text[2]};
        ok = bigip_association_answer_add(answer, &source, entries, count);
    }
    for (size_t i = 0; i < read; ++i) bigip_key_free((bigip_key *) entries[i].object.key);
    arena_free(&memory);
    return ok ? JNI_TRUE : JNI_FALSE;
}

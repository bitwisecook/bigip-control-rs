// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The front door: the adaptor, the device, the view and the transaction, the callbacks of a driver
// and a resolver of the program, and the fixture device for tests.
//
// Each native call here is sync. Java runs it on a platform thread of the binding, and the program
// waits on a Java future. Each call that does I/O takes a bigip_call, which a cancel of that future
// ends; the work then runs on a thread of the library. A callback can come on a thread that is not
// attached to the JVM: it is attached only for the callback.

#include "io_github_bitwisecook_bigip_adaptor_Front_Native.h"
#include "io_github_bitwisecook_bigip_transport_Callbacks_Native.h"
#include "io_github_bitwisecook_bigip_transport_FixtureDevice_Native.h"
#include "text.h"

#include <stdint.h>

#define FRONT(name) JNICALL Java_io_github_bitwisecook_bigip_adaptor_Front_00024Native_##name
#define FIXTURE(name) JNICALL Java_io_github_bitwisecook_bigip_transport_FixtureDevice_00024Native_##name
#define POINTER(type, value) ((type *)(intptr_t)(value))
#define CALL(value) POINTER(const bigip_call, value)
#define HANDLE(value) ((jlong)(intptr_t)(value))

static const char FRONT_CLASS[] = "io/github/bitwisecook/bigip/adaptor/Front$Native";
static const char CALLBACKS_CLASS[] = "io/github/bitwisecook/bigip/transport/Callbacks";

/* The classes and methods of one native call. */
typedef struct {
    JNIEnv *env;
    jclass object, longs, booleans, bytes, objects;
    jmethodID value_of, long_value, boolean_value;
} jni_context;

/* Returns false if Java has an exception. */
static bool context_init(JNIEnv *env, jni_context *c) {
    c->env = env;
    c->object = (*env)->FindClass(env, "java/lang/Object");
    c->longs = c->object == NULL ? NULL : (*env)->FindClass(env, "java/lang/Long");
    c->booleans = c->longs == NULL ? NULL : (*env)->FindClass(env, "java/lang/Boolean");
    c->bytes = c->booleans == NULL ? NULL : (*env)->FindClass(env, "[B");
    c->objects = c->bytes == NULL ? NULL : (*env)->FindClass(env, "[Ljava/lang/Object;");
    if (c->objects == NULL) return false;
    c->value_of = (*env)->GetStaticMethodID(env, c->longs, "valueOf", "(J)Ljava/lang/Long;");
    c->long_value = c->value_of == NULL ? NULL : (*env)->GetMethodID(env, c->longs, "longValue", "()J");
    c->boolean_value = c->long_value == NULL ? NULL
        : (*env)->GetMethodID(env, c->booleans, "booleanValue", "()Z");
    return c->boolean_value != NULL;
}

static bool failed(const jni_context *c) { return (*c->env)->ExceptionCheck(c->env) == JNI_TRUE; }

static jobject box(const jni_context *c, int64_t value) {
    if (failed(c)) return NULL;
    return (*c->env)->CallStaticObjectMethod(c->env, c->longs, c->value_of, (jlong)value);
}

static jobjectArray objects(const jni_context *c, size_t count) {
    if (failed(c)) return NULL;
    if (count > INT32_MAX) {
        jni_throw(c->env, "java/lang/IllegalArgumentException", "BIG-IP result exceeds the Java array limit");
        return NULL;
    }
    return (*c->env)->NewObjectArray(c->env, (jsize)count, c->object, NULL);
}

/* Puts a value in an array, and deletes the local reference of the value. */
static void put(const jni_context *c, jobjectArray array, size_t index, jobject value) {
    if (array != NULL && value != NULL && !failed(c)) {
        (*c->env)->SetObjectArrayElement(c->env, array, (jsize)index, value);
    }
    if (value != NULL) (*c->env)->DeleteLocalRef(c->env, value);
}

static jobject text(const jni_context *c, const char *value) {
    return failed(c) ? NULL : jni_text(c->env, value);
}

/* Ends a local frame and keeps one result. */
static jobject keep(const jni_context *c, jobject result) {
    return (*c->env)->PopLocalFrame(c->env, failed(c) ? NULL : result);
}

static bool frame(const jni_context *c) {
    return !failed(c) && (*c->env)->PushLocalFrame(c->env, 16) == JNI_OK;
}

// Trees for Java. Java reads them in Front.

/* Object[]{Long type, payload, text}, or NULL for NONE. */
static jobject value_tree(const jni_context *c, const bigip_data *value) {
    if (value->type == BIGIP_DATA_NONE || !frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, box(c, value->type));
    switch (value->type) {
    case BIGIP_DATA_INTEGER:
        put(c, tree, 1, box(c, value->integer));
        break;
    case BIGIP_DATA_FLAG:
        put(c, tree, 1, box(c, value->flag ? 1 : 0));
        break;
    case BIGIP_DATA_LIST: {
        jobjectArray items = objects(c, value->count);
        for (size_t i = 0; i < value->count && !failed(c); ++i) put(c, items, i, value_tree(c, &value->items[i]));
        put(c, tree, 1, items);
        put(c, tree, 2, text(c, value->text));
        break;
    }
    default:
        put(c, tree, 1, text(c, value->text));
        break;
    }
    return keep(c, tree);
}

static jobject field_tree(const jni_context *c, const bigip_field *field) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, text(c, field->name));
    put(c, tree, 1, box(c, field->state));
    put(c, tree, 2, value_tree(c, &field->value));
    return keep(c, tree);
}

static jobject observation_tree(const jni_context *c, const bigip_observation *observation);

static jobject part_tree(const jni_context *c, const bigip_observation *observation, size_t index) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, bigip_observation_part_name(observation, index)));
    put(c, tree, 1, observation_tree(c, bigip_observation_part_at(observation, index)));
    return keep(c, tree);
}

/* Object[]{field, source} of each field that another driver than the source of the observation gave. */
static jobject sources_tree(const jni_context *c, const bigip_observation *observation) {
    if (!frame(c)) return NULL;
    const char *own = bigip_observation_source(observation);
    const size_t field_count = bigip_observation_field_count(observation);
    size_t count = 0;
    for (size_t i = 0; i < field_count; ++i) {
        const char *source = bigip_observation_field_source(observation,
                                                            bigip_observation_field_at(observation, i)->name);
        if (source != NULL && own != NULL && strcmp(source, own) != 0) count++;
    }
    jobjectArray tree = objects(c, count);
    for (size_t i = 0, j = 0; i < field_count && j < count && !failed(c); ++i) {
        const char *name = bigip_observation_field_at(observation, i)->name;
        const char *source = bigip_observation_field_source(observation, name);
        if (source == NULL || own == NULL || strcmp(source, own) == 0) continue;
        jobjectArray pair = objects(c, 2);
        put(c, pair, 0, text(c, name));
        put(c, pair, 1, text(c, source));
        put(c, tree, j++, pair);
    }
    return keep(c, tree);
}

/* Object[]{kind, name, source, Long presence, Long revision or null, Object[] fields, Object[] parts,
 * Object[] sources}. */
static jobject observation_tree(const jni_context *c, const bigip_observation *observation) {
    if (observation == NULL || !frame(c)) return NULL;
    const bigip_key *key = bigip_observation_key(observation);
    jobjectArray tree = objects(c, 8);
    put(c, tree, 0, text(c, bigip_key_kind(key)));
    put(c, tree, 1, text(c, bigip_key_name(key)));
    put(c, tree, 2, text(c, bigip_observation_source(observation)));
    put(c, tree, 3, box(c, bigip_observation_presence(observation)));
    uint64_t revision = 0;
    if (bigip_observation_revision(observation, &revision)) put(c, tree, 4, box(c, (int64_t)revision));
    const size_t field_count = bigip_observation_field_count(observation);
    jobjectArray fields = objects(c, field_count);
    for (size_t i = 0; i < field_count && !failed(c); ++i) {
        put(c, fields, i, field_tree(c, bigip_observation_field_at(observation, i)));
    }
    put(c, tree, 5, fields);
    const size_t part_count = bigip_observation_part_count(observation);
    jobjectArray parts = objects(c, part_count);
    for (size_t i = 0; i < part_count && !failed(c); ++i) put(c, parts, i, part_tree(c, observation, i));
    put(c, tree, 6, parts);
    put(c, tree, 7, sources_tree(c, observation));
    return keep(c, tree);
}

/* Object[]{kind, name, field, kept source, kept field or null, source, other field}. */
static jobject difference_tree(const jni_context *c, const bigip_difference *difference) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 7);
    put(c, tree, 0, text(c, bigip_key_kind(difference->key)));
    put(c, tree, 1, text(c, bigip_key_name(difference->key)));
    put(c, tree, 2, text(c, difference->field));
    put(c, tree, 3, text(c, difference->kept_source));
    if (difference->kept != NULL) put(c, tree, 4, field_tree(c, difference->kept));
    put(c, tree, 5, text(c, difference->source));
    if (difference->other != NULL) put(c, tree, 6, field_tree(c, difference->other));
    return keep(c, tree);
}

/* Object[]{authority, Object[] observations, Object[] differences, Long view}. The load puts the
 * pointer of the native view in the last entry. */
static jobject view_tree(const jni_context *c, const bigip_view *view) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 4);
    put(c, tree, 0, text(c, bigip_view_authority(view)));
    const size_t count = bigip_view_count(view);
    jobjectArray items = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, items, i, observation_tree(c, bigip_view_at(view, i)));
    put(c, tree, 1, items);
    const size_t difference_count = bigip_view_difference_count(view);
    jobjectArray differences = objects(c, difference_count);
    for (size_t i = 0; i < difference_count && !failed(c); ++i) {
        put(c, differences, i, difference_tree(c, bigip_view_difference_at(view, i)));
    }
    put(c, tree, 2, differences);
    return keep(c, tree);
}

/* The record of an error as bytes. Java reads each field from it, with the cause and the outcomes. */
static jobject error_tree(const jni_context *c, const bigip_error *error) {
    return text(c, bigip_error_record(error));
}

static jobject change_tree(const jni_context *c, const bigip_change *change) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 7);
    put(c, tree, 0, text(c, change->kind));
    put(c, tree, 1, text(c, change->name));
    jobjectArray path = objects(c, change->path_count);
    for (size_t i = 0; i < change->path_count && !failed(c); ++i) put(c, path, i, text(c, change->path[i]));
    put(c, tree, 2, path);
    put(c, tree, 3, text(c, change->classification));
    put(c, tree, 4, value_tree(c, &change->before));
    put(c, tree, 5, text(c, change->operation));
    put(c, tree, 6, value_tree(c, &change->value));
    return keep(c, tree);
}

/* Object[]{driver, Object[] keys}, each key Object[]{kind, name}. */
static jobject group_tree(const jni_context *c, const bigip_preview *preview, size_t index) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 2);
    put(c, tree, 0, text(c, bigip_preview_group_driver(preview, index)));
    const size_t key_count = bigip_preview_group_key_count(preview, index);
    jobjectArray keys = objects(c, key_count);
    for (size_t i = 0; i < key_count && !failed(c); ++i) {
        const bigip_key *key = bigip_preview_group_key_at(preview, index, i);
        jobjectArray pair = objects(c, 2);
        put(c, pair, 0, text(c, bigip_key_kind(key)));
        put(c, pair, 1, text(c, bigip_key_name(key)));
        put(c, keys, i, pair);
    }
    put(c, tree, 1, keys);
    return keep(c, tree);
}

/* Object[]{digest, Long ready, json, Object[] changes, Object[] blockers, Object[] irreversible,
 * Object[] in_place, Object[] groups}. */
static jobject preview_tree(const jni_context *c, const bigip_preview *preview) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 8);
    put(c, tree, 0, text(c, bigip_preview_digest(preview)));
    put(c, tree, 1, box(c, bigip_preview_ready(preview) ? 1 : 0));
    put(c, tree, 2, text(c, bigip_preview_json(preview)));
    const size_t change_count = bigip_preview_change_count(preview);
    jobjectArray changes = objects(c, change_count);
    for (size_t i = 0; i < change_count && !failed(c); ++i) {
        put(c, changes, i, change_tree(c, bigip_preview_change_at(preview, i)));
    }
    put(c, tree, 3, changes);
    const size_t blocker_count = bigip_preview_blocker_count(preview);
    jobjectArray blockers = objects(c, blocker_count);
    for (size_t i = 0; i < blocker_count && !failed(c); ++i) {
        put(c, blockers, i, error_tree(c, bigip_preview_blocker_at(preview, i)));
    }
    put(c, tree, 4, blockers);
    const size_t irreversible_count = bigip_preview_irreversible_count(preview);
    jobjectArray irreversible = objects(c, irreversible_count);
    for (size_t i = 0; i < irreversible_count && !failed(c); ++i) {
        put(c, irreversible, i, error_tree(c, bigip_preview_irreversible_at(preview, i)));
    }
    put(c, tree, 5, irreversible);
    const size_t in_place_count = bigip_preview_in_place_count(preview);
    jobjectArray in_place = objects(c, in_place_count);
    for (size_t i = 0; i < in_place_count && !failed(c); ++i) {
        put(c, in_place, i, error_tree(c, bigip_preview_in_place_at(preview, i)));
    }
    put(c, tree, 6, in_place);
    const size_t group_count = bigip_preview_group_count(preview);
    jobjectArray groups = objects(c, group_count);
    for (size_t i = 0; i < group_count && !failed(c); ++i) put(c, groups, i, group_tree(c, preview, i));
    put(c, tree, 7, groups);
    return keep(c, tree);
}

/* Object[]{id, state, Long attempts}. */
static jobject status_tree(const jni_context *c, const bigip_run_status *status) {
    if (!frame(c)) return NULL;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, text(c, bigip_run_status_id(status)));
    put(c, tree, 1, text(c, bigip_run_status_state(status)));
    put(c, tree, 2, box(c, bigip_run_status_attempts(status)));
    return keep(c, tree);
}

/* Throws the Java exception of a native error, and frees the error. */
static void throw_error(JNIEnv *env, bigip_error *error) {
    jni_context c;
    if (!(*env)->ExceptionCheck(env)) {
        if (error == NULL) {
            jni_throw(env, "java/lang/IllegalStateException", "The BIG-IP library failed without an error");
        } else if (context_init(env, &c)) {
            jclass front = (*env)->FindClass(env, FRONT_CLASS);
            jmethodID make = front == NULL ? NULL : (*env)->GetStaticMethodID(env, front, "error",
                "([B)Ljava/lang/RuntimeException;");
            jobject tree = make == NULL ? NULL : error_tree(&c, error);
            jobject thrown = tree == NULL || failed(&c) ? NULL
                : (*env)->CallStaticObjectMethod(env, front, make, tree);
            if (thrown != NULL && !failed(&c)) (*env)->Throw(env, (jthrowable)thrown);
        }
    }
    bigip_error_free(error);
}

/* Returns the result of a call that gives a tree, or throws its error. */
#define TREE_OR_THROW(call, builder, value, freer)                                                \
    do {                                                                                          \
        jni_context c;                                                                            \
        bigip_error *error = NULL;                                                                \
        jobject tree = NULL;                                                                      \
        if ((call) != BIGIP_SUCCEEDED) throw_error(env, error);                                   \
        else if (context_init(env, &c)) tree = builder(&c, value);                                \
        freer(value);                                                                             \
        return tree;                                                                              \
    } while (0)

// Inputs from Java.

/* Memory that one native call uses, and frees at its end. */
typedef struct {
    void **items;
    size_t count, capacity;
} arena;

/* Keeps memory for the arena. Returns NULL and throws if there is none. */
static void *arena_keep(JNIEnv *env, arena *a, void *memory) {
    if (memory != NULL && a->count == a->capacity) {
        size_t capacity = a->capacity ? 2 * a->capacity : 8;
        void **items = realloc(a->items, capacity * sizeof *items);
        if (items == NULL) {
            free(memory);
            memory = NULL;
        } else {
            a->items = items;
            a->capacity = capacity;
        }
    }
    if (memory == NULL) {
        if (!(*env)->ExceptionCheck(env)) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP input");
        return NULL;
    }
    a->items[a->count++] = memory;
    return memory;
}

static void arena_free(arena *a) {
    for (size_t i = 0; i < a->count; ++i) free(a->items[i]);
    free(a->items);
}

/* Copies a text. A NULL array gives NULL without an exception. */
static char *arena_text(JNIEnv *env, arena *a, jbyteArray source) {
    if (source == NULL || (*env)->ExceptionCheck(env)) return NULL;
    char *copy = jni_copy_text(env, source);
    return copy == NULL ? NULL : arena_keep(env, a, copy);
}

/* Copies an array of texts. A NULL array gives NULL and a count of 0. */
static const char **arena_texts(JNIEnv *env, arena *a, jobjectArray source, size_t *count) {
    *count = 0;
    if (source == NULL || (*env)->ExceptionCheck(env)) return NULL;
    const jsize length = (*env)->GetArrayLength(env, source);
    const char **texts = arena_keep(env, a, calloc((size_t)length + 1, sizeof *texts));
    for (jsize i = 0; texts != NULL && i < length; ++i) {
        jbyteArray item = (*env)->GetObjectArrayElement(env, source, i);
        texts[i] = item == NULL ? NULL : arena_text(env, a, item);
        if (item != NULL) (*env)->DeleteLocalRef(env, item);
        if ((*env)->ExceptionCheck(env)) return NULL;
    }
    *count = (size_t)length;
    return texts;
}

/* Reads a value: null, Long, Boolean, byte[] for text, or Object[] for a list. Returns false on an exception. */
static bool read_value(const jni_context *c, arena *a, jobject value, bigip_data *out) {
    JNIEnv *env = c->env;
    memset(out, 0, sizeof *out);
    if (value == NULL) return true;
    if ((*env)->IsInstanceOf(env, value, c->longs)) {
        out->type = BIGIP_DATA_INTEGER;
        out->integer = (*env)->CallLongMethod(env, value, c->long_value);
    } else if ((*env)->IsInstanceOf(env, value, c->booleans)) {
        out->type = BIGIP_DATA_FLAG;
        out->flag = (*env)->CallBooleanMethod(env, value, c->boolean_value) == JNI_TRUE;
    } else if ((*env)->IsInstanceOf(env, value, c->bytes)) {
        out->type = BIGIP_DATA_TEXT;
        out->text = arena_text(env, a, (jbyteArray)value);
    } else if ((*env)->IsInstanceOf(env, value, c->objects)) {
        const jsize count = (*env)->GetArrayLength(env, (jobjectArray)value);
        bigip_data *items = arena_keep(env, a, calloc((size_t)count + 1, sizeof *items));
        for (jsize i = 0; items != NULL && i < count; ++i) {
            jobject item = (*env)->GetObjectArrayElement(env, (jobjectArray)value, i);
            const bool read = read_value(c, a, item, &items[i]);
            if (item != NULL) (*env)->DeleteLocalRef(env, item);
            if (!read) return false;
        }
        out->type = BIGIP_DATA_LIST;
        out->items = items;
        out->count = (size_t)count;
    } else {
        jni_throw(env, "java/lang/IllegalArgumentException", "Unknown BIG-IP value");
    }
    return !failed(c);
}

static bigip_key *key_of(JNIEnv *env, jlong device, jbyteArray kind, jbyteArray name) {
    char *kind_text = jni_copy_text(env, kind);
    char *name_text = kind_text == NULL ? NULL : jni_copy_text(env, name);
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (name_text != NULL &&
        bigip_device_key(POINTER(bigip_device, device), kind_text, name_text, &key, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        key = NULL;
    }
    free(kind_text);
    free(name_text);
    return key;
}

static void fail_with(JNIEnv *env, char *message) {
    if (!(*env)->ExceptionCheck(env)) jni_throw(env, "java/lang/IllegalStateException", message);
    bigip_parse_error_free(message);
}

// Callbacks of the program.

/* A registration in Java, which stays in memory for as long as the library uses it. */
typedef struct {
    JavaVM *vm;
    jclass type;
    jobject registration;
    jmethodID method;
} java_callback;

/* Attaches the thread only if it is not attached. */
static JNIEnv *attach(const java_callback *callback, bool *attached) {
    void *env = NULL;
    *attached = false;
    const jint found = (*callback->vm)->GetEnv(callback->vm, &env, JNI_VERSION_1_8);
    if (found == JNI_OK) return env;
    if (found == JNI_EDETACHED &&
        (*callback->vm)->AttachCurrentThreadAsDaemon(callback->vm, &env, NULL) == JNI_OK) {
        *attached = true;
        return env;
    }
    return NULL;
}

static void detach(const java_callback *callback, bool attached) {
    if (attached) (*callback->vm)->DetachCurrentThread(callback->vm);
}

static void release_callback(void *context) {
    java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env != NULL) {
        if (callback->registration != NULL) (*env)->DeleteGlobalRef(env, callback->registration);
        if (callback->type != NULL) (*env)->DeleteGlobalRef(env, callback->type);
    }
    detach(callback, attached);
    free(callback);
}

/* Returns NULL if Java has an exception. */
static java_callback *make_callback(JNIEnv *env, const char *name, const char *signature, jobject registration) {
    java_callback *callback = calloc(1, sizeof *callback);
    if (callback == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP callback");
        return NULL;
    }
    jclass type = (*env)->FindClass(env, CALLBACKS_CLASS);
    if (type != NULL) callback->method = (*env)->GetStaticMethodID(env, type, name, signature);
    if (callback->method != NULL && (*env)->GetJavaVM(env, &callback->vm) == JNI_OK) {
        callback->type = (*env)->NewGlobalRef(env, type);
        callback->registration = (*env)->NewGlobalRef(env, registration);
    }
    if (type != NULL) (*env)->DeleteLocalRef(env, type);
    if (callback->type == NULL || callback->registration == NULL) {
        if (callback->vm != NULL) release_callback(callback);
        else free(callback);
        if (!(*env)->ExceptionCheck(env)) jni_throw(env, "java/lang/IllegalStateException", "BIG-IP callback");
        return NULL;
    }
    return callback;
}

static void set_bytes(JNIEnv *env, jobjectArray array, size_t index, bigip_bytes bytes) {
    if (array == NULL || (*env)->ExceptionCheck(env)) return;
    jbyteArray value = bytes.length ? jni_bytes(env, bytes.data, bytes.length) : (*env)->NewByteArray(env, 0);
    if (value == NULL) return;
    (*env)->SetObjectArrayElement(env, array, (jsize)index, value);
    (*env)->DeleteLocalRef(env, value);
}

/* Gives a request to the driver of the program. Every failure is "no answer". */
static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    const java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env == NULL) return false;
    bool sent = false;
    if ((*env)->PushLocalFrame(env, 8) == JNI_OK) {
        jobjectArray parts = jni_text_array(env, 3 + 2 * request->header_count);
        jni_set_text(env, parts, 0, request->method);
        jni_set_text(env, parts, 1, request->target);
        set_bytes(env, parts, 2, request->body);
        for (size_t i = 0; i < request->header_count; ++i) {
            set_bytes(env, parts, 3 + 2 * i, request->headers[i].name);
            set_bytes(env, parts, 4 + 2 * i, request->headers[i].value);
        }
        if (parts != NULL && !(*env)->ExceptionCheck(env)) {
            sent = (*env)->CallStaticBooleanMethod(env, callback->type, callback->method, callback->registration,
                                                   HANDLE(answer), parts) == JNI_TRUE;
        }
        (*env)->PopLocalFrame(env, NULL);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env); // only the JVM can throw here, for example because it has no memory
        sent = false;
    }
    detach(callback, attached);
    return sent;
}

/* Copies the value that the resolver of the program gave, and overwrites each copy. */
static bool give_secret(JNIEnv *env, jobjectArray found, bigip_secret_answer *answer) {
    if ((*env)->GetArrayLength(env, found) == 0) return true; // the resolver does not have it
    jbyteArray value = (*env)->GetObjectArrayElement(env, found, 0);
    if (value == NULL) return false;
    const jsize length = (*env)->GetArrayLength(env, value);
    jbyte *data = calloc((size_t)length + 1, 1);
    bool given = false;
    if (data != NULL) {
        (*env)->GetByteArrayRegion(env, value, 0, length, data);
        given = !(*env)->ExceptionCheck(env) && bigip_secret_answer_set(answer, data, (size_t)length);
        for (volatile jbyte *byte = data; byte < data + length; ++byte) *byte = 0;
        (*env)->SetByteArrayRegion(env, value, 0, length, data);
        free(data);
    }
    (*env)->DeleteLocalRef(env, value);
    return given;
}

/* Asks the resolver of the program for one secret. Every failure is "no answer". */
static bool resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    const java_callback *callback = context;
    bool attached = false;
    JNIEnv *env = attach(callback, &attached);
    if (env == NULL) return false;
    bool resolved = false;
    if ((*env)->PushLocalFrame(env, 8) == JNI_OK) {
        const char *fields[] = {lookup->source, lookup->kind, lookup->location, lookup->version, lookup->application};
        const size_t count = sizeof fields / sizeof *fields;
        jobjectArray parts = jni_text_array(env, count + 2 * lookup->setting_count);
        for (size_t i = 0; i < count; ++i) jni_set_text(env, parts, i, fields[i]);
        for (size_t i = 0; i < lookup->setting_count; ++i) {
            jni_set_text(env, parts, count + 2 * i, lookup->settings[i].name);
            jni_set_text(env, parts, count + 2 * i + 1, lookup->settings[i].value);
        }
        jobject found = parts == NULL || (*env)->ExceptionCheck(env) ? NULL
            : (*env)->CallStaticObjectMethod(env, callback->type, callback->method, callback->registration, parts);
        if (found != NULL && !(*env)->ExceptionCheck(env)) resolved = give_secret(env, (jobjectArray)found, answer);
        (*env)->PopLocalFrame(env, NULL);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        resolved = false;
    }
    detach(callback, attached);
    return resolved;
}

/* Returns NULL if the text has a null byte, because C would lose the remaining bytes. */
static char *copy_header(JNIEnv *env, jobjectArray headers, jsize index) {
    jbyteArray source = (*env)->GetObjectArrayElement(env, headers, index);
    char *copy = jni_copy_text(env, source);
    if (copy != NULL && strlen(copy) != (size_t)(*env)->GetArrayLength(env, source)) {
        free(copy);
        copy = NULL;
    }
    (*env)->DeleteLocalRef(env, source);
    return copy;
}

JNIEXPORT jboolean JNICALL Java_io_github_bitwisecook_bigip_transport_Callbacks_00024Native_answer(
    JNIEnv *env, jclass type, jlong output, jint status, jobjectArray headers, jbyteArray body
) {
    (void)type;
    bigip_rest_answer *answer = POINTER(bigip_rest_answer, output);
    if (status < 0 || status > UINT16_MAX || !bigip_rest_answer_set_status(answer, (uint16_t)status)) return JNI_FALSE;
    const jsize count = (*env)->GetArrayLength(env, headers);
    for (jsize i = 0; i + 1 < count; i += 2) {
        char *name = copy_header(env, headers, i), *value = name == NULL ? NULL : copy_header(env, headers, i + 1);
        const bool added = value != NULL && bigip_rest_answer_add_header(answer, name, value);
        free(name);
        free(value);
        if (!added) return JNI_FALSE;
    }
    jbyte *bytes = (*env)->GetByteArrayElements(env, body, NULL);
    if (bytes == NULL) return JNI_FALSE;
    const bool added = bigip_rest_answer_add_body(answer, bytes, (size_t)(*env)->GetArrayLength(env, body));
    (*env)->ReleaseByteArrayElements(env, body, bytes, JNI_ABORT);
    return added ? JNI_TRUE : JNI_FALSE;
}

// The call of one wait.

JNIEXPORT jlong FRONT(callNew)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_call *call = bigip_call_new(0);
    if (call == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP call");
    return HANDLE(call);
}

JNIEXPORT void FRONT(callCancel)(JNIEnv *env, jclass type, jlong call) {
    (void)env;
    (void)type;
    bigip_call_cancel(CALL(call));
}

JNIEXPORT void FRONT(callFree)(JNIEnv *env, jclass type, jlong call) {
    (void)env;
    (void)type;
    bigip_call_free(POINTER(bigip_call, call));
}

// Profiles and providers.

JNIEXPORT jlong FRONT(profilesNew)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_profiles *profiles = bigip_profiles_new();
    if (profiles == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP profiles");
    return HANDLE(profiles);
}

JNIEXPORT void FRONT(profilesFree)(JNIEnv *env, jclass type, jlong profiles) {
    (void)env;
    (void)type;
    bigip_profiles_free(POINTER(bigip_profiles, profiles));
}

JNIEXPORT void FRONT(profilesAddFixture)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority,
                                         jlong fixture) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_error *error = NULL;
    if (name != NULL && bigip_profiles_add_fixture(POINTER(bigip_profiles, profiles), name,
                                                   POINTER(bigip_fixture_device, fixture), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(name);
}

JNIEXPORT void FRONT(profilesAddDriver)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority,
                                        jobject registration, jboolean verifies) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    java_callback *callback = name == NULL ? NULL
        : make_callback(env, "send", "(Ljava/lang/Object;J[[B)Z", registration);
    if (callback == NULL) {
        free(name);
        return;
    }
    char *message = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, callback, release_callback, &message);
    if (driver == NULL) {
        release_callback(callback);
        fail_with(env, message);
        free(name);
        return;
    }
    bigip_rest_driver_set_verifies_tls(driver, verifies == JNI_TRUE);
    bigip_error *error = NULL;
    if (bigip_profiles_add_driver(POINTER(bigip_profiles, profiles), name, driver, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    bigip_rest_driver_free(driver); // the profiles keep their own copy
    free(name);
}

JNIEXPORT void FRONT(profilesAddArchive)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority,
                                         jbyteArray name, jbyteArray content) {
    (void)type;
    char *place = jni_copy_text(env, authority);
    char *file = place == NULL ? NULL : jni_copy_text(env, name);
    jbyte *bytes = file == NULL ? NULL : (*env)->GetByteArrayElements(env, content, NULL);
    if (bytes != NULL) {
        const bigip_bytes data = {(const uint8_t *)bytes, (size_t)(*env)->GetArrayLength(env, content)};
        bigip_error *error = NULL;
        const bigip_result result = bigip_profiles_add_archive(POINTER(bigip_profiles, profiles), place, file,
                                                               data, &error);
        (*env)->ReleaseByteArrayElements(env, content, bytes, JNI_ABORT);
        if (result != BIGIP_SUCCEEDED) throw_error(env, error);
    }
    free(place);
    free(file);
}

JNIEXPORT jlong FRONT(profileFixture)(JNIEnv *env, jclass type, jlong fixture) {
    (void)type;
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    if (bigip_profile_fixture(POINTER(bigip_fixture_device, fixture), &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(profile);
}

JNIEXPORT jlong FRONT(profileFixtureTmsh)(JNIEnv *env, jclass type, jlong fixture) {
    (void)type;
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    if (bigip_profile_fixture_tmsh(POINTER(bigip_fixture_device, fixture), &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(profile);
}

JNIEXPORT jlong FRONT(profileDriver)(JNIEnv *env, jclass type, jobject registration, jboolean verifies) {
    (void)type;
    java_callback *callback = make_callback(env, "send", "(Ljava/lang/Object;J[[B)Z", registration);
    if (callback == NULL) return 0;
    char *message = NULL;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, callback, release_callback, &message);
    if (driver == NULL) {
        release_callback(callback);
        fail_with(env, message);
        return 0;
    }
    bigip_rest_driver_set_verifies_tls(driver, verifies == JNI_TRUE);
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    if (bigip_profile_driver(driver, &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        profile = NULL;
    }
    bigip_rest_driver_free(driver); // the profile keeps its own copy
    return HANDLE(profile);
}

JNIEXPORT jlong FRONT(profileOrdered)(JNIEnv *env, jclass type, jlongArray parts) {
    (void)type;
    const jsize count = (*env)->GetArrayLength(env, parts);
    jlong *values = count == 0 ? NULL : (*env)->GetLongArrayElements(env, parts, NULL);
    if (count != 0 && values == NULL) return 0;
    const bigip_profile **pointers = count == 0 ? NULL : calloc((size_t)count, sizeof(*pointers));
    if (count != 0 && pointers == NULL) {
        (*env)->ReleaseLongArrayElements(env, parts, values, JNI_ABORT);
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP profiles");
        return 0;
    }
    for (jsize i = 0; i < count; ++i) pointers[i] = POINTER(const bigip_profile, values[i]);
    if (values != NULL) (*env)->ReleaseLongArrayElements(env, parts, values, JNI_ABORT);
    static const bigip_profile *const none[1] = {NULL};
    bigip_profile *profile = NULL;
    bigip_error *error = NULL;
    // An empty list gives a valid array: the open refuses it with bigip.profile.drivers.
    if (bigip_profile_ordered(count == 0 ? none : pointers, (size_t)count, &profile, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        profile = NULL;
    }
    free(pointers);
    return HANDLE(profile);
}

JNIEXPORT void FRONT(profileFree)(JNIEnv *env, jclass type, jlong profile) {
    (void)env;
    (void)type;
    bigip_profile_free(POINTER(bigip_profile, profile));
}

JNIEXPORT void FRONT(profilesAdd)(JNIEnv *env, jclass type, jlong profiles, jbyteArray authority, jlong profile) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_error *error = NULL;
    if (name != NULL && bigip_profiles_add(POINTER(bigip_profiles, profiles), name,
                                           POINTER(const bigip_profile, profile), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(name);
}

JNIEXPORT jlong FRONT(providersInMemory)(JNIEnv *env, jclass type) {
    (void)type;
    bigip_providers *providers = bigip_providers_in_memory();
    if (providers == NULL) jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP providers");
    return HANDLE(providers);
}

JNIEXPORT jlong FRONT(providersJournal)(JNIEnv *env, jclass type, jbyteArray directory) {
    (void)type;
    char *path = jni_copy_text(env, directory);
    bigip_providers *providers = NULL;
    bigip_error *error = NULL;
    if (path != NULL && bigip_providers_journal(path, &providers, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        providers = NULL;
    }
    free(path);
    return HANDLE(providers);
}

JNIEXPORT void FRONT(providersSetSecrets)(JNIEnv *env, jclass type, jlong providers, jobject registration) {
    (void)type;
    java_callback *callback = make_callback(env, "resolve", "(Ljava/lang/Object;[[B)[[B", registration);
    if (callback == NULL) return;
    char *message = NULL;
    const bigip_secret_resolver *resolver = bigip_secret_resolver_new(resolve_secret, callback, release_callback,
                                                                       &message);
    if (resolver == NULL) {
        release_callback(callback);
        fail_with(env, message);
        return;
    }
    if (!bigip_providers_set_secrets(POINTER(bigip_providers, providers), resolver)) {
        jni_throw(env, "java/lang/IllegalStateException", "Cannot give the providers the resolver");
    }
    bigip_secret_resolver_free(resolver); // the providers keep their own copy
}

JNIEXPORT void FRONT(providersFree)(JNIEnv *env, jclass type, jlong providers) {
    (void)env;
    (void)type;
    bigip_providers_free(POINTER(bigip_providers, providers));
}

// The adaptor.

JNIEXPORT jlong FRONT(adaptorOpen)(JNIEnv *env, jclass type, jlong profiles, jlong providers) {
    (void)type;
    bigip_adaptor *adaptor = NULL;
    bigip_error *error = NULL;
    if (bigip_adaptor_open(POINTER(bigip_profiles, profiles), POINTER(bigip_providers, providers), NULL,
                           &adaptor, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(adaptor);
}

JNIEXPORT void FRONT(adaptorFree)(JNIEnv *env, jclass type, jlong adaptor) {
    (void)env;
    (void)type;
    bigip_adaptor_free(POINTER(bigip_adaptor, adaptor));
}

JNIEXPORT jlong FRONT(adaptorDevice)(JNIEnv *env, jclass type, jlong adaptor, jbyteArray authority) {
    (void)type;
    char *name = jni_copy_text(env, authority);
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    if (name != NULL && bigip_adaptor_device(POINTER(bigip_adaptor, adaptor), name, &device, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        device = NULL;
    }
    free(name);
    return HANDLE(device);
}

JNIEXPORT jlong FRONT(adaptorRun)(JNIEnv *env, jclass type, jlong adaptor, jbyteArray id, jlong call) {
    (void)type;
    char *name = jni_copy_text(env, id);
    bigip_run *run = NULL;
    bigip_error *error = NULL;
    if (name != NULL &&
        bigip_adaptor_run(POINTER(bigip_adaptor, adaptor), name, CALL(call), &run, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        run = NULL;
    }
    free(name);
    return HANDLE(run);
}

static jobject statuses_tree(const jni_context *c, const bigip_run_statuses *statuses) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_run_statuses_count(statuses);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, tree, i, status_tree(c, bigip_run_statuses_at(statuses, i)));
    return keep(c, tree);
}

JNIEXPORT jobjectArray FRONT(adaptorRecover)(JNIEnv *env, jclass type, jlong adaptor, jlong call) {
    (void)type;
    bigip_run_statuses *statuses = NULL;
    TREE_OR_THROW(bigip_adaptor_recover(POINTER(bigip_adaptor, adaptor), CALL(call), &statuses, &error),
                  statuses_tree, statuses, bigip_run_statuses_free);
}

// The device.

JNIEXPORT void FRONT(deviceFree)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    bigip_device_free(POINTER(bigip_device, device));
}

JNIEXPORT jobjectArray FRONT(deviceKey)(JNIEnv *env, jclass type, jlong device, jbyteArray kind, jbyteArray path) {
    (void)type;
    bigip_key *key = key_of(env, device, kind, path);
    if (key == NULL) return NULL;
    jobjectArray parts = jni_text_array(env, 2);
    jni_set_text(env, parts, 0, bigip_key_kind(key));
    jni_set_text(env, parts, 1, bigip_key_name(key));
    bigip_key_free(key);
    return parts;
}

JNIEXPORT jobjectArray FRONT(deviceLoad)(JNIEnv *env, jclass type, jlong device, jbyteArray kind,
                                         jobjectArray key_kinds, jobjectArray key_names, jobjectArray follow,
                                         jboolean whole, jlong call) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    const jsize key_count = key_kinds == NULL ? 0 : (*env)->GetArrayLength(env, key_kinds);
    bigip_key **keys = arena_keep(env, &a, calloc((size_t)key_count + 1, sizeof *keys));
    for (jsize i = 0; keys != NULL && i < key_count; ++i) {
        jbyteArray key_kind = (*env)->GetObjectArrayElement(env, key_kinds, i);
        jbyteArray key_name = (*env)->GetObjectArrayElement(env, key_names, i);
        keys[i] = key_of(env, device, key_kind, key_name);
        (*env)->DeleteLocalRef(env, key_kind);
        (*env)->DeleteLocalRef(env, key_name);
        if (keys[i] == NULL) goto done;
    }
    size_t follow_count = 0;
    const char **paths = arena_texts(env, &a, follow, &follow_count);
    const char *kind_text = arena_text(env, &a, kind);
    if (keys == NULL || (*env)->ExceptionCheck(env)) goto done;
    const bigip_load_options options = {
        .kind = kind_text,
        .keys = (const bigip_key *const *)keys,
        .key_count = (size_t)key_count,
        .follow = paths,
        .follow_count = follow_count,
        .whole = whole == JNI_TRUE,
        .call = CALL(call),
    };
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    jni_context c;
    if (bigip_device_load(POINTER(bigip_device, device), &options, &view, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else if (context_init(env, &c)) {
        tree = view_tree(&c, view);
        /* The view of Java owns the native view, for an adoption that compares with it. */
        if (tree != NULL) put(&c, tree, 3, box(&c, (int64_t)(intptr_t)view));
        if (failed(&c)) tree = NULL;
    }
    if (tree == NULL) bigip_view_free(view);
done:
    for (jsize i = 0; keys != NULL && i < key_count; ++i) bigip_key_free(keys[i]);
    arena_free(&a);
    return tree;
}

JNIEXPORT jlong FRONT(deviceTransaction)(JNIEnv *env, jclass type, jlong device, jbyteArray request_id) {
    (void)type;
    char *id = request_id == NULL ? NULL : jni_copy_text(env, request_id);
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) &&
        bigip_device_transaction(POINTER(bigip_device, device), id, &tx, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        tx = NULL;
    }
    free(id);
    return HANDLE(tx);
}

JNIEXPORT jlong FRONT(deviceRestore)(JNIEnv *env, jclass type, jlong device, jbyteArray stored) {
    (void)type;
    char *text = jni_copy_text(env, stored);
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    if (text != NULL && bigip_device_restore(POINTER(bigip_device, device), text, &tx, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        tx = NULL;
    }
    free(text);
    return HANDLE(tx);
}

JNIEXPORT void FRONT(viewFree)(JNIEnv *env, jclass type, jlong view) {
    (void)env;
    (void)type;
    bigip_view_free(POINTER(bigip_view, view));
}

// Ownership.

/* Makes the keys of a call. Returns NULL if Java has an exception; the keys that it made are freed. */
static bigip_key **keys_new(JNIEnv *env, arena *a, jlong device, jobjectArray kinds, jobjectArray names,
                            size_t *count) {
    *count = 0;
    const jsize key_count = kinds == NULL ? 0 : (*env)->GetArrayLength(env, kinds);
    bigip_key **keys = arena_keep(env, a, calloc((size_t)key_count + 1, sizeof *keys));
    for (jsize i = 0; keys != NULL && i < key_count; ++i) {
        jbyteArray kind = (*env)->GetObjectArrayElement(env, kinds, i);
        jbyteArray name = (*env)->GetObjectArrayElement(env, names, i);
        keys[i] = key_of(env, device, kind, name);
        (*env)->DeleteLocalRef(env, kind);
        (*env)->DeleteLocalRef(env, name);
        if (keys[i] == NULL) {
            for (jsize j = 0; j < i; ++j) bigip_key_free(keys[j]);
            return NULL;
        }
    }
    *count = (size_t)key_count;
    return keys;
}

static void keys_free(bigip_key **keys, size_t count) {
    for (size_t i = 0; keys != NULL && i < count; ++i) bigip_key_free(keys[i]);
}

/* Object[]{kind, name, authority, owner, Object[] managed, Long revision or null, digest, actor, approval,
 * Long at}, or NULL for no claim. */
static jobject claim_tree(const jni_context *c, const bigip_claim *claim) {
    if (claim == NULL || !frame(c)) return NULL;
    const bigip_key *key = bigip_claim_key(claim);
    jobjectArray tree = objects(c, 10);
    put(c, tree, 0, text(c, bigip_key_kind(key)));
    put(c, tree, 1, text(c, bigip_key_name(key)));
    put(c, tree, 2, text(c, bigip_claim_authority(claim)));
    put(c, tree, 3, text(c, bigip_claim_owner(claim)));
    const size_t managed_count = bigip_claim_managed_count(claim);
    jobjectArray managed = objects(c, managed_count);
    for (size_t i = 0; i < managed_count && !failed(c); ++i) {
        put(c, managed, i, text(c, bigip_claim_managed_at(claim, i)));
    }
    put(c, tree, 4, managed);
    uint64_t revision = 0;
    if (bigip_claim_revision(claim, &revision)) put(c, tree, 5, box(c, (int64_t)revision));
    put(c, tree, 6, text(c, bigip_claim_digest(claim)));
    put(c, tree, 7, text(c, bigip_claim_actor(claim)));
    put(c, tree, 8, text(c, bigip_claim_approval(claim)));
    put(c, tree, 9, box(c, (int64_t)bigip_claim_at(claim)));
    return keep(c, tree);
}

/* Object[] with one claim tree, or null, for each key. */
static jobject claims_tree(const jni_context *c, const bigip_claims *claims) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_claims_count(claims);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, tree, i, claim_tree(c, bigip_claims_at(claims, i)));
    return keep(c, tree);
}

JNIEXPORT jobjectArray FRONT(deviceAdopt)(JNIEnv *env, jclass type, jlong device, jobjectArray key_kinds,
                                          jobjectArray key_names, jbyteArray owner, jobjectArray managed,
                                          jbyteArray actor, jbyteArray approval, jlong view, jlong call) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_kinds, key_names, &key_count);
    size_t managed_count = 0;
    const char **fields = arena_texts(env, &a, managed, &managed_count);
    const bigip_adoption adoption = {
        .owner = arena_text(env, &a, owner),
        .managed = fields,
        .managed_count = managed_count,
        .actor = arena_text(env, &a, actor),
        .approval = arena_text(env, &a, approval),
        .expected = POINTER(const bigip_view, view),
        .call = CALL(call),
    };
    if (keys != NULL && !(*env)->ExceptionCheck(env)) {
        bigip_claims *claims = NULL;
        jni_context c;
        bigip_error *error = NULL;
        if (bigip_device_adopt(POINTER(bigip_device, device), (const bigip_key *const *)keys, key_count, &adoption,
                               &claims, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = claims_tree(&c, claims);
        }
        bigip_claims_free(claims);
    }
    keys_free(keys, key_count);
    arena_free(&a);
    return tree;
}

JNIEXPORT jobjectArray FRONT(deviceClaims)(JNIEnv *env, jclass type, jlong device, jobjectArray key_kinds,
                                           jobjectArray key_names) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_kinds, key_names, &key_count);
    if (keys != NULL && !(*env)->ExceptionCheck(env)) {
        bigip_claims *claims = NULL;
        jni_context c;
        bigip_error *error = NULL;
        if (bigip_device_claims(POINTER(bigip_device, device), (const bigip_key *const *)keys, key_count, &claims,
                                &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = claims_tree(&c, claims);
        }
        bigip_claims_free(claims);
    }
    keys_free(keys, key_count);
    arena_free(&a);
    return tree;
}

JNIEXPORT jobjectArray FRONT(deviceRelinquish)(JNIEnv *env, jclass type, jlong device, jobjectArray key_kinds,
                                               jobjectArray key_names, jbyteArray owner, jbyteArray actor,
                                               jbyteArray approval) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    size_t key_count = 0;
    bigip_key **keys = keys_new(env, &a, device, key_kinds, key_names, &key_count);
    const bigip_adoption adoption = {
        .owner = arena_text(env, &a, owner),
        .actor = arena_text(env, &a, actor),
        .approval = arena_text(env, &a, approval),
    };
    if (keys != NULL && !(*env)->ExceptionCheck(env)) {
        bigip_claims *claims = NULL;
        jni_context c;
        bigip_error *error = NULL;
        if (bigip_device_relinquish(POINTER(bigip_device, device), (const bigip_key *const *)keys, key_count,
                                    &adoption, &claims, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else if (context_init(env, &c)) {
            tree = claims_tree(&c, claims);
        }
        bigip_claims_free(claims);
    }
    keys_free(keys, key_count);
    arena_free(&a);
    return tree;
}

// The transaction.

JNIEXPORT void FRONT(transactionFree)(JNIEnv *env, jclass type, jlong tx) {
    (void)env;
    (void)type;
    bigip_transaction_free(POINTER(bigip_transaction, tx));
}

JNIEXPORT jbyteArray FRONT(transactionRequestId)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    return jni_text(env, bigip_transaction_request_id(POINTER(bigip_transaction, tx)));
}

JNIEXPORT void FRONT(transactionSetOwner)(JNIEnv *env, jclass type, jlong tx, jbyteArray owner) {
    (void)type;
    char *text = jni_copy_text(env, owner);
    bigip_error *error = NULL;
    if (text != NULL &&
        bigip_transaction_set_owner(POINTER(bigip_transaction, tx), text, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(text);
}

/* The parts of one edit: the key, the path, and the memory of the call. */
typedef struct {
    arena memory;
    bigip_key *key;
    const char **path;
    size_t path_count;
} edit_parts;

/* Returns false if Java has an exception. */
static bool edit_start(JNIEnv *env, edit_parts *edit, jlong device, jbyteArray kind, jbyteArray name,
                       jobjectArray path) {
    memset(edit, 0, sizeof *edit);
    edit->key = key_of(env, device, kind, name);
    if (edit->key != NULL) edit->path = arena_texts(env, &edit->memory, path, &edit->path_count);
    return !(*env)->ExceptionCheck(env);
}

static void edit_end(JNIEnv *env, edit_parts *edit, bigip_result result, bigip_error *error) {
    if (result != BIGIP_SUCCEEDED) throw_error(env, error);
    bigip_key_free(edit->key);
    arena_free(&edit->memory);
}

JNIEXPORT void FRONT(transactionSet)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                     jbyteArray name, jobjectArray path, jobject value) {
    (void)type;
    edit_parts edit;
    jni_context c;
    bigip_data data;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, kind, name, path) && context_init(env, &c) &&
        read_value(&c, &edit.memory, value, &data)) {
        result = bigip_transaction_set(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count, &data,
                                       &error);
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void FRONT(transactionClear)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                       jbyteArray name, jobjectArray path) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, kind, name, path)) {
        result = bigip_transaction_clear(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count,
                                         &error);
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void FRONT(transactionPending)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                         jbyteArray name, jobjectArray path, jbyteArray source) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, kind, name, path)) {
        const char *from = arena_text(env, &edit.memory, source);
        if (from != NULL) {
            result = bigip_transaction_pending(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count,
                                               from, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

/* Reads the fields of an add or a converge. Returns NULL if Java has an exception. */
static bigip_field_value *read_fields(const jni_context *c, arena *a, jobjectArray names, jobjectArray values,
                                      jobjectArray pending, size_t *count) {
    JNIEnv *env = c->env;
    size_t name_count = 0, pending_count = 0;
    const char **texts = arena_texts(env, a, names, &name_count);
    const char **sources = arena_texts(env, a, pending, &pending_count);
    *count = name_count;
    if (failed(c) || pending_count != name_count) return NULL;
    bigip_field_value *fields = arena_keep(env, a, calloc(name_count + 1, sizeof *fields));
    for (size_t i = 0; fields != NULL && i < name_count; ++i) {
        fields[i].name = texts[i];
        fields[i].pending = sources[i];
        jobject value = (*env)->GetObjectArrayElement(env, values, (jsize)i);
        const bool read = read_value(c, a, value, &fields[i].value);
        if (value != NULL) (*env)->DeleteLocalRef(env, value);
        if (!read) return NULL;
    }
    return fields;
}

JNIEXPORT void FRONT(transactionAdd)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                     jbyteArray name, jobjectArray names, jobjectArray values, jobjectArray pending) {
    (void)type;
    edit_parts edit;
    jni_context c;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    size_t count = 0;
    if (edit_start(env, &edit, device, kind, name, NULL) && context_init(env, &c)) {
        const bigip_field_value *fields = read_fields(&c, &edit.memory, names, values, pending, &count);
        if (fields != NULL) {
            result = bigip_transaction_add(POINTER(bigip_transaction, tx), edit.key, fields, count, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void FRONT(transactionDelete)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                        jbyteArray name) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, kind, name, NULL)) {
        result = bigip_transaction_delete(POINTER(bigip_transaction, tx), edit.key, &error);
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void FRONT(transactionActivation)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                            jbyteArray name, jbyteArray mode) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, kind, name, NULL)) {
        const char *text = arena_text(env, &edit.memory, mode);
        if (text != NULL) {
            result = bigip_transaction_activation(POINTER(bigip_transaction, tx), edit.key, text, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void FRONT(transactionConverge)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                          jbyteArray name, jobjectArray names, jobjectArray values,
                                          jobjectArray pending, jobjectArray managed) {
    (void)type;
    edit_parts edit;
    jni_context c;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    size_t count = 0, managed_count = 0;
    if (edit_start(env, &edit, device, kind, name, NULL) && context_init(env, &c)) {
        const bigip_field_value *fields = read_fields(&c, &edit.memory, names, values, pending, &count);
        const char **managed_fields = arena_texts(env, &edit.memory, managed, &managed_count);
        if (fields != NULL && !failed(&c)) {
            result = bigip_transaction_converge(POINTER(bigip_transaction, tx), edit.key, fields, count,
                                                managed_fields, managed_count, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT void FRONT(transactionSecret)(JNIEnv *env, jclass type, jlong tx, jlong device, jbyteArray kind,
                                        jbyteArray name, jobjectArray path, jbyteArray secret, jbyteArray source,
                                        jbyteArray version) {
    (void)type;
    edit_parts edit;
    bigip_error *error = NULL;
    bigip_result result = BIGIP_SUCCEEDED;
    if (edit_start(env, &edit, device, kind, name, path)) {
        const bigip_secret_token token = {
            arena_text(env, &edit.memory, secret),
            arena_text(env, &edit.memory, source),
            arena_text(env, &edit.memory, version),
        };
        if (!(*env)->ExceptionCheck(env)) {
            result = bigip_transaction_secret(POINTER(bigip_transaction, tx), edit.key, edit.path, edit.path_count,
                                              &token, &error);
        }
    }
    edit_end(env, &edit, result, error);
}

JNIEXPORT jbyteArray FRONT(transactionStored)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    char *stored = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_stored(POINTER(bigip_transaction, tx), &stored, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return NULL;
    }
    jbyteArray text = jni_text(env, stored);
    bigip_text_free(stored);
    return text;
}

JNIEXPORT void FRONT(transactionLoad)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_load(POINTER(bigip_transaction, tx), CALL(call), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jobjectArray FRONT(transactionPreview)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_preview *preview = NULL;
    TREE_OR_THROW(bigip_transaction_preview(POINTER(bigip_transaction, tx), &preview, &error), preview_tree,
                  preview, bigip_preview_free);
}

static jobject errors_tree(const jni_context *c, const bigip_errors *errors) {
    if (!frame(c)) return NULL;
    const size_t count = bigip_errors_count(errors);
    jobjectArray tree = objects(c, count);
    for (size_t i = 0; i < count && !failed(c); ++i) put(c, tree, i, error_tree(c, bigip_errors_at(errors, i)));
    return keep(c, tree);
}

JNIEXPORT jobjectArray FRONT(transactionCheck)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_errors *errors = NULL;
    TREE_OR_THROW(bigip_transaction_check(POINTER(bigip_transaction, tx), &errors, &error), errors_tree, errors,
                  bigip_errors_free);
}

JNIEXPORT void FRONT(transactionAcceptIrreversible)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_accept_irreversible(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void FRONT(transactionAcceptOrdered)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_accept_ordered(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT void FRONT(transactionForbidIrreversible)(JNIEnv *env, jclass type, jlong tx) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_forbid_irreversible(POINTER(bigip_transaction, tx), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jobjectArray FRONT(transactionQualify)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_preview *preview = NULL;
    TREE_OR_THROW(bigip_transaction_qualify(POINTER(bigip_transaction, tx), CALL(call), &preview, &error),
                  preview_tree, preview, bigip_preview_free);
}

JNIEXPORT jlong FRONT(transactionSubmit)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_run *run = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_submit(POINTER(bigip_transaction, tx), CALL(call), &run, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(run);
}

JNIEXPORT jlong FRONT(transactionCommit)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_commit(POINTER(bigip_transaction, tx), CALL(call), &outcome, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(outcome);
}

JNIEXPORT jlong FRONT(transactionPrepare)(JNIEnv *env, jclass type, jlong tx, jlong call) {
    (void)type;
    bigip_prepared *prepared = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_prepare(POINTER(bigip_transaction, tx), CALL(call), &prepared, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(prepared);
}

JNIEXPORT void FRONT(transactionSetHoldLimit)(JNIEnv *env, jclass type, jlong tx, jlong seconds) {
    (void)type;
    bigip_error *error = NULL;
    if (bigip_transaction_set_hold_limit(POINTER(bigip_transaction, tx), (uint64_t)seconds, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
}

JNIEXPORT jlong FRONT(transactionRun)(JNIEnv *env, jclass type, jlong tx) {
    (void)env;
    (void)type;
    bigip_run *run = NULL;
    return bigip_transaction_run(POINTER(bigip_transaction, tx), &run) ? HANDLE(run) : 0;
}

// The prepared transaction.

JNIEXPORT void FRONT(preparedFree)(JNIEnv *env, jclass type, jlong prepared) {
    (void)env;
    (void)type;
    bigip_prepared_free(POINTER(bigip_prepared, prepared));
}

JNIEXPORT jlong FRONT(preparedRun)(JNIEnv *env, jclass type, jlong prepared) {
    (void)type;
    bigip_run *run = NULL;
    if (!bigip_prepared_run(POINTER(bigip_prepared, prepared), &run)) {
        jni_throw(env, "java/lang/IllegalStateException", "The prepared transaction has no run");
        return 0;
    }
    return HANDLE(run);
}

JNIEXPORT jobjectArray FRONT(preparedPreview)(JNIEnv *env, jclass type, jlong prepared) {
    (void)type;
    bigip_preview *preview = NULL;
    if (!bigip_prepared_preview(POINTER(bigip_prepared, prepared), &preview)) {
        jni_throw(env, "java/lang/IllegalStateException", "The prepared transaction has no preview");
        return NULL;
    }
    jni_context c;
    jobject tree = context_init(env, &c) ? preview_tree(&c, preview) : NULL;
    bigip_preview_free(preview);
    return tree;
}

JNIEXPORT jlong FRONT(preparedCommit)(JNIEnv *env, jclass type, jlong prepared, jlong call) {
    (void)type;
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    if (bigip_prepared_commit(POINTER(bigip_prepared, prepared), CALL(call), &outcome, &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(outcome);
}

JNIEXPORT jobjectArray FRONT(preparedStop)(JNIEnv *env, jclass type, jlong prepared, jlong call) {
    (void)type;
    bigip_run_status *status = NULL;
    TREE_OR_THROW(bigip_prepared_stop(POINTER(bigip_prepared, prepared), CALL(call), &status, &error),
                  status_tree, status, bigip_run_status_free);
}

// The run and its outcome.

JNIEXPORT void FRONT(runFree)(JNIEnv *env, jclass type, jlong run) {
    (void)env;
    (void)type;
    bigip_run_free(POINTER(bigip_run, run));
}

JNIEXPORT jbyteArray FRONT(runId)(JNIEnv *env, jclass type, jlong run) {
    (void)type;
    return jni_text(env, bigip_run_id(POINTER(bigip_run, run)));
}

JNIEXPORT jobjectArray FRONT(runStatus)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_run_status *status = NULL;
    TREE_OR_THROW(bigip_run_status_of(POINTER(bigip_run, run), CALL(call), &status, &error), status_tree, status,
                  bigip_run_status_free);
}

JNIEXPORT jlong FRONT(runOutcome)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_outcome *outcome = NULL;
    bigip_error *error = NULL;
    if (bigip_run_outcome(POINTER(bigip_run, run), CALL(call), &outcome, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(outcome);
}

JNIEXPORT jobjectArray FRONT(runStop)(JNIEnv *env, jclass type, jlong run, jlong call) {
    (void)type;
    bigip_run_status *status = NULL;
    TREE_OR_THROW(bigip_run_stop(POINTER(bigip_run, run), CALL(call), &status, &error), status_tree, status,
                  bigip_run_status_free);
}

JNIEXPORT void FRONT(outcomeFree)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_free(POINTER(bigip_outcome, outcome));
}

JNIEXPORT jboolean FRONT(outcomeCommitted)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    return bigip_outcome_committed(POINTER(bigip_outcome, outcome)) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jbyteArray FRONT(outcomeAttempt)(JNIEnv *env, jclass type, jlong outcome) {
    (void)type;
    return jni_text(env, bigip_outcome_attempt(POINTER(bigip_outcome, outcome)));
}

JNIEXPORT jlong FRONT(outcomeRun)(JNIEnv *env, jclass type, jlong outcome) {
    (void)type;
    bigip_run *run = NULL;
    if (!bigip_outcome_run(POINTER(bigip_outcome, outcome), &run)) {
        jni_throw(env, "java/lang/IllegalStateException", "The outcome has no run");
        return 0;
    }
    return HANDLE(run);
}

JNIEXPORT void FRONT(outcomeAcceptIrreversible)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_accept_irreversible(POINTER(bigip_outcome, outcome));
}

JNIEXPORT void FRONT(outcomeAcceptOrdered)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_accept_ordered(POINTER(bigip_outcome, outcome));
}

JNIEXPORT void FRONT(outcomeForbidIrreversible)(JNIEnv *env, jclass type, jlong outcome) {
    (void)env;
    (void)type;
    bigip_outcome_forbid_irreversible(POINTER(bigip_outcome, outcome));
}

JNIEXPORT jlong FRONT(outcomeRevert)(JNIEnv *env, jclass type, jlong outcome, jlong call) {
    (void)type;
    bigip_outcome *reverted = NULL;
    bigip_error *error = NULL;
    if (bigip_outcome_revert(POINTER(bigip_outcome, outcome), CALL(call), &reverted, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
        return 0;
    }
    return HANDLE(reverted);
}

// The fixture device, for tests.

JNIEXPORT jlong FIXTURE(pool)(JNIEnv *env, jclass type, jbyteArray pool, jobjectArray names, jlongArray ratios) {
    (void)type;
    arena a = {0};
    size_t count = 0;
    const char *name = arena_text(env, &a, pool);
    const char **members = arena_texts(env, &a, names, &count);
    bigip_fixture_member *rows = arena_keep(env, &a, calloc(count + 1, sizeof *rows));
    jlong *values = rows == NULL ? NULL : (*env)->GetLongArrayElements(env, ratios, NULL);
    bigip_fixture_device *device = NULL;
    if (values != NULL && name != NULL) {
        for (size_t i = 0; i < count; ++i) rows[i] = (bigip_fixture_member){members[i], values[i]};
        bigip_error *error = NULL;
        if (bigip_fixture_device_pool(name, rows, count, &device, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
            device = NULL;
        }
    }
    if (values != NULL) (*env)->ReleaseLongArrayElements(env, ratios, values, JNI_ABORT);
    arena_free(&a);
    return HANDLE(device);
}

JNIEXPORT jlong FIXTURE(verified)(JNIEnv *env, jclass type, jlong device) {
    (void)type;
    bigip_fixture_device *copy = bigip_fixture_device_verified(POINTER(bigip_fixture_device, device));
    if (copy == NULL) jni_throw(env, "java/lang/IllegalStateException", "Cannot copy the fixture");
    return HANDLE(copy);
}

JNIEXPORT jboolean FIXTURE(addMonitor)(JNIEnv *env, jclass type, jlong device, jbyteArray name, jlong interval) {
    (void)type;
    char *monitor = jni_copy_text(env, name);
    const bool added = monitor != NULL &&
        bigip_fixture_device_add_monitor(POINTER(bigip_fixture_device, device), monitor, interval);
    free(monitor);
    return added ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jlongArray FIXTURE(ratio)(JNIEnv *env, jclass type, jlong device, jbyteArray pool, jbyteArray member) {
    (void)type;
    char *pool_name = jni_copy_text(env, pool);
    char *member_name = pool_name == NULL ? NULL : jni_copy_text(env, member);
    int64_t ratio = 0;
    jlongArray output = NULL;
    if (member_name != NULL &&
        bigip_fixture_device_ratio(POINTER(bigip_fixture_device, device), pool_name, member_name, &ratio)) {
        output = (*env)->NewLongArray(env, 1);
        const jlong value = ratio;
        if (output != NULL) (*env)->SetLongArrayRegion(env, output, 0, 1, &value);
    }
    free(pool_name);
    free(member_name);
    return output;
}

JNIEXPORT jboolean FIXTURE(addPortal)(JNIEnv *env, jclass type, jlong device, jbyteArray profile) {
    (void)type;
    char *name = jni_copy_text(env, profile);
    const bool added = name != NULL && bigip_fixture_device_add_portal(POINTER(bigip_fixture_device, device), name);
    free(name);
    return added ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean FIXTURE(serve)(JNIEnv *env, jclass type, jlong device, jbyteArray virtual_server,
                                  jbyteArray profile) {
    (void)type;
    char *name = jni_copy_text(env, virtual_server);
    char *used = name == NULL ? NULL : jni_copy_text(env, profile);
    const bool served =
        used != NULL && bigip_fixture_device_serve(POINTER(bigip_fixture_device, device), name, used);
    free(used);
    free(name);
    return served ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jlong FIXTURE(virtualProfiles)(JNIEnv *env, jclass type, jlong device, jbyteArray virtual_server) {
    (void)type;
    char *name = jni_copy_text(env, virtual_server);
    const size_t count =
        name == NULL ? 0 : bigip_fixture_device_virtual_profiles(POINTER(bigip_fixture_device, device), name);
    free(name);
    return (jlong)count;
}

JNIEXPORT jlong FIXTURE(locks)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    return (jlong)bigip_fixture_device_locks(POINTER(bigip_fixture_device, device));
}

JNIEXPORT jboolean FIXTURE(hasPassword)(JNIEnv *env, jclass type, jlong device, jbyteArray monitor) {
    (void)type;
    char *name = jni_copy_text(env, monitor);
    const bool has = name != NULL && bigip_fixture_device_has_password(POINTER(bigip_fixture_device, device), name);
    free(name);
    return has ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jint FIXTURE(commits)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    return (jint)bigip_fixture_device_commits(POINTER(bigip_fixture_device, device));
}

JNIEXPORT jlong FIXTURE(writes)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    return (jlong)bigip_fixture_device_writes(POINTER(bigip_fixture_device, device));
}

/* Copies bytes to the arena, with a NUL after them. A NULL array gives no bytes. */
static bigip_bytes arena_bytes(JNIEnv *env, arena *a, jbyteArray source) {
    bigip_bytes bytes = {NULL, 0};
    if (source == NULL || (*env)->ExceptionCheck(env)) return bytes;
    const jsize length = (*env)->GetArrayLength(env, source);
    uint8_t *copy = arena_keep(env, a, calloc((size_t)length + 1, 1));
    if (copy == NULL) return bytes;
    (*env)->GetByteArrayRegion(env, source, 0, length, (jbyte *)copy);
    bytes.data = length ? copy : NULL;
    bytes.length = (size_t)length;
    return bytes;
}

/* Object[]{Long status, byte[][] header names and values, byte[] body}. */
static jobject reply_tree(const jni_context *c, const bigip_rest_response *reply) {
    if (!frame(c)) return NULL;
    JNIEnv *env = c->env;
    jobjectArray tree = objects(c, 3);
    put(c, tree, 0, box(c, bigip_rest_response_status(reply)));
    const size_t count = bigip_rest_response_header_count(reply);
    jobjectArray headers = failed(c) || count > INT32_MAX / 2 ? NULL : jni_text_array(env, 2 * count);
    for (size_t i = 0; headers != NULL && i < count && !failed(c); ++i) {
        bigip_rest_header header;
        if (!bigip_rest_response_header(reply, i, &header)) {
            jni_throw(env, "java/lang/IllegalStateException", "missing native REST header");
            break;
        }
        set_bytes(env, headers, 2 * i, header.name);
        set_bytes(env, headers, 2 * i + 1, header.value);
    }
    if (headers == NULL && !failed(c)) jni_throw(env, "java/lang/IllegalArgumentException", "too many REST headers");
    put(c, tree, 1, headers);
    const bigip_bytes body = bigip_rest_response_body(reply);
    if (!failed(c)) {
        put(c, tree, 2, body.length ? jni_bytes(env, body.data, body.length) : (*env)->NewByteArray(env, 0));
    }
    return keep(c, tree);
}

/* Overwrites the copy of a body, which can have the value of a secret. */
static void wipe(bigip_bytes bytes) {
    volatile uint8_t *data = (volatile uint8_t *)(uintptr_t)bytes.data;
    for (size_t i = 0; data != NULL && i < bytes.length; ++i) data[i] = 0;
}

JNIEXPORT jobjectArray FIXTURE(exchange)(JNIEnv *env, jclass type, jlong device, jbyteArray method,
                                         jbyteArray target, jobjectArray headers, jbyteArray body) {
    (void)type;
    arena a = {0};
    jobject tree = NULL;
    bigip_rest_message message = {0};
    message.method = arena_text(env, &a, method);
    message.target = message.method == NULL ? NULL : arena_text(env, &a, target);
    const jsize entries = headers == NULL ? 0 : (*env)->GetArrayLength(env, headers);
    const size_t count = (size_t)entries / 2;
    bigip_rest_header *rows = message.target == NULL ? NULL : arena_keep(env, &a, calloc(count + 1, sizeof *rows));
    for (size_t i = 0; rows != NULL && i < 2 * count && !(*env)->ExceptionCheck(env); ++i) {
        jbyteArray part = (*env)->GetObjectArrayElement(env, headers, (jsize)i);
        const bigip_bytes bytes = arena_bytes(env, &a, part);
        if (part != NULL) (*env)->DeleteLocalRef(env, part);
        if (i % 2 == 0) rows[i / 2].name = bytes;
        else rows[i / 2].value = bytes;
    }
    message.headers = rows;
    message.header_count = count;
    message.body = arena_bytes(env, &a, body);
    jni_context c;
    if (rows != NULL && !(*env)->ExceptionCheck(env) && context_init(env, &c)) {
        const bigip_rest_response *reply = NULL;
        bigip_error *error = NULL;
        if (bigip_fixture_device_exchange(POINTER(bigip_fixture_device, device), &message, &reply, &error) !=
            BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else {
            tree = reply_tree(&c, reply);
        }
        bigip_rest_response_free(reply);
    }
    wipe(message.body);
    arena_free(&a);
    return tree;
}

JNIEXPORT void FIXTURE(free)(JNIEnv *env, jclass type, jlong device) {
    (void)env;
    (void)type;
    bigip_fixture_device_free(POINTER(bigip_fixture_device, device));
}

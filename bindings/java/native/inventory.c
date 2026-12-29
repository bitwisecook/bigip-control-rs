// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_Driver_Native.h"
#include "io_github_bitwisecook_bigip_adaptor_InventorySnapshot_Native.h"
#include "io_github_bitwisecook_bigip_adaptor_InventoryScan_Native.h"
#include "arena.h"

#define SNAPSHOT "io/github/bitwisecook/bigip/adaptor/InventorySnapshot"
#define SCAN "io/github/bitwisecook/bigip/adaptor/InventoryScan"

static bool capture(JNIEnv *env, const bigip_driver *driver, const bigip_providers *providers,
                    jobjectArray projection, const jint limits[2], const bigip_call *call,
                    bigip_rest_inventory **inventory) {
    arena memory = {0};
    size_t count = 0;
    const char **fields = arena_texts(env, &memory, projection, &count);
    bool ok = false;
    if (!(*env)->ExceptionCheck(env)) {
        if (count < 3 || limits[0] <= 0 || limits[1] <= 0) {
            jni_throw(env, "java/lang/IllegalArgumentException", "Invalid inventory projection");
        } else {
            bigip_rest_inventory_request request = {
                .authority = fields[0], .kind = fields[1], .partition = fields[2],
                .fields = fields + 3, .field_count = count - 3,
                .page_size = (size_t)limits[0], .max_rows = (size_t)limits[1],
            };
            bigip_error *error = NULL;
            ok = bigip_driver_inventory_rest(driver, providers, &request, call, inventory, &error) == BIGIP_SUCCEEDED;
            if (!ok) throw_error(env, error);
        }
    }
    arena_free(&memory);
    return ok;
}

static jobject snapshot_object(JNIEnv *env, const bigip_inventory_snapshot *snapshot,
                               const bigip_rest_inventory *first, uint64_t oldest) {
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    jclass type = (*env)->FindClass(env, SNAPSHOT);
    if (type == NULL) return NULL;
    jmethodID constructor = (*env)->GetMethodID(env, type, "<init>", "(J[Ljava/lang/Object;)V");
    if (constructor == NULL) return NULL;
    jobjectArray identity = objects(&c, 5);
    put(&c, identity, 0, text(&c, bigip_rest_inventory_authority(first)));
    put(&c, identity, 1, text(&c, bigip_rest_inventory_member(first)));
    put(&c, identity, 2, text(&c, bigip_rest_inventory_version(first)));
    put(&c, identity, 3, text(&c, bigip_rest_inventory_build(first)));
    put(&c, identity, 4, box(&c, (int64_t)oldest));
    return failed(&c) ? NULL : (*env)->NewObject(env, type, constructor, HANDLE(snapshot), identity);
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Driver_00024Native_inventorySnapshot(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jobjectArray projections, jintArray limits, jlong call
) {
    (void)type;
    const jsize count = (*env)->GetArrayLength(env, projections);
    const jsize limit_count = (*env)->GetArrayLength(env, limits);
    if (count == 0 || limit_count % 2 != 0 || count != limit_count / 2) {
        jni_throw(env, "java/lang/IllegalArgumentException", "Invalid inventory capture list");
        return NULL;
    }
    arena memory = {0};
    const bigip_rest_inventory **inputs = arena_keep(env, &memory, calloc((size_t)count, sizeof *inputs));
    if (inputs == NULL) return NULL;
    jobject result = NULL;
    uint64_t oldest = UINT64_MAX;
    jsize i = 0;
    for (; i < count; ++i) {
        jint pair[2];
        (*env)->GetIntArrayRegion(env, limits, 2 * i, 2, pair);
        if ((*env)->ExceptionCheck(env)) break;
        jobjectArray projection = (*env)->GetObjectArrayElement(env, projections, i);
        if ((*env)->ExceptionCheck(env)) break;
        bigip_rest_inventory *inventory = NULL;
        bool ok = capture(env, POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                          projection, pair, CALL(call), &inventory);
        if (projection != NULL) (*env)->DeleteLocalRef(env, projection);
        inputs[i] = inventory;
        if (!ok) break;
        uint64_t time = bigip_rest_inventory_read_at_ms(inventory);
        if (time < oldest) oldest = time;
    }
    if (i == count) {
        bigip_inventory_snapshot *snapshot = NULL;
        bigip_error *error = NULL;
        if (bigip_inventory_snapshot_new(inputs, (size_t)count, CALL(call), &snapshot, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else {
            result = snapshot_object(env, snapshot, inputs[0], oldest);
        }
        if (result == NULL) bigip_inventory_snapshot_free(snapshot);
    }
    for (jsize n = 0; n < count; ++n) bigip_rest_inventory_free(inputs[n]);
    arena_free(&memory);
    return result;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventorySnapshot_00024Native_snapshotFree(
    JNIEnv *env, jclass type, jlong snapshot
) {
    (void)env;
    (void)type;
    bigip_inventory_snapshot_free(POINTER(const bigip_inventory_snapshot, snapshot));
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventorySnapshot_00024Native_observation(
    JNIEnv *env, jclass type, jlong snapshot, jobjectArray texts
) {
    (void)type;
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    bigip_key *key = key_of(env, 0, texts);
    if (key == NULL) return NULL;
    const bigip_view *view = bigip_inventory_snapshot_view(POINTER(const bigip_inventory_snapshot, snapshot));
    jobject result = observation_tree(&c, bigip_view_get(view, key));
    bigip_key_free(key);
    return result;
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventorySnapshot_00024Native_link(
    JNIEnv *env, jclass type, jlong snapshot, jobjectArray texts, jbyteArray field
) {
    (void)type;
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    arena memory = {0};
    const char *name = arena_text(env, &memory, field);
    bigip_key *key = name == NULL ? NULL : key_of(env, 0, texts);
    const bigip_observation *target = NULL;
    bigip_inventory_link state;
    bigip_error *error = NULL;
    jobjectArray result = NULL;
    if (key != NULL) {
        if (bigip_inventory_snapshot_link(POINTER(const bigip_inventory_snapshot, snapshot), key,
                                          name, &target, &state, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        } else {
            result = objects(&c, 2);
            put(&c, result, 0, box(&c, state));
            put(&c, result, 1, observation_tree(&c, target));
        }
    }
    bigip_key_free(key);
    arena_free(&memory);
    return result;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventorySnapshot_00024Native_scan(
    JNIEnv *env, jclass type, jlong snapshot, jbyteArray kind, jbyteArray partition, jobjectArray fields, jlong call
) {
    (void)type;
    arena memory = {0};
    bigip_inventory_query query = {
        .kind = arena_text(env, &memory, kind), .partition = arena_text(env, &memory, partition),
        .project_fields = fields != NULL,
    };
    query.fields = arena_texts(env, &memory, fields, &query.field_count);
    bigip_inventory_scan *scan = NULL;
    bigip_error *error = NULL;
    if (!(*env)->ExceptionCheck(env) &&
        bigip_inventory_snapshot_scan(POINTER(const bigip_inventory_snapshot, snapshot), &query,
                                      CALL(call), &scan, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    arena_free(&memory);
    return HANDLE(scan);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventorySnapshot_00024Native_search(
    JNIEnv *env, jclass type, jlong snapshot, jbyteArray document, jlong call
) {
    (void)type;
    arena memory = {0};
    const char *query = arena_text(env, &memory, document);
    bigip_inventory_scan *scan = NULL;
    bigip_error *error = NULL;
    if (query != NULL &&
        bigip_inventory_snapshot_search_json(POINTER(const bigip_inventory_snapshot, snapshot), query,
                                             CALL(call), &scan, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    arena_free(&memory);
    return HANDLE(scan);
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventoryScan_00024Native_scanFree(
    JNIEnv *env, jclass type, jlong scan
) {
    (void)env;
    (void)type;
    bigip_inventory_scan_free(POINTER(const bigip_inventory_scan, scan));
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventoryScan_00024Native_cursorFree(
    JNIEnv *env, jclass type, jlong cursor
) {
    (void)env;
    (void)type;
    bigip_inventory_cursor_free(POINTER(const bigip_inventory_cursor, cursor));
}

JNIEXPORT jboolean JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventoryScan_00024Native_hasCoverage(
    JNIEnv *env, jclass type, jlong scan
) {
    (void)env;
    (void)type;
    return bigip_inventory_scan_has_coverage(POINTER(const bigip_inventory_scan, scan));
}

JNIEXPORT jboolean JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventoryScan_00024Native_sharesRevision(
    JNIEnv *env, jclass type, jlong first, jlong second
) {
    (void)env;
    (void)type;
    return bigip_inventory_scans_share_revision(POINTER(const bigip_inventory_scan, first),
                                                POINTER(const bigip_inventory_scan, second));
}

static jobject page_object(JNIEnv *env, const bigip_inventory_page *page) {
    jni_context c;
    if (!context_init(env, &c)) return NULL;
    jclass type = (*env)->FindClass(env, SCAN);
    if (type == NULL) return NULL;
    jmethodID decode = (*env)->GetStaticMethodID(env, type, "decode", "([Ljava/lang/Object;J)L" SCAN "$Page;");
    if (decode == NULL) return NULL;
    size_t count = bigip_inventory_page_count(page);
    jobjectArray rows = objects(&c, count);
    for (size_t i = 0; i < count && !failed(&c); ++i) {
        put(&c, rows, i, observation_tree(&c, bigip_inventory_page_at(page, i)));
    }
    if (failed(&c)) return NULL;
    bigip_inventory_cursor *next = bigip_inventory_cursor_copy(bigip_inventory_page_next(page));
    jobject result = (*env)->CallStaticObjectMethod(env, type, decode, rows, HANDLE(next));
    if ((*env)->ExceptionCheck(env) || result == NULL) {
        bigip_inventory_cursor_free(next);
        return NULL;
    }
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_adaptor_InventoryScan_00024Native_page(
    JNIEnv *env, jclass type, jlong scan, jint limit, jlong after, jlong call
) {
    (void)type;
    bigip_inventory_page *page = NULL;
    bigip_error *error = NULL;
    jobject result = NULL;
    if (bigip_inventory_scan_page(POINTER(const bigip_inventory_scan, scan), (size_t)limit,
                                  POINTER(const bigip_inventory_cursor, after), CALL(call),
                                  &page, &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    } else {
        result = page_object(env, page);
    }
    bigip_inventory_page_free(page);
    return result;
}

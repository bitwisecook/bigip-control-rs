// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_Declared_Native.h"
#include "statistics.h"

#define RESULT "io/github/bitwisecook/bigip/driver/Declared$NativeResult"

/*
 * The texts and numbers of one result, in the order in which Declared.java reads them. The
 * texts belong to the native result.
 */
typedef struct {
    bigip_bytes *texts;
    jint *numbers;
    size_t text_count, text_capacity, number_count, number_capacity;
    bool failed;
} rows;

static bool grow(void **data, size_t count, size_t *capacity, size_t width) {
    if (count < *capacity) return true;
    size_t wanted = *capacity == 0 ? 16 : *capacity * 2;
    void *larger = realloc(*data, wanted * width);
    if (larger == NULL) return false;
    *data = larger;
    *capacity = wanted;
    return true;
}

static void add_text(rows *output, bigip_bytes text) {
    if (!grow((void **)&output->texts, output->text_count, &output->text_capacity, sizeof(*output->texts))) {
        output->failed = true;
        return;
    }
    output->texts[output->text_count++] = text;
}

static void add_number(rows *output, size_t number) {
    if (number > INT_MAX ||
        !grow((void **)&output->numbers, output->number_count, &output->number_capacity, sizeof(*output->numbers))) {
        output->failed = true;
        return;
    }
    output->numbers[output->number_count++] = (jint)number;
}

static void add_member(rows *output, bigip_declared_member member) {
    add_text(output, member.kind);
    add_text(output, member.name);
}

static void add_device(rows *output, const bigip_read_device *device) {
    add_text(output, device->member);
    add_text(output, device->version);
    add_text(output, device->build);
}

static void add_comparison(rows *output, const bigip_declared_comparison *comparison) {
    bigip_declared_comparison_view view;
    bool present = bigip_declared_comparison_counts(comparison, &view);
    add_number(output, present);
    if (!present) return;
    bigip_declared_member member;
    add_number(output, view.missing);
    for (size_t i = 0; bigip_declared_comparison_missing(comparison, i, &member); ++i) add_member(output, member);
    add_number(output, view.unexpected);
    for (size_t i = 0; bigip_declared_comparison_unexpected(comparison, i, &member); ++i) add_member(output, member);
    add_number(output, view.unconfirmed);
    bigip_declared_unconfirmed row;
    for (size_t i = 0; bigip_declared_comparison_unconfirmed(comparison, i, &row); ++i) {
        add_member(output, row.resource);
        add_text(output, row.property);
        add_number(output, row.doubt);
    }
    add_number(output, view.incomplete);
}

/* Copies the rows to Java, and releases the two lists. */
static jobject finish(JNIEnv *env, rows *output) {
    jobject result = NULL;
    if (output->failed || output->text_count > INT_MAX) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP application result");
        goto done;
    }
    jclass bytes = (*env)->FindClass(env, "[B");
    jclass type = bytes == NULL ? NULL : (*env)->FindClass(env, RESULT);
    jmethodID constructor = type == NULL ? NULL : (*env)->GetMethodID(env, type, "<init>", "([[B[I)V");
    if (constructor == NULL) goto done;
    jobjectArray texts = (*env)->NewObjectArray(env, (jsize)output->text_count, bytes, NULL);
    if (texts == NULL) goto done;
    for (size_t i = 0; i < output->text_count; ++i) {
        jbyteArray text = optional_text(env, output->texts[i]);
        if (text == NULL) goto done;
        (*env)->SetObjectArrayElement(env, texts, (jsize)i, text);
        (*env)->DeleteLocalRef(env, text);
    }
    jintArray numbers = (*env)->NewIntArray(env, (jsize)output->number_count);
    if (numbers == NULL) goto done;
    if (output->number_count != 0) {
        (*env)->SetIntArrayRegion(env, numbers, 0, (jsize)output->number_count, output->numbers);
    }
    result = (*env)->NewObject(env, type, constructor, texts, numbers);
done:
    free(output->texts);
    free(output->numbers);
    return result;
}

static void add_application(rows *output, const bigip_declared_read *read) {
    bigip_declared_read_view view;
    bool exists = bigip_declared_read_info(read, &view) && view.exists;
    add_number(output, exists);
    if (!exists) return;
    add_text(output, view.application);
    add_text(output, view.settings);
    add_number(output, view.incomplete);
    add_number(output, view.resource_count);
    bigip_declared_object object;
    for (size_t i = 0; bigip_declared_read_resource(read, i, &object); ++i) {
        add_text(output, object.kind);
        add_text(output, object.path);
        add_text(output, object.properties);
    }
}

static void add_blocker(rows *output, const bigip_declared_blocker *blocker) {
    add_number(output, blocker->reason);
    add_text(output, blocker->message);
    add_text(output, blocker->partition);
    add_member(output, blocker->resource);
}

/* Throws the Java exception for a failure that has fields, and releases the error and the failure. */
static void fail_declared(JNIEnv *env, jclass type, bigip_read_status status, char *error,
                          const bigip_declared_failure *failure) {
    bigip_declared_failure_view view;
    if (!bigip_declared_failure_info(failure, &view)) {
        fail_sample(env, type, status, error);
        return;
    }
    rows output = {0};
    add_number(&output, view.reason);
    add_number(&output, view.field_count);
    bigip_declared_field field;
    for (size_t i = 0; bigip_declared_failure_field(failure, i, &field); ++i) {
        add_text(&output, field.name);
        add_text(&output, field.value);
    }
    add_number(&output, view.outcome);
    add_number(&output, view.delivery);
    add_text(&output, view.application);
    add_number(&output, view.blocker_count);
    bigip_declared_blocker blocker;
    for (size_t i = 0; bigip_declared_failure_blocker(failure, i, &blocker); ++i) add_blocker(&output, &blocker);
    add_application(&output, bigip_declared_failure_observed(failure));
    jobject fields = finish(env, &output);
    jmethodID method = fields == NULL
        ? NULL : (*env)->GetStaticMethodID(env, type, "failDeclared", "(I[BL" RESULT ";)V");
    if (method != NULL) {
        jbyteArray message = jni_text(env, error);
        if (!(*env)->ExceptionCheck(env)) {
            (*env)->CallStaticVoidMethod(env, type, method, (jint)status, message, fields);
        }
    }
    bigip_declared_failure_free(failure);
    bigip_parse_error_free(error);
}

/* One declaration: the application, the settings or null, and then each kind, its properties, and
   its settings or null. */
typedef struct {
    char **strings;
    bigip_declared_resource *resources;
    size_t count;
    bigip_declaration value;
} declaration;

static void release(declaration *input) {
    for (size_t i = 0; i < input->count; ++i) free(input->strings[i]);
    free(input->strings);
    free(input->resources);
}

/* Returns false if Java has an exception. A null source is an absent declaration. */
static bool copy_declaration(JNIEnv *env, jobjectArray source, declaration *output) {
    if (source == NULL) return true;
    size_t count = (size_t)(*env)->GetArrayLength(env, source);
    size_t resource_count = (count - 2) / 3;
    output->strings = calloc(count, sizeof(*output->strings));
    output->resources = calloc(resource_count + 1, sizeof(*output->resources));
    if (output->strings == NULL || output->resources == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP declaration");
        return false;
    }
    output->count = count;
    for (size_t i = 0; i < count; ++i) {
        jbyteArray text = (jbyteArray)(*env)->GetObjectArrayElement(env, source, (jsize)i);
        if ((*env)->ExceptionCheck(env)) return false;
        if (text == NULL && i % 3 == 1) continue;
        output->strings[i] = jni_copy_text(env, text);
        (*env)->DeleteLocalRef(env, text);
        if (output->strings[i] == NULL) return false;
    }
    for (size_t i = 0; i < resource_count; ++i) {
        output->resources[i] = (bigip_declared_resource){
            output->strings[3 * i + 2], output->strings[3 * i + 3], output->strings[3 * i + 4]};
    }
    output->value = (bigip_declaration){output->strings[0], output->resources, resource_count, output->strings[1]};
    return true;
}

/* Returns NULL if Java has an exception. */
static const bigip_declared_plan *make_plan(JNIEnv *env, jclass type, jobjectArray previous, jobjectArray desired) {
    declaration before = {0}, after = {0};
    const bigip_declared_plan *plan = NULL;
    if (copy_declaration(env, previous, &before) && copy_declaration(env, desired, &after)) {
        char *error = NULL;
        const bigip_declared_failure *failure = NULL;
        plan = bigip_declared_plan_new(previous == NULL ? NULL : &before.value,
                                       desired == NULL ? NULL : &after.value, &error, &failure);
        if (plan == NULL && failure == NULL) jni_fail(env, type, error);
        if (failure != NULL) fail_declared(env, type, BIGIP_READ_DRIVER_ERROR, error, failure);
    }
    release(&before);
    release(&after);
    return plan;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_plan(
    JNIEnv *env, jclass type, jobjectArray previous, jobjectArray desired
) {
    const bigip_declared_plan *plan = make_plan(env, type, previous, desired);
    if (plan == NULL) return NULL;
    rows output = {0};
    bigip_declared_plan_view view;
    if (bigip_declared_plan_info(plan, &view)) {
        add_text(&output, view.application);
        add_number(&output, view.action);
        add_number(&output, view.change_count);
    }
    bigip_declared_change change;
    for (size_t i = 0; bigip_declared_plan_change(plan, i, &change); ++i) {
        add_member(&output, change.resource);
        add_number(&output, change.action);
        add_number(&output, change.property_count);
        bigip_bytes property;
        for (size_t j = 0; bigip_declared_plan_property(plan, i, j, &property); ++j) add_text(&output, property);
    }
    jobject result = finish(env, &output);
    bigip_declared_plan_free(plan);
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_list(
    JNIEnv *env, jclass type, jlong session
) {
    bigip_read_status status;
    char *error = NULL;
    const bigip_declared_list *list = bigip_session_declared_applications(
        (const bigip_session *)(intptr_t)session, &status, &error);
    if (list == NULL) {
        fail_sample(env, type, status, error);
        return NULL;
    }
    rows output = {0};
    bigip_declared_list_view view;
    if (bigip_declared_list_info(list, &view)) {
        add_device(&output, &view.device);
        add_number(&output, view.count);
    }
    bigip_bytes path;
    for (size_t i = 0; bigip_declared_list_path(list, i, &path); ++i) add_text(&output, path);
    jobject result = finish(env, &output);
    bigip_declared_list_free(list);
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_read(
    JNIEnv *env, jclass type, jlong session, jbyteArray application
) {
    char *path = jni_copy_text(env, application);
    if (path == NULL) return NULL;
    bigip_read_status status;
    char *error = NULL;
    const bigip_declared_read *read = bigip_session_declared_application(
        (const bigip_session *)(intptr_t)session, path, &status, &error);
    free(path);
    if (read == NULL) {
        fail_sample(env, type, status, error);
        return NULL;
    }
    rows output = {0};
    bigip_declared_read_view view;
    if (bigip_declared_read_info(read, &view)) {
        add_device(&output, &view.device);
    }
    add_application(&output, read);
    jobject result = finish(env, &output);
    bigip_declared_read_free(read);
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_check(
    JNIEnv *env, jclass type, jlong session, jobjectArray previous, jobjectArray desired
) {
    const bigip_declared_plan *plan = make_plan(env, type, previous, desired);
    if (plan == NULL) return NULL;
    bigip_read_status status;
    char *error = NULL;
    const bigip_declared_check *check = bigip_session_check_declared(
        (const bigip_session *)(intptr_t)session, plan, &status, &error);
    bigip_declared_plan_free(plan);
    if (check == NULL) {
        fail_sample(env, type, status, error);
        return NULL;
    }
    rows output = {0};
    bigip_declared_check_view view;
    if (bigip_declared_check_info(check, &view)) {
        add_device(&output, &view.device);
        add_number(&output, view.blocker_count);
    }
    bigip_declared_blocker blocker;
    for (size_t i = 0; bigip_declared_check_blocker(check, i, &blocker); ++i) add_blocker(&output, &blocker);
    add_comparison(&output, bigip_declared_check_comparison(check));
    jobject result = finish(env, &output);
    bigip_declared_check_free(check);
    return result;
}

/* Copies and releases the result of a change. */
static jobject finish_change(JNIEnv *env, const bigip_declared_result *applied) {
    rows output = {0};
    bigip_declared_result_view view;
    if (bigip_declared_result_info(applied, &view)) {
        add_device(&output, &view.device);
        add_text(&output, view.application);
        add_number(&output, view.action);
    }
    add_comparison(&output, bigip_declared_result_comparison(applied));
    jobject result = finish(env, &output);
    bigip_declared_result_free(applied);
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_rehearse(
    JNIEnv *env, jclass type, jobjectArray previous, jobjectArray desired, jobjectArray current, jint fault
) {
    const bigip_declared_plan *plan = make_plan(env, type, previous, desired);
    if (plan == NULL) return NULL;
    declaration held = {0};
    jobject result = NULL;
    if (copy_declaration(env, current, &held)) {
        bigip_read_status status;
        char *error = NULL;
        const bigip_declared_failure *failure = NULL;
        const bigip_declared_result *applied = bigip_declared_rehearse(
            plan, current == NULL ? NULL : &held.value, (bigip_declared_fault)fault, &status, &error, &failure);
        if (applied == NULL) {
            fail_declared(env, type, status, error, failure);
        } else {
            result = finish_change(env, applied);
        }
    }
    release(&held);
    bigip_declared_plan_free(plan);
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_compare(
    JNIEnv *env, jclass type, jobjectArray source, jbyteArray response
) {
    declaration input = {0};
    jobject result = NULL;
    char *body = jni_copy_text(env, response);
    if (body != NULL && copy_declaration(env, source, &input)) {
        char *error = NULL;
        const bigip_declared_failure *failure = NULL;
        const bigip_bytes text = {(const uint8_t *)body, strlen(body)};
        const bigip_declared_compared *compared = bigip_declared_compare(&input.value, text, &error, &failure);
        if (compared != NULL) {
            rows output = {0};
            add_application(&output, bigip_declared_compared_application(compared));
            add_comparison(&output, bigip_declared_compared_comparison(compared));
            result = finish(env, &output);
            bigip_declared_compared_free(compared);
        } else if (failure == NULL) {
            jni_fail(env, type, error);
        } else {
            fail_declared(env, type, BIGIP_READ_DRIVER_ERROR, error, failure);
        }
    }
    free(body);
    release(&input);
    return result;
}

JNIEXPORT jobject JNICALL Java_io_github_bitwisecook_bigip_driver_Declared_00024Native_apply(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password, jint port,
    jboolean verify, jobjectArray previous, jobjectArray desired, jboolean only_writer
) {
    const bigip_declared_plan *plan = make_plan(env, type, previous, desired);
    if (plan == NULL) return NULL;
    char *address = jni_copy_text(env, host);
    char *account = address == NULL ? NULL : jni_copy_text(env, username);
    char *secret = account == NULL ? NULL : jni_copy_text(env, password);
    jobject result = NULL;
    if (secret != NULL) {
        const bigip_rest_options options = {address, account, secret, (uint16_t)port, !verify};
        bigip_read_status status;
        char *error = NULL;
        const bigip_declared_failure *failure = NULL;
        const bigip_declared_result *applied = bigip_apply_declared(
            &options, plan, only_writer, &status, &error, &failure);
        /* The compiler cannot remove a volatile write. */
        for (volatile char *byte = secret; *byte != '\0'; ++byte) *byte = '\0';
        if (applied == NULL) {
            fail_declared(env, type, status, error, failure);
        } else {
            result = finish_change(env, applied);
        }
    }
    free(secret);
    free(account);
    free(address);
    bigip_declared_plan_free(plan);
    return result;
}

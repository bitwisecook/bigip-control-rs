// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_Tmsh_Native.h"
#include "tree.h"

/* The parts before the arguments of a request. Each one can be null. */
enum { COMPONENT, FOLDER, NAME, PATTERN, FILE_NAME, FIRST_ARGUMENT };
/* The parts of a token. */
enum { SECRET, SOURCE, VERSION, TOKEN_PARTS };

typedef struct {
    char **texts;
    size_t count;
} texts;

static void free_texts(texts *input) {
    for (size_t i = 0; i < input->count; ++i) free(input->texts[i]);
    free(input->texts);
    *input = (texts){0};
}

/* Copies an array with texts that can be null. Returns false if Java has an exception. */
static bool copy_texts(JNIEnv *env, jobjectArray source, texts *output) {
    const size_t count = (size_t)(*env)->GetArrayLength(env, source);
    output->texts = calloc(count + 1, sizeof *output->texts);
    if (output->texts == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP tmsh request");
        return false;
    }
    output->count = count;
    for (size_t i = 0; i < count; ++i) {
        jbyteArray text = (*env)->GetObjectArrayElement(env, source, (jsize)i);
        if ((*env)->ExceptionCheck(env)) return false;
        if (text == NULL) continue;
        output->texts[i] = jni_copy_text(env, text);
        (*env)->DeleteLocalRef(env, text);
        if (output->texts[i] == NULL) return false;
    }
    return true;
}

typedef struct {
    texts texts;
    bigip_tmsh_argument *arguments;
    bigip_secret_token *tokens;
    size_t argument_count;
} request;

static void free_request(request *input) {
    free_texts(&input->texts);
    free(input->arguments);
    free(input->tokens);
    *input = (request){0};
}

/* Copies a request of Tmsh.request(). Returns false if Java has an exception. */
static bool copy_request(JNIEnv *env, jobjectArray source, request *output) {
    if (!copy_texts(env, source, &output->texts)) return false;
    const size_t count = output->texts.count;
    output->arguments = calloc(count + 1, sizeof *output->arguments);
    output->tokens = calloc(count + 1, sizeof *output->tokens);
    if (output->arguments == NULL || output->tokens == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP tmsh request");
        return false;
    }
    char **parts = output->texts.texts;
    size_t tokens = 0;
    for (size_t i = FIRST_ARGUMENT; i < count; ++i) {
        bigip_tmsh_argument *argument = &output->arguments[output->argument_count++];
        switch (parts[i][0]) {
        case 'w':
            *argument = (bigip_tmsh_argument){BIGIP_TMSH_WORD, parts[i] + 1, NULL};
            break;
        case '{':
            argument->kind = BIGIP_TMSH_BEGIN;
            break;
        case '}':
            argument->kind = BIGIP_TMSH_END;
            break;
        default: {
            char **token = &parts[i + 1];
            output->tokens[tokens] = (bigip_secret_token){token[SECRET], token[SOURCE], token[VERSION]};
            *argument = (bigip_tmsh_argument){BIGIP_TMSH_SECRET, NULL, &output->tokens[tokens++]};
            i += TOKEN_PARTS;
        }
        }
    }
    return true;
}

static bigip_tmsh_query as_query(const request *input, jint action, jboolean without_defaults) {
    char **parts = input->texts.texts;
    return (bigip_tmsh_query){
        .action = (bigip_tmsh_action)action, .component = parts[COMPONENT], .folder = parts[FOLDER],
        .name = parts[NAME], .pattern = parts[PATTERN], .arguments = input->arguments,
        .argument_count = input->argument_count, .without_defaults = without_defaults == JNI_TRUE,
    };
}

static bigip_tmsh_command as_command(const request *input, jint verb, const bigip_tmsh_query *query) {
    char **parts = input->texts.texts;
    return (bigip_tmsh_command){
        .verb = (bigip_tmsh_verb)verb, .component = parts[COMPONENT], .name = parts[NAME],
        .pattern = parts[PATTERN], .arguments = input->arguments, .argument_count = input->argument_count,
        .query = query, .file = parts[FILE_NAME],
    };
}

#define OUTPUT(value) POINTER(const bigip_tmsh_output, value)

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_read(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jint action, jboolean without_defaults,
    jobjectArray source, jlong call
) {
    (void)type;
    bigip_tmsh_output *output = NULL;
    request input = {0};
    if (copy_request(env, source, &input)) {
        bigip_error *error = NULL;
        const bigip_tmsh_query query = as_query(&input, action, without_defaults);
        if (bigip_driver_tmsh_read(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                   &query, CALL(call), &output, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        }
    }
    free_request(&input);
    return HANDLE(output);
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_free(
    JNIEnv *env, jclass type, jlong output
) {
    (void)env;
    (void)type;
    bigip_tmsh_output_free(OUTPUT(output));
}

static jbyteArray bytes(JNIEnv *env, bigip_bytes value) {
    return value.length ? jni_bytes(env, value.data, value.length) : (*env)->NewByteArray(env, 0);
}

static void set_bytes(JNIEnv *env, jobjectArray array, size_t index, bigip_bytes value) {
    if (array == NULL || (*env)->ExceptionCheck(env)) return;
    jbyteArray text = bytes(env, value);
    if (text == NULL) return;
    (*env)->SetObjectArrayElement(env, array, (jsize)index, text);
    (*env)->DeleteLocalRef(env, text);
}

JNIEXPORT jbyteArray JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_text(
    JNIEnv *env, jclass type, jlong output
) {
    (void)type;
    bigip_tmsh_output_view view = {0};
    bigip_tmsh_output_info(OUTPUT(output), &view);
    return bytes(env, view.text);
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_lines(
    JNIEnv *env, jclass type, jlong output, jboolean options
) {
    (void)type;
    bigip_tmsh_output_view view = {0};
    bigip_tmsh_output_info(OUTPUT(output), &view);
    const bool is_option = options == JNI_TRUE;
    const size_t count = is_option ? view.option_count : view.warning_count;
    jobjectArray lines = jni_text_array(env, count);
    bigip_bytes line;
    for (size_t i = 0; i < count; ++i) {
        if (is_option ? bigip_tmsh_output_option(OUTPUT(output), i, &line)
                      : bigip_tmsh_output_warning(OUTPUT(output), i, &line)) {
            set_bytes(env, lines, i, line);
        }
    }
    return lines;
}

static jobjectArray copy_entry(JNIEnv *env, const bigip_tmsh_output *output, size_t index) {
    bigip_tmsh_entry entry;
    if (!bigip_tmsh_output_entry(output, index, &entry)) return NULL;
    jobjectArray row = jni_text_array(env, 3 + 2 * entry.setting_count);
    set_bytes(env, row, 0, entry.header);
    if (entry.name.length != 0) set_bytes(env, row, 1, entry.name);
    set_bytes(env, row, 2, entry.body);
    bigip_tmsh_setting setting;
    for (size_t i = 0; bigip_tmsh_output_setting(output, index, i, &setting); ++i) {
        set_bytes(env, row, 3 + 2 * i, setting.name);
        set_bytes(env, row, 4 + 2 * i, setting.value);
    }
    return row;
}

JNIEXPORT jobjectArray JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_entries(
    JNIEnv *env, jclass type, jlong output
) {
    (void)type;
    bigip_tmsh_output_view view = {0};
    if (!bigip_tmsh_output_info(OUTPUT(output), &view) || !view.has_entries) return NULL;
    if (view.entry_count > INT_MAX) {
        jni_throw(env, "java/lang/IllegalArgumentException", "BIG-IP result exceeds the Java array limit");
        return NULL;
    }
    jclass row_type = (*env)->FindClass(env, "[[B");
    if (row_type == NULL) return NULL;
    jobjectArray rows = (*env)->NewObjectArray(env, (jsize)view.entry_count, row_type, NULL);
    for (size_t i = 0; rows != NULL && i < view.entry_count; ++i) {
        if ((*env)->PushLocalFrame(env, 8) != JNI_OK) return NULL;
        jobjectArray row = copy_entry(env, OUTPUT(output), i);
        if (!(*env)->ExceptionCheck(env)) (*env)->SetObjectArrayElement(env, rows, (jsize)i, row);
        (*env)->PopLocalFrame(env, NULL);
        if ((*env)->ExceptionCheck(env)) return NULL;
    }
    return rows;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_run(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jint verb, jobjectArray source, jint query_action,
    jboolean without_defaults, jobjectArray query_source, jdouble limit, jlong call
) {
    (void)type;
    bigip_tmsh_output *output = NULL;
    request input = {0}, query_input = {0};
    if (copy_request(env, source, &input) &&
        (query_source == NULL || copy_request(env, query_source, &query_input))) {
        bigip_tmsh_query query = {0};
        if (query_source != NULL) query = as_query(&query_input, query_action, without_defaults);
        const bigip_tmsh_command command = as_command(&input, verb, query_source == NULL ? NULL : &query);
        bigip_error *error = NULL;
        if (bigip_driver_tmsh_run(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                  &command, limit, CALL(call), &output, &error) != BIGIP_SUCCEEDED) {
            throw_error(env, error);
        }
    }
    free_request(&query_input);
    free_request(&input);
    return HANDLE(output);
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_transaction(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jintArray verbs, jobjectArray sources, jint mode,
    jdouble limit, jlong call
) {
    (void)type;
    const size_t count = (size_t)(*env)->GetArrayLength(env, sources);
    request *inputs = calloc(count + 1, sizeof *inputs);
    bigip_tmsh_command *commands = calloc(count + 1, sizeof *commands);
    if (inputs == NULL || commands == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP tmsh transaction");
        goto done;
    }
    for (size_t i = 0; i < count; ++i) {
        jobjectArray source = (*env)->GetObjectArrayElement(env, sources, (jsize)i);
        jint verb = 0;
        (*env)->GetIntArrayRegion(env, verbs, (jsize)i, 1, &verb);
        if ((*env)->ExceptionCheck(env) || !copy_request(env, source, &inputs[i])) goto done;
        (*env)->DeleteLocalRef(env, source);
        commands[i] = as_command(&inputs[i], verb, NULL);
    }
    bigip_error *error = NULL;
    if (bigip_driver_tmsh_transaction(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                      commands, count, (bigip_tmsh_mode)mode, limit, CALL(call), &error) !=
        BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
done:
    for (size_t i = 0; inputs != NULL && i < count; ++i) free_request(&inputs[i]);
    free(inputs);
    free(commands);
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_merge(
    JNIEnv *env, jclass type, jlong driver, jlong providers, jbyteArray source, jint mode, jdouble limit, jlong call
) {
    (void)type;
    char *text = jni_copy_text(env, source);
    if (text == NULL) return;
    const bigip_bytes configuration = {(const uint8_t *)text, (size_t)(*env)->GetArrayLength(env, source)};
    bigip_error *error = NULL;
    if (bigip_driver_tmsh_merge(POINTER(const bigip_driver, driver), POINTER(const bigip_providers, providers),
                                configuration, (bigip_tmsh_mode)mode, limit, CALL(call), &error) != BIGIP_SUCCEEDED) {
        throw_error(env, error);
    }
    free(text);
}

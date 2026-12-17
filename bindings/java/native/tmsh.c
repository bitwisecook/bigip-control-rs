// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_driver_Tmsh_Native.h"
#include "text.h"

#include <stdint.h>

/* The parts before the arguments of a request. Each one can be null. */
enum { COMPONENT, FOLDER, NAME, PATTERN, FILE_NAME, FIRST_ARGUMENT };
/* The parts of a token, and of a secret with its value. */
enum { SECRET, SOURCE, VERSION, TOKEN_PARTS, VALUE = TOKEN_PARTS, SECRET_PARTS };

typedef struct {
    char **texts;
    size_t *lengths;
    size_t count;
} texts;

static void free_texts(texts *input, bool wipe) {
    for (size_t i = 0; i < input->count; ++i) {
        if (wipe && input->texts[i] != NULL) {
            volatile char *byte = input->texts[i];
            for (size_t size = input->lengths[i]; size != 0; --size) *byte++ = '\0';
        }
        free(input->texts[i]);
    }
    free(input->texts);
    free(input->lengths);
    *input = (texts){0};
}

/* Copies an array with texts that can be null. Returns false if Java has an exception. */
static bool copy_texts(JNIEnv *env, jobjectArray source, texts *output) {
    const size_t count = (size_t)(*env)->GetArrayLength(env, source);
    output->texts = calloc(count + 1, sizeof *output->texts);
    output->lengths = calloc(count + 1, sizeof *output->lengths);
    if (output->texts == NULL || output->lengths == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP tmsh request");
        return false;
    }
    output->count = count;
    for (size_t i = 0; i < count; ++i) {
        jbyteArray text = (*env)->GetObjectArrayElement(env, source, (jsize)i);
        if ((*env)->ExceptionCheck(env)) return false;
        if (text == NULL) continue;
        output->lengths[i] = (size_t)(*env)->GetArrayLength(env, text);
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
    free_texts(&input->texts, false);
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

/* A writer, and the secrets that Java resolved for the current call. Java permits one call at a time. */
typedef struct {
    const bigip_writer *native;
    texts secrets;
} java_writer;

#define OUTPUT(value) ((const bigip_tmsh_output *)(intptr_t)(value))
#define WRITER(value) ((java_writer *)(intptr_t)(value))

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_read(
    JNIEnv *env, jclass type, jlong connection, jboolean is_writer, jint action, jboolean without_defaults,
    jobjectArray source
) {
    const bigip_tmsh_output *output = NULL;
    request input = {0};
    if (copy_request(env, source, &input)) {
        char *error = NULL;
        const bigip_tmsh_query query = as_query(&input, action, without_defaults);
        output = is_writer == JNI_TRUE
            ? bigip_writer_tmsh(WRITER(connection)->native, &query, &error)
            : bigip_session_tmsh((const bigip_session *)(intptr_t)connection, &query, &error);
        if (output == NULL) jni_fail(env, type, error);
    }
    free_request(&input);
    return (jlong)(intptr_t)output;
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

static bool same(const char *left, const char *right) {
    return left == NULL || right == NULL ? left == right : strcmp(left, right) == 0;
}

/* Gives the value that Java already got from its resolver. */
static bool give_value(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    const texts *secrets = &((const java_writer *)context)->secrets;
    const char *source = lookup->source != NULL && lookup->source[0] != '\0' ? lookup->source : NULL;
    for (size_t i = 0; i + SECRET_PARTS <= secrets->count; i += SECRET_PARTS) {
        char **secret = &secrets->texts[i];
        if (same(secret[SECRET], lookup->location) && same(secret[SOURCE], source) &&
            same(secret[VERSION], lookup->version)) {
            return bigip_secret_answer_set(answer, secret[VALUE], secrets->lengths[i + VALUE]);
        }
    }
    return true;
}

typedef const bigip_writer *(*open_function)(const void *options, const bigip_secret_resolver *secrets, char **error);

static jlong open_writer(JNIEnv *env, jclass type, const void *options, open_function open) {
    char *error = NULL;
    java_writer *writer = calloc(1, sizeof *writer);
    if (writer == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP tmsh writer");
        return 0;
    }
    const bigip_secret_resolver *secrets = bigip_secret_resolver_new(give_value, writer, NULL, &error);
    if (secrets != NULL) writer->native = open(options, secrets, &error);
    bigip_secret_resolver_free(secrets);
    if (writer->native == NULL) {
        free(writer);
        jni_fail(env, type, error);
        return 0;
    }
    return (jlong)(intptr_t)writer;
}

static const bigip_writer *open_rest(const void *options, const bigip_secret_resolver *secrets, char **error) {
    return bigip_writer_open_rest(options, secrets, error);
}

static const bigip_writer *open_ssh(const void *options, const bigip_secret_resolver *secrets, char **error) {
    return bigip_writer_open_ssh(options, secrets, error);
}

static const bigip_writer *open_driver(const void *driver, const bigip_secret_resolver *secrets, char **error) {
    return bigip_writer_open_driver(driver, secrets, error);
}

static jlong open_device(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password, jbyteArray known_hosts,
    jint port, jboolean verify_tls
) {
    enum { HOST, USERNAME, PASSWORD, KNOWN_HOSTS, SETTINGS };
    const jbyteArray sources[SETTINGS] = {host, username, password, known_hosts};
    char *inputs[SETTINGS] = {NULL};
    jlong writer = 0;
    for (size_t i = 0; i < SETTINGS; ++i) {
        if (i == KNOWN_HOSTS && known_hosts == NULL) continue;
        if ((inputs[i] = jni_copy_text(env, sources[i])) == NULL) goto done;
    }
    if (known_hosts == NULL) {
        const bigip_rest_options options = {
            .host = inputs[HOST], .username = inputs[USERNAME], .password = inputs[PASSWORD],
            .port = (uint16_t)port, .insecure = verify_tls == JNI_FALSE,
        };
        writer = open_writer(env, type, &options, open_rest);
    } else {
        const bigip_ssh_options options = {
            .host = inputs[HOST], .username = inputs[USERNAME], .password = inputs[PASSWORD],
            .known_hosts = inputs[KNOWN_HOSTS], .port = (uint16_t)port,
        };
        writer = open_writer(env, type, &options, open_ssh);
    }
done:
    if (inputs[PASSWORD] != NULL) {
        volatile char *byte = inputs[PASSWORD];
        for (size_t size = strlen(inputs[PASSWORD]); size != 0; --size) *byte++ = '\0';
    }
    for (size_t i = 0; i < SETTINGS; ++i) free(inputs[i]);
    return writer;
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_openRest(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password, jint port,
    jboolean verify_tls
) {
    return open_device(env, type, host, username, password, NULL, port, verify_tls);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_openSsh(
    JNIEnv *env, jclass type, jbyteArray host, jbyteArray username, jbyteArray password, jbyteArray known_hosts,
    jint port
) {
    if (known_hosts == NULL) {
        jni_throw(env, "java/lang/NullPointerException", "missing known-hosts path");
        return 0;
    }
    return open_device(env, type, host, username, password, known_hosts, port, JNI_TRUE);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_openDriver(
    JNIEnv *env, jclass type, jlong source
) {
    const bigip_rest_driver *driver = (const bigip_rest_driver *)(intptr_t)source;
    const jlong writer = open_writer(env, type, driver, open_driver);
    bigip_rest_driver_free(driver); // the writer shares it
    return writer;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_freeWriter(
    JNIEnv *env, jclass type, jlong pointer
) {
    (void)env;
    (void)type;
    java_writer *writer = WRITER(pointer);
    if (writer == NULL) return;
    bigip_writer_free(writer->native);
    free(writer);
}

static void refuse(JNIEnv *env, jclass type, bigip_tmsh_delivery delivery, char *error) {
    jmethodID method = (*env)->GetStaticMethodID(env, type, "refuse", "([BI)V");
    if (method != NULL) {
        jbyteArray message = jni_text(env, error);
        if (!(*env)->ExceptionCheck(env)) {
            (*env)->CallStaticVoidMethod(env, type, method, message, (jint)delivery);
        }
    }
    bigip_parse_error_free(error);
}

JNIEXPORT jlong JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_run(
    JNIEnv *env, jclass type, jlong pointer, jint verb, jobjectArray source, jint query_action,
    jboolean without_defaults, jobjectArray query_source, jdouble limit, jobjectArray secrets
) {
    java_writer *writer = WRITER(pointer);
    const bigip_tmsh_output *output = NULL;
    request input = {0}, query_input = {0};
    if (copy_texts(env, secrets, &writer->secrets) && copy_request(env, source, &input) &&
        (query_source == NULL || copy_request(env, query_source, &query_input))) {
        bigip_tmsh_query query = {0};
        if (query_source != NULL) query = as_query(&query_input, query_action, without_defaults);
        const bigip_tmsh_command command = as_command(&input, verb, query_source == NULL ? NULL : &query);
        bigip_tmsh_delivery delivery = 0;
        char *error = NULL;
        output = bigip_tmsh_run(writer->native, &command, limit, &delivery, &error);
        if (output == NULL) refuse(env, type, delivery, error);
    }
    free_request(&query_input);
    free_request(&input);
    free_texts(&writer->secrets, true);
    return (jlong)(intptr_t)output;
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_transaction(
    JNIEnv *env, jclass type, jlong pointer, jintArray verbs, jobjectArray sources, jint mode, jdouble limit,
    jobjectArray secrets
) {
    java_writer *writer = WRITER(pointer);
    const size_t count = (size_t)(*env)->GetArrayLength(env, sources);
    request *inputs = calloc(count + 1, sizeof *inputs);
    bigip_tmsh_command *commands = calloc(count + 1, sizeof *commands);
    if (inputs == NULL || commands == NULL) {
        jni_throw(env, "java/lang/OutOfMemoryError", "BIG-IP tmsh transaction");
        goto done;
    }
    if (!copy_texts(env, secrets, &writer->secrets)) goto done;
    for (size_t i = 0; i < count; ++i) {
        jobjectArray source = (*env)->GetObjectArrayElement(env, sources, (jsize)i);
        jint verb = 0;
        (*env)->GetIntArrayRegion(env, verbs, (jsize)i, 1, &verb);
        if ((*env)->ExceptionCheck(env) || !copy_request(env, source, &inputs[i])) goto done;
        (*env)->DeleteLocalRef(env, source);
        commands[i] = as_command(&inputs[i], verb, NULL);
    }
    bigip_tmsh_delivery delivery = 0;
    char *error = NULL;
    if (!bigip_tmsh_transaction(writer->native, commands, count, (bigip_tmsh_mode)mode, limit, &delivery, &error)) {
        refuse(env, type, delivery, error);
    }
done:
    for (size_t i = 0; inputs != NULL && i < count; ++i) free_request(&inputs[i]);
    free(inputs);
    free(commands);
    free_texts(&writer->secrets, true);
}

JNIEXPORT void JNICALL Java_io_github_bitwisecook_bigip_driver_Tmsh_00024Native_merge(
    JNIEnv *env, jclass type, jlong pointer, jbyteArray source, jint mode, jdouble limit
) {
    char *text = jni_copy_text(env, source);
    if (text == NULL) return;
    const bigip_bytes configuration = {(const uint8_t *)text, (size_t)(*env)->GetArrayLength(env, source)};
    bigip_tmsh_delivery delivery = 0;
    char *error = NULL;
    if (!bigip_tmsh_merge(WRITER(pointer)->native, configuration, (bigip_tmsh_mode)mode, limit, &delivery, &error)) {
        refuse(env, type, delivery, error);
    }
    free(text);
}

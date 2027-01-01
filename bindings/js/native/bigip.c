/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#if !defined(__APPLE__) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif
#define NAPI_VERSION 8
#include <node_api.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "bigip.h"

enum { STACK_SIZE = 4 * 1024 * 1024 }; /* some systems give a thread less than 1 MiB */

/* The text can have the value of a secret. */
static void free_text(char *text) {
    for (volatile char *unit = text; unit != NULL && *unit != '\0'; ++unit) *unit = '\0';
    free(text);
}

static bool latin1(napi_env env, napi_value value, char **text) {
    size_t length;
    if (napi_get_value_string_latin1(env, value, NULL, 0, &length) != napi_ok) return false;
    *text = malloc(length + 1);
    return *text != NULL && napi_get_value_string_latin1(env, value, *text, length + 1, &length) == napi_ok;
}

static bool add_header(napi_env env, bigip_rest_answer *answer, napi_value headers, uint32_t index) {
    napi_value name, value;
    char *name_text = NULL, *value_text = NULL;
    const bool added = napi_get_element(env, headers, index, &name) == napi_ok &&
                       napi_get_element(env, headers, index + 1, &value) == napi_ok &&
                       latin1(env, name, &name_text) && latin1(env, value, &value_text) &&
                       bigip_rest_answer_add_header(answer, name_text, value_text);
    free(name_text);
    free(value_text);
    return added;
}

/* The status, an array with each name and its value, and a Uint8Array. */
static bool read_answer(napi_env env, bigip_rest_answer *answer, const napi_value *args) {
    uint32_t status, count;
    if (napi_get_value_uint32(env, args[0], &status) != napi_ok || status > UINT16_MAX ||
        !bigip_rest_answer_set_status(answer, (uint16_t)status) ||
        napi_get_array_length(env, args[1], &count) != napi_ok) {
        return false;
    }
    for (uint32_t i = 0; i + 1 < count; i += 2) {
        if (!add_header(env, answer, args[1], i)) return false;
    }
    void *data;
    size_t length;
    return napi_get_typedarray_info(env, args[2], NULL, &length, &data, NULL, NULL) == napi_ok &&
           bigip_rest_answer_add_body(answer, data, length);
}

static char *utf8(napi_env env, napi_value value) {
    size_t length;
    if (napi_get_value_string_utf8(env, value, NULL, 0, &length) != napi_ok) return NULL;
    char *text = malloc(length + 1);
    if (text != NULL && napi_get_value_string_utf8(env, value, text, length + 1, &length) != napi_ok) {
        free(text);
        return NULL;
    }
    return text;
}

/*
 * The adaptor over bigip/control.h: an adaptor, its devices, views, transactions, prepared
 * transactions, runs and outcomes. This file includes each part in the order of use, so that the
 * module stays one translation unit.
 */
#include "argument.c"
#include "handle.c"
#include "value.c"
#include "callback.c"
#include "archive.c"
#include "association.c"
#include "job.c"
#include "drivers.c"
#include "adaptor.c"
#include "device.c"
#include "inventory.c"
#include "claim.c"
#include "transaction.c"
#include "run.c"
#include "as3.c"
#include "fixture.c"
#include "model.c"
#include "error.c"
#include "logs.c"
#include "tls_rollout.c"
#include "tls_handshake.c"
#include "http_probe.c"
#include "tls_inspection.c"
#include "tls_serving.c"
#include "exports.c"

NAPI_MODULE_INIT() { return adaptor_init(env, exports) ? exports : NULL; }

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#define NAPI_VERSION 8
#include <node_api.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include "bigip.h"

/*
 * One operation. It has its own thread, which waits while JavaScript sends a request. It does
 * not use the threads of libuv: the driver can need those, for example for `fs` or `dns`.
 */
typedef struct {
    char *request;
    char *reply;
    napi_threadsafe_function queue; /* to JavaScript */
    napi_deferred done;
    pthread_mutex_t lock;
    pthread_cond_t changed;
    enum { WAITS, ANSWERED, FAILED } state;
    bool finished; /* the thread does not use this again */
    bool closed;   /* JavaScript stopped, and does not use this again */
    bool verifies; /* the function verifies the certificate of the appliance */
    const bigip_rest_message *message;
    bigip_rest_answer *answer;
} operation;

enum { STACK_SIZE = 4 * 1024 * 1024 }; /* some systems give a thread less than 1 MiB */

/* The text can have the value of a secret. */
static void free_text(char *text) {
    for (volatile char *unit = text; unit != NULL && *unit != '\0'; ++unit) *unit = '\0';
    free(text);
}

static void free_operation(operation *self) {
    pthread_mutex_destroy(&self->lock);
    pthread_cond_destroy(&self->changed);
    bigip_parse_error_free(self->reply);
    free_text(self->request);
    free(self);
}

static void set_state(operation *self, int state) {
    pthread_mutex_lock(&self->lock);
    self->state = state;
    pthread_cond_signal(&self->changed);
    pthread_mutex_unlock(&self->lock);
}

static bool send_request(void *context, const bigip_rest_message *message, bigip_rest_answer *answer) {
    operation *self = context;
    pthread_mutex_lock(&self->lock);
    self->message = message;
    self->answer = answer;
    self->state = WAITS;
    if (!self->closed && napi_call_threadsafe_function(self->queue, NULL, napi_tsfn_nonblocking) != napi_ok) {
        self->state = FAILED;
    }
    while (self->state == WAITS && !self->closed) pthread_cond_wait(&self->changed, &self->lock);
    const bool answered = self->state == ANSWERED;
    pthread_mutex_unlock(&self->lock);
    return answered;
}

static void *run(void *data) {
    operation *self = data;
    const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, self, NULL, NULL);
    bigip_rest_driver_set_verifies_tls(driver, self->verifies);
    self->reply = bigip_rest_driver_invoke(driver, self->request);
    bigip_rest_driver_free(driver);
    pthread_mutex_lock(&self->lock);
    const bool closed = self->closed;
    self->finished = true;
    if (!closed) napi_call_threadsafe_function(self->queue, self, napi_tsfn_nonblocking);
    pthread_mutex_unlock(&self->lock);
    if (closed) free_operation(self);
    return NULL;
}

/* Node.js calls this one time, after the operation or when JavaScript stops. */
static void close_queue(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    operation *self = data;
    pthread_mutex_lock(&self->lock);
    self->closed = true;
    const bool finished = self->finished;
    pthread_cond_signal(&self->changed);
    pthread_mutex_unlock(&self->lock);
    if (finished) free_operation(self);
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

/* Ends the wait of the thread. JavaScript calls this without arguments if its driver failed. */
static napi_value end_request(napi_env env, napi_callback_info info) {
    size_t count = 3;
    napi_value args[3];
    void *data;
    if (napi_get_cb_info(env, info, &count, args, NULL, &data) != napi_ok) return NULL;
    operation *self = data;
    if (count != 0 && !read_answer(env, self->answer, args)) {
        napi_throw_type_error(env, NULL, "the answer of the driver is not a correct HTTP response");
        return NULL;
    }
    napi_ref_threadsafe_function(env, self->queue);
    set_state(self, count == 0 ? FAILED : ANSWERED);
    return NULL;
}

static bool make_arguments(napi_env env, operation *self, napi_value *args) {
    const bigip_rest_message *message = self->message;
    if (napi_create_string_utf8(env, message->method, NAPI_AUTO_LENGTH, &args[0]) != napi_ok ||
        napi_create_string_utf8(env, message->target, NAPI_AUTO_LENGTH, &args[1]) != napi_ok ||
        napi_create_array(env, &args[2]) != napi_ok || napi_get_null(env, &args[3]) != napi_ok) {
        return false;
    }
    for (uint32_t i = 0; i < message->header_count; ++i) {
        const bigip_bytes parts[] = {message->headers[i].name, message->headers[i].value};
        napi_value pair;
        if (napi_create_array(env, &pair) != napi_ok) return false;
        for (uint32_t part = 0; part < 2; ++part) {
            napi_value text;
            if (napi_create_string_latin1(env, (const char *)parts[part].data, parts[part].length, &text) != napi_ok ||
                napi_set_element(env, pair, part, text) != napi_ok) {
                return false;
            }
        }
        if (napi_set_element(env, args[2], i, pair) != napi_ok) return false;
    }
    if (message->body.length != 0 &&
        napi_create_buffer_copy(env, message->body.length, message->body.data, NULL, &args[3]) != napi_ok) {
        return false;
    }
    return napi_create_function(env, NULL, 0, end_request, self, &args[4]) == napi_ok;
}

/* Runs in the thread of JavaScript. The data is NULL for a request, and not NULL for the reply. */
static void receive(napi_env env, napi_value send, void *context, void *data) {
    operation *self = context;
    if (env == NULL) return; /* close_queue() ends the wait */
    if (data != NULL) {
        napi_value reply;
        if (self->reply == NULL || napi_create_string_utf8(env, self->reply, NAPI_AUTO_LENGTH, &reply) != napi_ok) {
            napi_get_null(env, &reply);
        }
        napi_resolve_deferred(env, self->done, reply);
        napi_release_threadsafe_function(self->queue, napi_tsfn_release);
        return;
    }
    /* Only the work of the driver keeps the program in operation now. */
    napi_unref_threadsafe_function(env, self->queue);
    napi_value receiver, args[5];
    if (napi_get_undefined(env, &receiver) != napi_ok || !make_arguments(env, self, args) ||
        napi_call_function(env, receiver, send, 5, args, NULL) != napi_ok) {
        napi_ref_threadsafe_function(env, self->queue);
        set_state(self, FAILED);
    }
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

static bool start(operation *self) {
    pthread_attr_t attributes;
    pthread_t thread;
    if (pthread_attr_init(&attributes) != 0) return false;
    const bool started = pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED) == 0 &&
                         pthread_attr_setstacksize(&attributes, STACK_SIZE) == 0 &&
                         pthread_create(&thread, &attributes, run, self) == 0;
    pthread_attr_destroy(&attributes);
    return started;
}

/*
 * invoke(request, send, verifies) runs one request of the binding protocol, and gives a Promise of the
 * reply. send(method, target, headers, body, end) must call end(status, headers, body) or end() one
 * time. A secret goes only through a function that verifies the appliance.
 */
static napi_value invoke(napi_env env, napi_callback_info info) {
    size_t count = 3;
    napi_value args[3], name, promise;
    operation *self = calloc(1, sizeof *self);
    if (self == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    pthread_mutex_init(&self->lock, NULL);
    pthread_cond_init(&self->changed, NULL);
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count != 3 ||
        napi_get_value_bool(env, args[2], &self->verifies) != napi_ok ||
        (self->request = utf8(env, args[0])) == NULL ||
        napi_create_string_utf8(env, "bigip-control", NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_threadsafe_function(env, args[1], NULL, name, 0, 1, self, close_queue, self, receive,
                                        &self->queue) != napi_ok) {
        free_operation(self);
        napi_throw_type_error(env, NULL, "expected a request, a function and a Boolean");
        return NULL;
    }
    if (napi_create_promise(env, &self->done, &promise) != napi_ok || !start(self)) {
        self->finished = true;
        napi_release_threadsafe_function(self->queue, napi_tsfn_abort);
        napi_throw_error(env, NULL, "the system refused a new thread");
        return NULL;
    }
    return promise;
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
#include "job.c"
#include "profile.c"
#include "adaptor.c"
#include "device.c"
#include "claim.c"
#include "transaction.c"
#include "run.c"
#include "fixture.c"
#include "model.c"
#include "error.c"
#include "exports.c"

NAPI_MODULE_INIT() {
    napi_value function;
    if (napi_create_function(env, "invoke", NAPI_AUTO_LENGTH, invoke, NULL, &function) != napi_ok ||
        napi_set_named_property(env, exports, "invoke", function) != napi_ok || !adaptor_init(env, exports)) {
        return NULL;
    }
    return exports;
}

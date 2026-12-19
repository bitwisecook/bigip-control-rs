/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The front door over control.h: Adaptor, Device, Key, View, Transaction, Prepared, Run and
 * Outcome.
 *
 * Rules at this boundary:
 *
 * - Each wait uses a bigip_call: its limit is the timeout of the wait, or none. The wait releases
 *   the GVL with an unblocking function that cancels the call, so Thread#raise, Thread#kill,
 *   Timeout.timeout and a signal end the wait promptly with their own exception. Only the wait
 *   ends: a run that was admitted continues, and Transaction#run gives it.
 * - With a call, the library does the work on its own thread. A Ruby driver or resolver runs only
 *   in a context that Ruby owns: a Ruby thread of this module (the dispatcher) runs it, and the
 *   thread of the library waits.
 * - An exception never goes through the frames of the library. rb_protect() catches it, and the
 *   callback reports "no answer". A StandardError becomes the cause of the error of the wait.
 *   Another exception, or a throw, goes on in the thread that waits, after the wait returns.
 *   The library does not tell a callback its call, so the dispatcher gives the exception to the
 *   wait only when that wait is the one wait of its adaptor.
 * - The registry marks each driver and resolver for the GC until the library releases it.
 */

#include <ruby.h>
#include <ruby/thread.h>
#include <ruby/encoding.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "bigip.h"

static VALUE mFront, cAdaptor, cDevice, cKey, cView, cObservation, cField, cTransaction,
    cPreview, cChange, cPrepared, cRun, cRunStatus, cOutcome, cFixtureDevice, cRestRequest,
    cPending, cSecretToken, cExchange, cViewHandle, cClaim;
static ID id_new, id_call, id_drive_answer, id_resolve, id_error, id_raise_error, id_exchange;

/* ---------------------------------------------------------------- texts and values */

static VALUE
str(const char *text)
{
    if (text == NULL) {
        return Qnil;
    }
    return rb_obj_freeze(rb_utf8_str_new_cstr(text));
}

static VALUE
bytes_text(bigip_bytes bytes)
{
    return rb_utf8_str_new((const char *) bytes.data, (long) bytes.length);
}

/* The text can have the value of a secret. */
static void
overwrite(VALUE string)
{
    if (!NIL_P(string) && RB_TYPE_P(string, T_STRING) && !OBJ_FROZEN(string)) {
        rb_str_modify(string);
        memset(RSTRING_PTR(string), 0, (size_t) RSTRING_LEN(string));
    }
}

static VALUE
data_value(const bigip_data *data)
{
    switch (data->type) {
    case BIGIP_DATA_TEXT:
    case BIGIP_DATA_ADDRESS:
    case BIGIP_DATA_ENDPOINT:
        return str(data->text);
    case BIGIP_DATA_INTEGER:
        return LL2NUM(data->integer);
    case BIGIP_DATA_FLAG:
        return data->flag ? Qtrue : Qfalse;
    case BIGIP_DATA_LIST: {
        VALUE items = rb_ary_new_capa((long) data->count);
        for (size_t i = 0; i < data->count; ++i) {
            rb_ary_push(items, data_value(&data->items[i]));
        }
        return rb_obj_freeze(items);
    }
    default:
        return Qnil;
    }
}

static VALUE
data_type(const bigip_data *data)
{
    static const char *names[] = {NULL, "text", "integer", "flag", "address", "endpoint", "list"};
    if (data->type == BIGIP_DATA_NONE || data->type > BIGIP_DATA_LIST) {
        return Qnil;
    }
    return ID2SYM(rb_intern(names[data->type]));
}

/* Memory for the arguments of one call. The GC frees it if a conversion raises. */
typedef struct {
    void **blocks;
    size_t count, capacity;
} arena;

static void
arena_free(void *pointer)
{
    arena *self = pointer;
    for (size_t i = 0; i < self->count; ++i) {
        ruby_xfree(self->blocks[i]);
    }
    ruby_xfree(self->blocks);
    ruby_xfree(self);
}

static const rb_data_type_t arena_type = {
    .wrap_struct_name = "BigIP::Arena", .function = {.dfree = arena_free}, .flags = RUBY_TYPED_FREE_IMMEDIATELY};

static VALUE
arena_new(arena **out)
{
    arena *self = ALLOC(arena);
    memset(self, 0, sizeof *self);
    VALUE holder = TypedData_Wrap_Struct(0, &arena_type, self);
    *out = self;
    return holder;
}

static void *
arena_alloc(arena *self, size_t size)
{
    if (self->count == self->capacity) {
        self->capacity = self->capacity == 0 ? 8 : self->capacity * 2;
        REALLOC_N(self->blocks, void *, self->capacity);
    }
    void *block = ruby_xcalloc(1, size == 0 ? 1 : size);
    self->blocks[self->count++] = block;
    return block;
}

/* A copy of a String with no NUL in it, which no Ruby thread can change during a wait. */
static const char *
arena_text(arena *self, VALUE value, const char *what)
{
    if (SYMBOL_P(value)) {
        value = rb_sym2str(value);
    }
    if (!RB_TYPE_P(value, T_STRING)) {
        rb_raise(rb_eTypeError, "%s must be a String, not %s", what, rb_obj_classname(value));
    }
    long length = RSTRING_LEN(value);
    if (memchr(RSTRING_PTR(value), 0, (size_t) length) != NULL) {
        rb_raise(rb_eArgError, "%s has a NUL character", what);
    }
    char *copy = arena_alloc(self, (size_t) length + 1);
    memcpy(copy, RSTRING_PTR(value), (size_t) length);
    return copy;
}

static const char *
arena_optional_text(arena *self, VALUE value, const char *what)
{
    return NIL_P(value) ? NULL : arena_text(self, value, what);
}

static const char *const *
arena_path(arena *self, VALUE path, size_t *count)
{
    path = rb_Array(path);
    long length = RARRAY_LEN(path);
    if (length == 0) {
        rb_raise(rb_eArgError, "the path names at least one field");
    }
    const char **names = arena_alloc(self, sizeof(char *) * (size_t) length);
    for (long i = 0; i < length; ++i) {
        names[i] = arena_text(self, rb_ary_entry(path, i), "a name of the path");
    }
    *count = (size_t) length;
    return names;
}

static void
arena_data(arena *self, VALUE value, bigip_data *data)
{
    memset(data, 0, sizeof *data);
    if (NIL_P(value)) {
        data->type = BIGIP_DATA_NONE;
    } else if (value == Qtrue || value == Qfalse) {
        data->type = BIGIP_DATA_FLAG;
        data->flag = value == Qtrue;
    } else if (RB_INTEGER_TYPE_P(value)) {
        data->type = BIGIP_DATA_INTEGER;
        data->integer = NUM2LL(value);
    } else if (RB_TYPE_P(value, T_STRING) || SYMBOL_P(value)) {
        data->type = BIGIP_DATA_TEXT;
        data->text = arena_text(self, value, "a value");
    } else if (RB_TYPE_P(value, T_ARRAY)) {
        long length = RARRAY_LEN(value);
        bigip_data *items = arena_alloc(self, sizeof(bigip_data) * (size_t) length);
        for (long i = 0; i < length; ++i) {
            VALUE item = rb_ary_entry(value, i);
            if (NIL_P(item) || RB_TYPE_P(item, T_ARRAY)) {
                rb_raise(rb_eTypeError, "an item of a list is a String, an Integer, true or false");
            }
            arena_data(self, item, &items[i]);
        }
        data->type = BIGIP_DATA_LIST;
        data->items = items;
        data->count = (size_t) length;
    } else {
        rb_raise(rb_eTypeError, "a value is a String, an Integer, true, false or an Array, not %s",
                 rb_obj_classname(value));
    }
}

/* The limit of a call: nil has none. */
static uint32_t
limit_ms(VALUE milliseconds)
{
    return NIL_P(milliseconds) ? 0 : NUM2UINT(milliseconds);
}

/* ---------------------------------------------------------------- errors */

static VALUE
error_fields(const bigip_error *error)
{
    VALUE fields = rb_hash_new();
#define FIELD(name, value) rb_hash_aset(fields, rb_str_new_cstr(name), value)
    FIELD("kind", str(bigip_error_kind(error)));
    FIELD("code", str(bigip_error_code(error)));
    FIELD("class", str(bigip_error_class(error)));
    FIELD("message", str(bigip_error_message(error)));
    FIELD("retry", str(bigip_error_retry(error)));
    FIELD("delivery", str(bigip_error_delivery(error)));
    FIELD("retryable", bigip_error_retryable(error) ? Qtrue : Qfalse);
    FIELD("run", str(bigip_error_run(error)));
    FIELD("attempt", str(bigip_error_attempt(error)));
    FIELD("winner", str(bigip_error_winner(error)));
    uint16_t status = bigip_error_native_status(error);
    FIELD("native_status", status == 0 ? Qnil : INT2FIX(status));
    FIELD("operation", str(bigip_error_operation(error)));
    FIELD("device", str(bigip_error_device(error)));
    FIELD("source", str(bigip_error_source(error)));
    FIELD("step", str(bigip_error_step(error)));
    uint64_t seconds = bigip_error_retry_after(error);
    FIELD("retry_after", seconds == 0 ? Qnil : ULL2NUM(seconds));
    FIELD("record", str(bigip_error_record(error)));
    /* The error lends its cause, so the fields of the cause are read before the caller frees it. */
    const bigip_error *cause = bigip_error_cause(error);
    FIELD("cause", cause == NULL ? Qnil : error_fields(cause));
#undef FIELD
    return fields;
}

/* An error that is not raised, such as a blocker of a preview. */
static VALUE
error_value(const bigip_error *error, VALUE adaptor)
{
    return rb_funcall(mFront, id_error, 2, error_fields(error), adaptor);
}

/* The fields of an error, or of "no error" for NULL. */
static VALUE
error_fields_of(const bigip_error *error)
{
    if (error != NULL) {
        return error_fields(error);
    }
    VALUE fields = rb_hash_new();
    rb_hash_aset(fields, rb_str_new_cstr("class"), rb_str_new_cstr("internal"));
    rb_hash_aset(fields, rb_str_new_cstr("code"), rb_str_new_cstr("bigip.ruby.no-error"));
    rb_hash_aset(fields, rb_str_new_cstr("message"), rb_str_new_cstr("the library failed with no error"));
    return fields;
}

static void
raise_fields(VALUE fields, VALUE adaptor, VALUE cause)
{
    rb_funcall(mFront, id_raise_error, 3, fields, adaptor, cause);
    rb_raise(rb_eRuntimeError, "the error was not raised");
}

/* Frees the error, then raises it. The caller frees every other handle first. */
static void
raise_error(bigip_error *error, VALUE adaptor, VALUE cause)
{
    VALUE fields = error_fields_of(error);
    bigip_error_free(error);
    raise_fields(fields, adaptor, cause);
}

/* ---------------------------------------------------------------- the registry of callbacks */

typedef struct call_context call_context;

/* The waits of one adaptor, so that a callback on the dispatcher finds its wait. The adaptor and
 * each of its callbacks hold a reference. registry_lock guards it. */
typedef struct group {
    int refs;
    call_context *waits;
} group;

typedef struct callback {
    VALUE target; /* a callable for a driver; a resolver */
    group *group;
    struct callback *prev, *next;
} callback;

static pthread_mutex_t registry_lock = PTHREAD_MUTEX_INITIALIZER;
static callback registry = {Qnil, NULL, &registry, &registry};
static VALUE registry_root = Qnil; /* a global root: its mark function marks the registry */

static void
registry_mark(void *unused)
{
    (void) unused;
    pthread_mutex_lock(&registry_lock);
    for (callback *entry = registry.next; entry != &registry; entry = entry->next) {
        rb_gc_mark(entry->target);
    }
    pthread_mutex_unlock(&registry_lock);
}

static const rb_data_type_t registry_type = {.wrap_struct_name = "BigIP::Registry",
                                             .function = {.dmark = registry_mark}};

/* With registry_lock. */
static void
group_release_locked(group *self)
{
    if (self != NULL && --self->refs == 0) {
        free(self);
    }
}

static void
group_release(group *self)
{
    pthread_mutex_lock(&registry_lock);
    group_release_locked(self);
    pthread_mutex_unlock(&registry_lock);
}

/* The reference of Adaptor.native_open, until the adaptor takes it. The GC frees it if the open
 * raises. */
static void
group_holder_free(void *pointer)
{
    group_release(pointer);
}

static const rb_data_type_t group_holder_type = {.wrap_struct_name = "BigIP::Waits",
                                                 .function = {.dfree = group_holder_free},
                                                 .flags = RUBY_TYPED_FREE_IMMEDIATELY};

static VALUE
group_new(group **out)
{
    VALUE holder = TypedData_Wrap_Struct(0, &group_holder_type, NULL);
    group *self = calloc(1, sizeof *self);
    if (self == NULL) {
        rb_raise(rb_eNoMemError, "no memory for an adaptor");
    }
    self->refs = 1;
    RTYPEDDATA_DATA(holder) = self;
    *out = self;
    return holder;
}

static callback *
callback_new(VALUE target, group *owner)
{
    callback *entry = malloc(sizeof *entry);
    if (entry == NULL) {
        rb_raise(rb_eNoMemError, "no memory for a callback");
    }
    entry->target = target;
    entry->group = owner;
    pthread_mutex_lock(&registry_lock);
    ++owner->refs;
    entry->next = registry.next;
    entry->prev = &registry;
    registry.next->prev = entry;
    registry.next = entry;
    pthread_mutex_unlock(&registry_lock);
    return entry;
}

/* The library calls this from any thread, after the last use. It does not touch Ruby. */
static void
callback_release(void *context)
{
    callback *entry = context;
    pthread_mutex_lock(&registry_lock);
    entry->prev->next = entry->next;
    entry->next->prev = entry->prev;
    group_release_locked(entry->group);
    pthread_mutex_unlock(&registry_lock);
    free(entry);
}

/* ---------------------------------------------------------------- calls and callbacks */

/* The state of one wait, on the stack of the Ruby thread that waits. The GC scans that stack. */
struct call_context {
    int jump;                 /* a jump of a callback on this thread: a throw or an exception */
    volatile VALUE cause;     /* the last StandardError of a callback of this wait */
    volatile VALUE exception; /* another exception of a callback on the dispatcher */
    uint64_t id;              /* not 0 while the wait is in its group */
    group *group;
    call_context *next;
};

/* Set only while this thread waits without the GVL. */
static _Thread_local call_context *current_call;

enum { JOB_DRIVER, JOB_RESOLVER };

typedef struct job {
    int kind;
    callback *entry;
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    const bigip_secret_lookup *lookup;
    bigip_secret_answer *secret_answer;
    call_context *context; /* NULL on the dispatcher */
    uint64_t wait;         /* on the dispatcher: the wait that gets an exception, or 0 */
    VALUE error;           /* on the dispatcher: the exception of the job, or Qnil */
    VALUE body, secret;    /* copies that this module overwrites */
    VALUE keep;            /* an Array on the stack of the Ruby thread that runs the job: the GC
                            * does not see the stack of a thread of the library */
    struct exchange *exchange;
    bool ok;
    int state;             /* on the dispatcher: a jump to continue after the job */
    int done;
    struct job *next;
} job;

typedef struct exchange {
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    bool answered;
} exchange;

static const rb_data_type_t exchange_type = {.wrap_struct_name = "BigIP::Exchange",
                                             .function = {.dfree = RUBY_TYPED_DEFAULT_FREE},
                                             .flags = RUBY_TYPED_FREE_IMMEDIATELY};

static VALUE
driver_body(VALUE data)
{
    job *self = (job *) data;
    const bigip_rest_message *request = self->request;
    VALUE headers = rb_hash_new();
    for (size_t i = 0; i < request->header_count; ++i) {
        rb_hash_aset(headers, bytes_text(request->headers[i].name), bytes_text(request->headers[i].value));
    }
    rb_ary_push(self->keep, headers);
    if (request->body.length != 0) {
        self->body = rb_str_new((const char *) request->body.data, (long) request->body.length);
        rb_ary_push(self->keep, self->body);
    }
    VALUE method = rb_utf8_str_new_cstr(request->method);
    rb_ary_push(self->keep, method);
    VALUE target = rb_utf8_str_new_cstr(request->target);
    rb_ary_push(self->keep, target);
    VALUE message = rb_funcall(cRestRequest, id_new, 4, method, target, headers, self->body);
    rb_ary_push(self->keep, message);
    exchange *place;
    VALUE holder = TypedData_Make_Struct(cExchange, exchange, &exchange_type, place);
    rb_ary_push(self->keep, holder);
    place->request = request;
    place->answer = self->answer;
    self->exchange = place;
    rb_ivar_set(message, id_exchange, holder);

    VALUE found = rb_funcall(self->entry->target, id_call, 1, message);
    if (place->answered) {
        return Qtrue;
    }
    VALUE answer = rb_funcall(mFront, id_drive_answer, 1, found);
    const int status = NUM2INT(rb_ary_entry(answer, 0));
    if (status < 0 || status > UINT16_MAX || !bigip_rest_answer_set_status(self->answer, (uint16_t) status)) {
        rb_raise(rb_eArgError, "the status is not an HTTP status");
    }
    VALUE pairs = rb_ary_entry(answer, 1);
    for (long i = 0; i < RARRAY_LEN(pairs); ++i) {
        VALUE pair = rb_ary_entry(pairs, i);
        VALUE name = rb_ary_entry(pair, 0), value = rb_ary_entry(pair, 1);
        if (!bigip_rest_answer_add_header(self->answer, StringValueCStr(name), StringValueCStr(value))) {
            rb_raise(rb_eArgError, "a header of the answer is not correct");
        }
    }
    VALUE content = rb_ary_entry(answer, 2);
    StringValue(content);
    bigip_rest_answer_add_body(self->answer, RSTRING_PTR(content), (size_t) RSTRING_LEN(content));
    RB_GC_GUARD(content);
    RB_GC_GUARD(holder);
    return Qtrue;
}

static VALUE
driver_cleanup(VALUE data)
{
    job *self = (job *) data;
    overwrite(self->body);
    if (self->exchange != NULL) {
        self->exchange->request = NULL;
        self->exchange->answer = NULL;
    }
    return Qnil;
}

static VALUE
driver_call(VALUE data)
{
    return rb_ensure(driver_body, data, driver_cleanup, data);
}

static VALUE
resolver_body(VALUE data)
{
    job *self = (job *) data;
    const bigip_secret_lookup *lookup = self->lookup;
    VALUE settings = rb_hash_new();
    for (size_t i = 0; i < lookup->setting_count; ++i) {
        rb_hash_aset(settings, rb_utf8_str_new_cstr(lookup->settings[i].name),
                     rb_utf8_str_new_cstr(lookup->settings[i].value));
    }
    VALUE arguments[] = {
        self->entry->target, rb_utf8_str_new_cstr(lookup->location ? lookup->location : ""),
        rb_utf8_str_new_cstr(lookup->source ? lookup->source : ""),
        lookup->version ? rb_utf8_str_new_cstr(lookup->version) : Qnil,
        rb_utf8_str_new_cstr(lookup->kind ? lookup->kind : ""), settings,
        rb_utf8_str_new_cstr(lookup->application ? lookup->application : ""),
    };
    VALUE found = rb_funcallv(mFront, id_resolve, 7, arguments);
    if (NIL_P(found)) {
        return Qtrue; /* the store does not have the secret */
    }
    StringValue(found);
    rb_ary_push(self->keep, found);
    self->secret = found;
    if (!bigip_secret_answer_set(self->secret_answer, RSTRING_PTR(found), (size_t) RSTRING_LEN(found))) {
        rb_raise(rb_eArgError, "the library refused the value of the secret");
    }
    return Qtrue;
}

static VALUE
resolver_cleanup(VALUE data)
{
    overwrite(((job *) data)->secret);
    return Qnil;
}

static VALUE
resolver_call(VALUE data)
{
    return rb_ensure(resolver_body, data, resolver_cleanup, data);
}

/* Runs the Ruby code of a job, with the GVL. Nothing leaves this function by a jump. */
static void *
job_run(void *data)
{
    job *self = data;
    int state = 0;
    volatile VALUE keep = rb_ary_new();
    self->keep = keep;
    self->body = Qnil;
    self->secret = Qnil;
    self->error = Qnil;
    self->exchange = NULL;
    rb_protect(self->kind == JOB_DRIVER ? driver_call : resolver_call, (VALUE) self, &state);
    RB_GC_GUARD(keep);
    self->ok = state == 0;
    if (state != 0) {
        VALUE error = rb_errinfo();
        const bool object = RB_TYPE_P(error, T_OBJECT) && RTEST(rb_obj_is_kind_of(error, rb_eException));
        if (self->context != NULL) {
            /* The Ruby thread that waits. */
            if (object && RTEST(rb_obj_is_kind_of(error, rb_eStandardError))) {
                self->context->cause = error;
                rb_set_errinfo(Qnil);
            } else {
                /* The thread that waits continues it after the call. */
                self->context->jump = state;
            }
        } else if (FIXNUM_P(error)) {
            /* A kill or a terminate of the dispatcher, which continues after the job. */
            self->state = state;
        } else {
            /* The dispatcher gives the exception to its wait. A throw has no catch on this
             * thread, so it is an UncaughtThrowError, which the wait throws again. */
            self->error = object ? error : Qnil;
            rb_set_errinfo(Qnil);
        }
    }
    return NULL;
}

/* ------------------------------------------------------------- the waits of each adaptor */

static uint64_t last_wait;

/* With the GVL, around each wait. */
static void
wait_enter(call_context *context)
{
    if (context->group == NULL) {
        return;
    }
    pthread_mutex_lock(&registry_lock);
    context->id = ++last_wait;
    context->next = context->group->waits;
    context->group->waits = context;
    pthread_mutex_unlock(&registry_lock);
}

static void
wait_leave(call_context *context)
{
    if (context->group == NULL || context->id == 0) {
        return;
    }
    pthread_mutex_lock(&registry_lock);
    for (call_context **place = &context->group->waits; *place != NULL; place = &(*place)->next) {
        if (*place == context) {
            *place = context->next;
            break;
        }
    }
    context->id = 0;
    context->next = NULL;
    pthread_mutex_unlock(&registry_lock);
}

/* On a thread of the library: the one wait of the group of the callback, or 0. False if that
 * wait already has an exception, so the job gets no answer. */
static bool
find_wait(job *self)
{
    self->wait = 0;
    group *owner = self->entry->group;
    if (owner == NULL) {
        return true;
    }
    bool go = true;
    pthread_mutex_lock(&registry_lock);
    call_context *only = owner->waits;
    if (only != NULL && only->next == NULL) {
        self->wait = only->id;
        go = only->jump == 0 && NIL_P(only->exception);
    }
    pthread_mutex_unlock(&registry_lock);
    return go;
}

/* On the dispatcher, with the GVL: the wait of the job gets its exception, if it still waits. */
static void
give_exception(job *self, VALUE error)
{
    if (self->wait == 0 || NIL_P(error)) {
        return;
    }
    const bool standard = RTEST(rb_obj_is_kind_of(error, rb_eStandardError));
    pthread_mutex_lock(&registry_lock);
    for (call_context *wait = self->entry->group->waits; wait != NULL; wait = wait->next) {
        if (wait->id == self->wait) {
            if (standard) {
                wait->cause = error;
            } else if (NIL_P(wait->exception)) {
                wait->exception = error;
            }
            break;
        }
    }
    pthread_mutex_unlock(&registry_lock);
}

/* ------------------------------------------------ the dispatcher: a Ruby thread for callbacks */

static pthread_mutex_t queue_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t queue_ready = PTHREAD_COND_INITIALIZER;
static pthread_cond_t job_done = PTHREAD_COND_INITIALIZER;
static job *queue_head, *queue_tail;
static int dispatcher_open, dispatcher_wake;
static pid_t dispatcher_pid;
static VALUE dispatcher_thread = Qnil;

/* A thread of the library waits here for the dispatcher. */
static bool
dispatch(job *self)
{
    if (!find_wait(self)) {
        return false;
    }
    pthread_mutex_lock(&queue_lock);
    if (!dispatcher_open || dispatcher_pid != getpid()) {
        pthread_mutex_unlock(&queue_lock);
        return false;
    }
    self->next = NULL;
    self->done = 0;
    self->ok = false;
    if (queue_tail == NULL) {
        queue_head = self;
    } else {
        queue_tail->next = self;
    }
    queue_tail = self;
    pthread_cond_signal(&queue_ready);
    while (!self->done) {
        pthread_cond_wait(&job_done, &queue_lock);
    }
    pthread_mutex_unlock(&queue_lock);
    return self->ok;
}

static void *
take_job(void *unused)
{
    (void) unused;
    pthread_mutex_lock(&queue_lock);
    while (queue_head == NULL && !dispatcher_wake) {
        pthread_cond_wait(&queue_ready, &queue_lock);
    }
    job *next = queue_head;
    if (next != NULL) {
        queue_head = next->next;
        if (queue_head == NULL) {
            queue_tail = NULL;
        }
    }
    dispatcher_wake = 0;
    pthread_mutex_unlock(&queue_lock);
    return next;
}

static void
wake_dispatcher(void *unused)
{
    (void) unused;
    pthread_mutex_lock(&queue_lock);
    dispatcher_wake = 1;
    pthread_cond_signal(&queue_ready);
    pthread_mutex_unlock(&queue_lock);
}

static VALUE
dispatcher_loop(VALUE unused)
{
    (void) unused;
    for (;;) {
        job *next = rb_thread_call_without_gvl(take_job, NULL, wake_dispatcher, NULL);
        if (next == NULL) {
            rb_thread_check_ints();
            continue;
        }
        next->context = NULL;
        next->state = 0;
        job_run(next);
        volatile VALUE error = next->error;
        give_exception(next, error);
        RB_GC_GUARD(error);
        const int state = next->state;
        pthread_mutex_lock(&queue_lock);
        next->done = 1; /* the thread of the library can now free the job */
        pthread_cond_broadcast(&job_done);
        pthread_mutex_unlock(&queue_lock);
        if (state != 0) {
            rb_jump_tag(state);
        }
    }
    return Qnil;
}

/* Each waiting job gets "no answer", and later jobs too. */
static VALUE
dispatcher_close(VALUE unused)
{
    (void) unused;
    pthread_mutex_lock(&queue_lock);
    dispatcher_open = 0;
    for (job *pending = queue_head; pending != NULL;) {
        job *next = pending->next;
        pending->ok = false;
        pending->done = 1;
        pending = next;
    }
    queue_head = queue_tail = NULL;
    pthread_cond_broadcast(&job_done);
    pthread_mutex_unlock(&queue_lock);
    return Qnil;
}

static VALUE
dispatcher_main(void *unused)
{
    (void) unused;
    return rb_ensure(dispatcher_loop, Qnil, dispatcher_close, Qnil);
}

/* With the GVL. Starts the dispatcher, also again in a child process after fork. */
static void
ensure_dispatcher(void)
{
    const pid_t pid = getpid();
    if (dispatcher_open && dispatcher_pid == pid && RTEST(rb_funcall(dispatcher_thread, rb_intern("alive?"), 0))) {
        return;
    }
    if (dispatcher_pid != pid) {
        /* After fork, only this thread exists, and the locks can be in any state. */
        pthread_mutex_init(&queue_lock, NULL);
        pthread_cond_init(&queue_ready, NULL);
        pthread_cond_init(&job_done, NULL);
        queue_head = queue_tail = NULL;
    }
    pthread_mutex_lock(&queue_lock);
    dispatcher_open = 1;
    dispatcher_wake = 0;
    dispatcher_pid = pid;
    pthread_mutex_unlock(&queue_lock);
    dispatcher_thread = rb_thread_create(dispatcher_main, NULL);
    rb_funcall(dispatcher_thread, rb_intern("name="), 1, rb_str_new_cstr("bigip-callbacks"));
    rb_funcall(dispatcher_thread, rb_intern("report_on_exception="), 1, Qfalse);
}

/* Each callback of the library comes here, on any thread. */
static bool
run_job(job *self)
{
    call_context *context = current_call;
    if (context != NULL) {
        /* The Ruby thread that waits: take the GVL again for the callback. Each wait has a call,
         * so the library calls back on its own thread, but this stays correct if it does not. */
        if (context->jump != 0) {
            return false;
        }
        self->context = context;
        self->state = 0;
        current_call = NULL;
        rb_thread_call_with_gvl(job_run, self);
        current_call = context;
        return self->ok;
    }
    if (ruby_native_thread_p()) {
        /* A Ruby thread that holds the GVL. This module waits only without it, so this is a
         * call of the library that does no wait. */
        self->context = NULL;
        self->state = 0;
        job_run(self);
        if (self->state != 0) {
            rb_set_errinfo(Qnil);
        }
        return self->ok;
    }
    return dispatch(self);
}

static bool
send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    job self;
    memset(&self, 0, sizeof self);
    self.kind = JOB_DRIVER;
    self.entry = context;
    self.request = request;
    self.answer = answer;
    return run_job(&self);
}

static bool
resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer)
{
    job self;
    memset(&self, 0, sizeof self);
    self.kind = JOB_RESOLVER;
    self.entry = context;
    self.lookup = lookup;
    self.secret_answer = answer;
    return run_job(&self);
}

/* ---------------------------------------------------------------- waits without the GVL */

enum {
    OP_OPEN, OP_LOAD, OP_TX_LOAD, OP_QUALIFY, OP_SUBMIT, OP_COMMIT, OP_PREPARE, OP_PREPARED_COMMIT,
    OP_PREPARED_STOP, OP_RUN_STATUS, OP_RUN_OUTCOME, OP_RUN_STOP, OP_REVERT, OP_ADAPTOR_RUN, OP_RECOVER,
    OP_ADOPT
};

/* The input of an adoption. */
typedef struct {
    const bigip_key *const *keys;
    size_t key_count;
    bigip_adoption adoption;
} adopt_input;

typedef struct {
    int op;
    const void *a, *b;
    void *subject;
    uint32_t limit;      /* milliseconds, or 0 for none */
    group *group;        /* for OP_OPEN: the group of the new adaptor */
    const bigip_call *call;
    void *out;
    bigip_error *error;
    bigip_result result;
    bool ran;
    call_context *context;
    call_context *saved;
} wait_call;

static void *
wait_body(void *data)
{
    wait_call *self = data;
    const bigip_call *call = self->call;
    self->ran = true;
    self->saved = current_call;
    current_call = self->context;
    switch (self->op) {
    case OP_OPEN:
        self->result = bigip_adaptor_open(self->a, self->b, call, (bigip_adaptor **) &self->out, &self->error);
        break;
    case OP_LOAD:
        /* The options are on the stack of device_load, which can change them. */
        ((bigip_load_options *) self->b)->call = call;
        self->result = bigip_device_load(self->a, self->b, (bigip_view **) &self->out, &self->error);
        break;
    case OP_TX_LOAD:
        self->result = bigip_transaction_load(self->subject, call, &self->error);
        break;
    case OP_QUALIFY:
        self->result = bigip_transaction_qualify(self->subject, call, (bigip_preview **) &self->out, &self->error);
        break;
    case OP_SUBMIT:
        self->result = bigip_transaction_submit(self->subject, call, (bigip_run **) &self->out, &self->error);
        break;
    case OP_COMMIT:
        self->result = bigip_transaction_commit(self->subject, call, (bigip_outcome **) &self->out, &self->error);
        break;
    case OP_PREPARE:
        self->result =
            bigip_transaction_prepare(self->subject, call, (bigip_prepared **) &self->out, &self->error);
        break;
    case OP_PREPARED_COMMIT:
        self->result = bigip_prepared_commit(self->subject, call, (bigip_outcome **) &self->out, &self->error);
        break;
    case OP_PREPARED_STOP:
        self->result = bigip_prepared_stop(self->subject, call, (bigip_run_status **) &self->out, &self->error);
        break;
    case OP_RUN_STATUS:
        self->result = bigip_run_status_of(self->a, call, (bigip_run_status **) &self->out, &self->error);
        break;
    case OP_RUN_OUTCOME:
        self->result = bigip_run_outcome(self->a, call, (bigip_outcome **) &self->out, &self->error);
        break;
    case OP_RUN_STOP:
        self->result = bigip_run_stop(self->a, call, (bigip_run_status **) &self->out, &self->error);
        break;
    case OP_REVERT:
        self->result = bigip_outcome_revert(self->a, call, (bigip_outcome **) &self->out, &self->error);
        break;
    case OP_ADAPTOR_RUN:
        self->result = bigip_adaptor_run(self->a, self->b, call, (bigip_run **) &self->out, &self->error);
        break;
    case OP_RECOVER:
        self->result = bigip_adaptor_recover(self->a, call, (bigip_run_statuses **) &self->out, &self->error);
        break;
    case OP_ADOPT: {
        /* The adoption is on the stack of device_adopt, with its keys. */
        adopt_input *input = (adopt_input *) self->b;
        input->adoption.call = call;
        self->result = bigip_device_adopt(self->a, input->keys, input->key_count, &input->adoption,
                                          (bigip_claims **) &self->out, &self->error);
        break;
    }
    default:
        self->result = BIGIP_FAILED;
    }
    current_call = self->saved;
    return NULL;
}

static void
free_output(int op, void *out)
{
    if (out == NULL) {
        return;
    }
    switch (op) {
    case OP_OPEN: bigip_adaptor_free(out); break;
    case OP_LOAD: bigip_view_free(out); break;
    case OP_QUALIFY: bigip_preview_free(out); break;
    case OP_SUBMIT: case OP_ADAPTOR_RUN: bigip_run_free(out); break;
    case OP_PREPARE: bigip_prepared_free(out); break;
    case OP_COMMIT: case OP_PREPARED_COMMIT: case OP_RUN_OUTCOME: case OP_REVERT: bigip_outcome_free(out); break;
    case OP_PREPARED_STOP: case OP_RUN_STATUS: case OP_RUN_STOP: bigip_run_status_free(out); break;
    case OP_RECOVER: bigip_run_statuses_free(out); break;
    case OP_ADOPT: bigip_claims_free(out); break;
    default: break;
    }
}

/* The inputs that the wait owns: the profiles and the providers of an open. */
static void
free_inputs(wait_call *self)
{
    if (self->op == OP_OPEN) {
        bigip_profiles_free((bigip_profiles *) self->a);
        bigip_providers_free((bigip_providers *) self->b);
        self->a = self->b = NULL;
    }
}

/* The unblocking function: Ruby calls it on another thread, without the GVL, for Thread#raise,
 * Thread#kill, a signal or the end of the process. */
static void
cancel_call(void *call)
{
    bigip_call_cancel(call);
}

static VALUE
check_interrupts(VALUE unused)
{
    (void) unused;
    rb_thread_check_ints();
    return Qnil;
}

/* Raises a pending interrupt of this thread, such as the exception of Thread#raise, after the
 * inputs are freed. Returns if there is none, or if its handler (a trap) raised nothing. */
static void
raise_interrupt(wait_call *self)
{
    int state = 0;
    rb_protect(check_interrupts, Qnil, &state);
    if (state != 0) {
        free_inputs(self);
        rb_jump_tag(state);
    }
}

static VALUE eUncaughtThrow;
static group *adaptor_group(VALUE adaptor);

static VALUE
throw_again(VALUE error)
{
    rb_throw_obj(rb_funcall(error, rb_intern("tag"), 0), rb_funcall(error, rb_intern("value"), 0));
    return Qnil;
}

/* A throw in a callback on the dispatcher is an UncaughtThrowError there. The thread that waits
 * throws it again, to its catch. Returns if this thread has no catch for it either. */
static void
throw_to_catch(VALUE cause)
{
    if (NIL_P(cause) || !RTEST(rb_obj_is_kind_of(cause, eUncaughtThrow))) {
        return;
    }
    int state = 0;
    rb_protect(throw_again, cause, &state);
    if (state == 0) {
        return;
    }
    VALUE error = rb_errinfo();
    if (RB_TYPE_P(error, T_OBJECT) && RTEST(rb_obj_is_kind_of(error, eUncaughtThrow))) {
        rb_set_errinfo(Qnil);
        return;
    }
    rb_jump_tag(state);
}

/* Waits without the GVL, on a call with the limit of the wait. Raises the error of the call, an
 * interrupt of this thread, or the exception or the jump of a callback. Returns the output,
 * which belongs to the caller. */
static void *
wait_for(wait_call *self, VALUE adaptor)
{
    call_context context;
    memset(&context, 0, sizeof context);
    context.cause = Qnil;
    context.exception = Qnil;
    context.group = self->group != NULL ? self->group : adaptor_group(adaptor);
    self->context = &context;
    self->out = NULL;
    self->error = NULL;
    self->ran = false;
    bool interrupted = false;
    while (!self->ran) {
        ensure_dispatcher();
        bigip_call *call = bigip_call_new(self->limit);
        self->call = call;
        wait_enter(&context);
        /* This form calls wait_body only if no interrupt is pending, and does not raise one
         * after it: this function frees each handle first. */
        rb_thread_call_without_gvl2(wait_body, self, cancel_call, call);
        wait_leave(&context);
        interrupted = bigip_call_cancelled(call);
        bigip_call_free(call);
        self->call = NULL;
        if (!self->ran) {
            raise_interrupt(self);
        }
    }

    volatile VALUE cause = context.cause;
    volatile VALUE exception = context.exception;
    if (context.jump != 0 || !NIL_P(exception)) {
        free_output(self->op, self->out);
        bigip_error_free(self->error);
        free_inputs(self);
        if (context.jump != 0) {
            rb_jump_tag(context.jump);
        }
        rb_exc_raise(exception);
    }
    if (self->result != BIGIP_SUCCEEDED) {
        free_output(self->op, self->out);
        VALUE fields = error_fields_of(self->error);
        bigip_error_free(self->error);
        free_inputs(self);
        if (interrupted) {
            /* The cancel was for an interrupt: raise that, not the error of the cancel. */
            raise_interrupt(self);
        }
        throw_to_catch(cause);
        raise_fields(fields, adaptor, cause);
    }
    free_inputs(self);
    RB_GC_GUARD(cause);
    RB_GC_GUARD(exception);
    return self->out;
}

/* ---------------------------------------------------------------- handles */

typedef struct {
    void *pointer;
    VALUE adaptor; /* for the errors and the runs; Qnil for an adaptor */
    VALUE owner;   /* keeps a lent value valid; Qnil if the handle owns it */
    group *group;  /* an adaptor: its waits */
} handle;

static void
handle_mark(void *data)
{
    handle *self = data;
    rb_gc_mark(self->adaptor);
    rb_gc_mark(self->owner);
}

#define HANDLE_TYPE(variable, label, free_function)                                                  \
    static void variable##_free(void *data)                                                           \
    {                                                                                                 \
        handle *self = data;                                                                          \
        if (NIL_P(self->owner)) {                                                                     \
            free_function(self->pointer);                                                             \
        }                                                                                             \
        ruby_xfree(self);                                                                             \
    }                                                                                                 \
    static const rb_data_type_t variable = {                                                          \
        .wrap_struct_name = label, .function = {.dmark = handle_mark, .dfree = variable##_free}};

static void
adaptor_free(void *data)
{
    handle *self = data;
    bigip_adaptor_free(self->pointer);
    group_release(self->group);
    ruby_xfree(self);
}

static const rb_data_type_t adaptor_type = {
    .wrap_struct_name = "BigIP::Adaptor", .function = {.dmark = handle_mark, .dfree = adaptor_free}};

HANDLE_TYPE(device_type, "BigIP::Device", bigip_device_free)
HANDLE_TYPE(key_type, "BigIP::Key", bigip_key_free)
HANDLE_TYPE(view_type, "BigIP::View::Handle", bigip_view_free)
HANDLE_TYPE(transaction_type, "BigIP::Transaction", bigip_transaction_free)
HANDLE_TYPE(prepared_type, "BigIP::Prepared", bigip_prepared_free)
HANDLE_TYPE(run_type, "BigIP::Run", bigip_run_free)
HANDLE_TYPE(outcome_type, "BigIP::Outcome", bigip_outcome_free)
HANDLE_TYPE(fixture_type, "BigIP::FixtureDevice", bigip_fixture_device_free)

static VALUE
wrap(VALUE klass, const rb_data_type_t *type, void *pointer, VALUE adaptor, VALUE owner)
{
    handle *self = ALLOC(handle);
    self->pointer = pointer;
    self->adaptor = adaptor;
    self->owner = owner;
    self->group = NULL;
    return TypedData_Wrap_Struct(klass, type, self);
}

static handle *
unwrap(VALUE object, const rb_data_type_t *type, const char *expected)
{
    if (!rb_typeddata_is_kind_of(object, type)) {
        rb_raise(rb_eTypeError, "expected a %s, not %s", expected, rb_obj_classname(object));
    }
    return RTYPEDDATA_DATA(object);
}

#define ADAPTOR(object) unwrap(object, &adaptor_type, "BigIP::Adaptor")
#define DEVICE(object) unwrap(object, &device_type, "BigIP::Device")
#define TRANSACTION(object) unwrap(object, &transaction_type, "BigIP::Transaction")
#define PREPARED(object) unwrap(object, &prepared_type, "BigIP::Prepared")
#define RUN(object) unwrap(object, &run_type, "BigIP::Run")
#define OUTCOME(object) unwrap(object, &outcome_type, "BigIP::Outcome")
#define FIXTURE(object) unwrap(object, &fixture_type, "BigIP::FixtureDevice")

static group *
adaptor_group(VALUE adaptor)
{
    return NIL_P(adaptor) ? NULL : ADAPTOR(adaptor)->group;
}

static const bigip_key *
key_of(VALUE object)
{
    return unwrap(object, &key_type, "BigIP::Key")->pointer;
}

/* A Key with its kind and name. The owner keeps a lent key valid. */
static VALUE
key_value(const bigip_key *key, bool owned, VALUE owner)
{
    VALUE object = wrap(cKey, &key_type, (void *) key, Qnil, owned ? Qnil : owner);
    rb_ivar_set(object, rb_intern("@kind"), str(bigip_key_kind(key)));
    rb_ivar_set(object, rb_intern("@name"), str(bigip_key_name(key)));
    return rb_obj_freeze(object);
}

static VALUE
run_value(bigip_run *run, VALUE adaptor)
{
    VALUE object = wrap(cRun, &run_type, run, adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@id"), str(bigip_run_id(run)));
    return rb_obj_freeze(object);
}

static VALUE
status_value(const bigip_run_status *status)
{
    return rb_funcall(cRunStatus, id_new, 3, str(bigip_run_status_id(status)), str(bigip_run_status_state(status)),
                      UINT2NUM(bigip_run_status_attempts(status)));
}

static VALUE
outcome_value(bigip_outcome *outcome, VALUE adaptor)
{
    VALUE object = wrap(cOutcome, &outcome_type, outcome, adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@committed"), bigip_outcome_committed(outcome) ? Qtrue : Qfalse);
    rb_ivar_set(object, rb_intern("@attempt"), str(bigip_outcome_attempt(outcome)));
    return rb_obj_freeze(object);
}

static VALUE
preview_value(bigip_preview *preview, VALUE adaptor)
{
    VALUE changes = rb_ary_new();
    for (size_t i = 0; i < bigip_preview_change_count(preview); ++i) {
        const bigip_change *change = bigip_preview_change_at(preview, i);
        VALUE path = rb_ary_new_capa((long) change->path_count);
        for (size_t j = 0; j < change->path_count; ++j) {
            rb_ary_push(path, str(change->path[j]));
        }
        VALUE arguments[] = {str(change->kind), str(change->name), rb_obj_freeze(path), str(change->classification),
                             data_value(&change->before), str(change->operation), data_value(&change->value)};
        rb_ary_push(changes, rb_funcallv(cChange, id_new, 7, arguments));
    }
    VALUE blockers = rb_ary_new();
    for (size_t i = 0; i < bigip_preview_blocker_count(preview); ++i) {
        rb_ary_push(blockers, error_value(bigip_preview_blocker_at(preview, i), adaptor));
    }
    VALUE arguments[] = {str(bigip_preview_digest(preview)), bigip_preview_ready(preview) ? Qtrue : Qfalse,
                         rb_obj_freeze(changes), rb_obj_freeze(blockers), str(bigip_preview_json(preview))};
    return rb_funcallv(cPreview, id_new, 5, arguments);
}

struct preview_conversion {
    bigip_preview *preview;
    VALUE adaptor;
};

static VALUE
convert_preview(VALUE data)
{
    struct preview_conversion *self = (struct preview_conversion *) data;
    return preview_value(self->preview, self->adaptor);
}

static VALUE
free_preview(VALUE data)
{
    bigip_preview_free(((struct preview_conversion *) data)->preview);
    return Qnil;
}

/* ---------------------------------------------------------------- Adaptor */

/* The profile of an entry [authority, kind, target, extra] that is not an archive: :rest,
 * :fixture, :tmsh, or :ordered with an Array of entries. NULL with the error, or with a message
 * for a driver that was not made. The caller frees the profile. */
static bigip_profile *
make_profile(arena *memory, VALUE entry, group *owner, bigip_error **error, VALUE *message)
{
    const char *kind = rb_id2name(SYM2ID(rb_ary_entry(entry, 1)));
    VALUE target = rb_ary_entry(entry, 2);
    bigip_profile *profile = NULL;
    if (strcmp(kind, "rest") == 0) {
        callback *entry_of_driver = callback_new(target, owner);
        char *text = NULL;
        const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, entry_of_driver, callback_release, &text);
        if (driver == NULL) {
            callback_release(entry_of_driver);
            *message = rb_str_new_cstr(text ? text : "the driver was not made");
            bigip_parse_error_free(text);
            return NULL;
        }
        bigip_rest_driver_set_verifies_tls(driver, RTEST(rb_ary_entry(entry, 3)));
        bigip_profile_driver(driver, &profile, error);
        bigip_rest_driver_free(driver);
    } else if (strcmp(kind, "fixture") == 0) {
        bigip_profile_fixture(FIXTURE(target)->pointer, &profile, error);
    } else if (strcmp(kind, "tmsh") == 0) {
        bigip_profile_fixture_tmsh(FIXTURE(target)->pointer, &profile, error);
    } else {
        const size_t count = (size_t) RARRAY_LEN(target);
        bigip_profile **parts = arena_alloc(memory, sizeof(bigip_profile *) * count);
        size_t made = 0;
        for (; made < count; ++made) {
            parts[made] = make_profile(memory, rb_ary_entry(target, (long) made), owner, error, message);
            if (parts[made] == NULL) {
                break;
            }
        }
        if (made == count) {
            bigip_profile_ordered((const bigip_profile *const *) parts, count, &profile, error);
        }
        for (size_t i = 0; i < made; ++i) {
            bigip_profile_free(parts[i]);
        }
    }
    if (profile == NULL && *error == NULL && NIL_P(*message)) {
        *message = rb_str_new_cstr("the profile was not made");
    }
    return profile;
}

static void
add_profile(bigip_profiles *profiles, arena *memory, VALUE entry, group *owner, bigip_error **error)
{
    const char *authority = arena_text(memory, rb_ary_entry(entry, 0), "an authority");
    if (rb_ary_entry(entry, 1) == ID2SYM(rb_intern("archive"))) {
        const char *name = arena_text(memory, rb_ary_entry(entry, 2), "the name of the archive");
        VALUE content = rb_ary_entry(entry, 3);
        bigip_bytes bytes = {(const uint8_t *) RSTRING_PTR(content), (size_t) RSTRING_LEN(content)};
        bigip_profiles_add_archive(profiles, authority, name, bytes, error);
        RB_GC_GUARD(content);
        return;
    }
    VALUE message = Qnil;
    bigip_profile *profile = make_profile(memory, entry, owner, error, &message);
    if (profile == NULL) {
        if (*error == NULL) {
            bigip_profiles_free(profiles);
            rb_raise(rb_eArgError, "%" PRIsVALUE, message);
        }
        return;
    }
    bigip_profiles_add(profiles, authority, profile, error);
    bigip_profile_free(profile);
    RB_GC_GUARD(message);
}

/* Checks an entry before any allocation: its kind, and its fixture, archive or parts. */
static void
check_entry(arena *memory, VALUE entry, int depth)
{
    Check_Type(entry, T_ARRAY);
    VALUE kind = rb_ary_entry(entry, 1);
    VALUE target = rb_ary_entry(entry, 2);
    if (kind == ID2SYM(rb_intern("fixture")) || kind == ID2SYM(rb_intern("tmsh"))) {
        FIXTURE(target);
    } else if (kind == ID2SYM(rb_intern("archive")) && depth == 0) {
        arena_text(memory, target, "the name of the archive");
        Check_Type(rb_ary_entry(entry, 3), T_STRING);
    } else if (kind == ID2SYM(rb_intern("ordered"))) {
        Check_Type(target, T_ARRAY);
        for (long i = 0; i < RARRAY_LEN(target); ++i) {
            check_entry(memory, rb_ary_entry(target, i), depth + 1);
        }
    } else if (kind == ID2SYM(rb_intern("archive"))) {
        rb_raise(rb_eArgError, "an ordered profile holds only REST and tmsh profiles");
    } else if (kind != ID2SYM(rb_intern("rest"))) {
        rb_raise(rb_eArgError, "the kind of a profile is not known");
    }
}

/* Adaptor.native_open([[authority, kind, target, extra], ...], [journal, resolver] or nil) */
static VALUE
adaptor_open(VALUE klass, VALUE entries, VALUE providers_spec)
{
    (void) klass;
    arena *memory;
    VALUE holder = arena_new(&memory);
    Check_Type(entries, T_ARRAY);
    /* Each text is copied first, so a conversion cannot raise after an allocation. */
    for (long i = 0; i < RARRAY_LEN(entries); ++i) {
        VALUE entry = rb_ary_entry(entries, i);
        check_entry(memory, entry, 0);
        arena_text(memory, rb_ary_entry(entry, 0), "an authority");
    }
    const char *journal = NULL;
    VALUE resolver = Qnil;
    if (!NIL_P(providers_spec)) {
        journal = arena_optional_text(memory, rb_ary_entry(providers_spec, 0), "the directory of the journal");
        resolver = rb_ary_entry(providers_spec, 1);
    }
    group *waits;
    VALUE waits_holder = group_new(&waits);
    ensure_dispatcher();

    bigip_error *error = NULL;
    bigip_profiles *profiles = bigip_profiles_new();
    for (long i = 0; i < RARRAY_LEN(entries); ++i) {
        add_profile(profiles, memory, rb_ary_entry(entries, i), waits, &error);
        if (error != NULL) {
            bigip_profiles_free(profiles);
            raise_error(error, Qnil, Qnil);
        }
    }
    bigip_providers *providers = NULL;
    if (!NIL_P(providers_spec)) {
        if (journal == NULL) {
            providers = bigip_providers_in_memory();
        } else if (bigip_providers_journal(journal, &providers, &error) != BIGIP_SUCCEEDED) {
            bigip_profiles_free(profiles);
            raise_error(error, Qnil, Qnil);
        }
        if (!NIL_P(resolver)) {
            callback *entry = callback_new(resolver, waits);
            char *message = NULL;
            const bigip_secret_resolver *made =
                bigip_secret_resolver_new(resolve_secret, entry, callback_release, &message);
            if (made == NULL) {
                callback_release(entry);
                bigip_parse_error_free(message);
                bigip_providers_free(providers);
                bigip_profiles_free(profiles);
                rb_raise(rb_eArgError, "the resolver was not made");
            }
            bigip_providers_set_secrets(providers, made);
            bigip_secret_resolver_free(made);
        }
    }
    /* The wait frees the profiles and the providers. */
    wait_call call = {.op = OP_OPEN, .a = profiles, .b = providers, .group = waits};
    bigip_adaptor *adaptor = wait_for(&call, Qnil);
    RB_GC_GUARD(holder);
    VALUE object = wrap(cAdaptor, &adaptor_type, adaptor, Qnil, Qnil);
    ((handle *) RTYPEDDATA_DATA(object))->group = waits;
    RTYPEDDATA_DATA(waits_holder) = NULL; /* the adaptor has the reference now */
    RB_GC_GUARD(waits_holder);
    return rb_obj_freeze(object);
}

static VALUE
adaptor_device(VALUE self, VALUE authority)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *name = arena_text(memory, authority, "the authority");
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    if (bigip_adaptor_device(ADAPTOR(self)->pointer, name, &device, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, self, Qnil);
    }
    RB_GC_GUARD(holder);
    VALUE object = wrap(cDevice, &device_type, device, self, Qnil);
    rb_ivar_set(object, rb_intern("@authority"), str(bigip_device_authority(device)));
    return rb_obj_freeze(object);
}

static VALUE
adaptor_run(VALUE self, VALUE id)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    wait_call call = {.op = OP_ADAPTOR_RUN, .a = ADAPTOR(self)->pointer,
                      .b = arena_text(memory, id, "the ID of the run")};
    bigip_run *run = wait_for(&call, self);
    RB_GC_GUARD(holder);
    return run_value(run, self);
}

static VALUE
adaptor_recover(VALUE self)
{
    wait_call call = {.op = OP_RECOVER, .a = ADAPTOR(self)->pointer};
    bigip_run_statuses *statuses = wait_for(&call, self);
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_run_statuses_count(statuses); ++i) {
        rb_ary_push(list, status_value(bigip_run_statuses_at(statuses, i)));
    }
    bigip_run_statuses_free(statuses);
    return rb_obj_freeze(list);
}

/* ---------------------------------------------------------------- Device and View */

static VALUE
device_key(VALUE self, VALUE kind, VALUE path)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *kind_text = arena_text(memory, kind, "the kind");
    const char *path_text = arena_text(memory, path, "the path");
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (bigip_device_key(device->pointer, kind_text, path_text, &key, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return key_value(key, true, Qnil);
}

static int
freeze_value(VALUE key, VALUE value, VALUE unused)
{
    (void) key;
    (void) unused;
    rb_obj_freeze(value);
    return ST_CONTINUE;
}

static VALUE
field_value(const bigip_field *field)
{
    static const char *states[] = {"known", "null", "unset", "unread", "opaque"};
    VALUE state = ID2SYM(rb_intern(field->state <= BIGIP_FIELD_OPAQUE ? states[field->state] : "unknown"));
    VALUE value = field->state == BIGIP_FIELD_OPAQUE && field->value.type == BIGIP_DATA_NONE
                      ? str(field->value.text) : data_value(&field->value);
    if (field->state != BIGIP_FIELD_KNOWN && field->state != BIGIP_FIELD_OPAQUE) {
        value = Qnil;
    }
    return rb_funcall(cField, id_new, 4, str(field->name), state, value, data_type(&field->value));
}

static bool
same_key(const bigip_key *one, const bigip_key *other)
{
    return one != NULL && other != NULL && strcmp(bigip_key_kind(one), bigip_key_kind(other)) == 0
           && strcmp(bigip_key_name(one), bigip_key_name(other)) == 0;
}

static VALUE
observation_value(const bigip_observation *observation, const bigip_view *view, VALUE owner)
{
    const char *source = bigip_observation_source(observation);
    VALUE fields = rb_hash_new();
    VALUE sources = rb_hash_new();
    for (size_t i = 0; i < bigip_observation_field_count(observation); ++i) {
        const bigip_field *field = bigip_observation_field_at(observation, i);
        VALUE name = str(field->name);
        rb_hash_aset(fields, name, field_value(field));
        const char *driver = bigip_observation_field_source(observation, field->name);
        if (driver != NULL && source != NULL && strcmp(driver, source) != 0) {
            rb_hash_aset(sources, name, str(driver));
        }
    }
    /* The value of each other driver, for each field of this object that two drivers give. */
    const bigip_key *key = bigip_observation_key(observation);
    VALUE differences = rb_hash_new();
    for (size_t i = 0; i < bigip_view_difference_count(view); ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL || !same_key(difference->key, key)) {
            continue;
        }
        VALUE name = str(difference->field);
        VALUE others = rb_hash_aref(differences, name);
        if (NIL_P(others)) {
            others = rb_ary_new();
            rb_hash_aset(differences, name, others);
        }
        rb_ary_push(others, rb_obj_freeze(rb_assoc_new(str(difference->source), field_value(difference->other))));
    }
    rb_hash_foreach(differences, freeze_value, Qnil);
    VALUE parts = rb_hash_new();
    for (size_t i = 0; i < bigip_observation_part_count(observation); ++i) {
        rb_hash_aset(parts, str(bigip_observation_part_name(observation, i)),
                     observation_value(bigip_observation_part_at(observation, i), view, owner));
    }
    int32_t presence = bigip_observation_presence(observation);
    uint64_t revision = 0;
    VALUE arguments[] = {
        key_value(key, false, owner),
        str(source),
        ID2SYM(rb_intern(presence > 0 ? "present" : presence == 0 ? "absent" : "unknown")),
        bigip_observation_revision(observation, &revision) ? ULL2NUM(revision) : Qnil,
        rb_obj_freeze(fields),
        rb_obj_freeze(parts),
        rb_obj_freeze(sources),
        rb_obj_freeze(differences),
    };
    return rb_funcallv(cObservation, id_new, 8, arguments);
}

/* Each difference of the view: [key, field, kept source, kept Field or nil, source, Field]. */
static VALUE
view_differences(const bigip_view *view, VALUE owner)
{
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_view_difference_count(view); ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL) {
            continue;
        }
        VALUE entry = rb_ary_new_from_args(6, key_value(difference->key, false, owner), str(difference->field),
                                           str(difference->kept_source),
                                           difference->kept == NULL ? Qnil : field_value(difference->kept),
                                           str(difference->source), field_value(difference->other));
        rb_ary_push(list, rb_obj_freeze(entry));
    }
    return rb_obj_freeze(list);
}

/* device.native_load(kind, keys, follow, whole, limit_ms) => [authority, observations, differences] */
static VALUE
device_load(VALUE self, VALUE kind, VALUE keys, VALUE follow, VALUE whole, VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    bigip_load_options options;
    memset(&options, 0, sizeof options);
    options.kind = arena_optional_text(memory, kind, "the kind");
    keys = rb_Array(keys);
    const bigip_key **key_list = arena_alloc(memory, sizeof(bigip_key *) * (size_t) RARRAY_LEN(keys));
    for (long i = 0; i < RARRAY_LEN(keys); ++i) {
        key_list[i] = key_of(rb_ary_entry(keys, i));
    }
    options.keys = key_list;
    options.key_count = (size_t) RARRAY_LEN(keys);
    follow = rb_Array(follow);
    const char **paths = arena_alloc(memory, sizeof(char *) * (size_t) RARRAY_LEN(follow));
    for (long i = 0; i < RARRAY_LEN(follow); ++i) {
        paths[i] = arena_text(memory, rb_ary_entry(follow, i), "a link path");
    }
    options.follow = paths;
    options.follow_count = (size_t) RARRAY_LEN(follow);
    options.whole = RTEST(whole);

    wait_call call = {.op = OP_LOAD, .a = device->pointer, .b = &options, .limit = limit_ms(timeout)};
    bigip_view *view = wait_for(&call, device->adaptor);
    RB_GC_GUARD(keys);
    RB_GC_GUARD(holder);
    VALUE owner = wrap(cViewHandle, &view_type, view, Qnil, Qnil);
    VALUE observations = rb_ary_new();
    for (size_t i = 0; i < bigip_view_count(view); ++i) {
        rb_ary_push(observations, observation_value(bigip_view_at(view, i), view, owner));
    }
    return rb_ary_new_from_args(4, str(bigip_view_authority(view)), rb_obj_freeze(observations),
                                view_differences(view, owner), owner);
}

/* ---------------------------------------------------------------- ownership */

/* The keys of a call, which the arena keeps. */
static const bigip_key *const *
arena_keys(arena *memory, VALUE keys, size_t *count)
{
    const bigip_key **list = arena_alloc(memory, sizeof(bigip_key *) * (size_t) RARRAY_LEN(keys));
    for (long i = 0; i < RARRAY_LEN(keys); ++i) {
        list[i] = key_of(rb_ary_entry(keys, i));
    }
    *count = (size_t) RARRAY_LEN(keys);
    return list;
}

struct claims_conversion {
    bigip_claims *claims;
    const bigip_device *device;
    VALUE adaptor;
};

/* A Claim, or nil. Its Key is a copy, so it stays valid after the claims are freed. */
static VALUE
claim_value(const bigip_claim *claim, const bigip_device *device, VALUE adaptor)
{
    if (claim == NULL) {
        return Qnil;
    }
    const bigip_key *lent = bigip_claim_key(claim);
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (bigip_device_key(device, bigip_key_kind(lent), bigip_key_name(lent), &key, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, adaptor, Qnil);
    }
    VALUE key_object = key_value(key, true, Qnil);
    VALUE managed = rb_ary_new();
    for (size_t i = 0; i < bigip_claim_managed_count(claim); ++i) {
        rb_ary_push(managed, str(bigip_claim_managed_at(claim, i)));
    }
    uint64_t revision = 0;
    VALUE arguments[] = {
        str(bigip_claim_authority(claim)),
        key_object,
        str(bigip_claim_owner(claim)),
        rb_obj_freeze(managed),
        bigip_claim_revision(claim, &revision) ? ULL2NUM(revision) : Qnil,
        str(bigip_claim_digest(claim)),
        str(bigip_claim_actor(claim)),
        str(bigip_claim_approval(claim)),
        ULL2NUM(bigip_claim_at(claim)),
    };
    return rb_funcallv(cClaim, id_new, 9, arguments);
}

static VALUE
convert_claims(VALUE data)
{
    struct claims_conversion *self = (struct claims_conversion *) data;
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_claims_count(self->claims); ++i) {
        rb_ary_push(list, claim_value(bigip_claims_at(self->claims, i), self->device, self->adaptor));
    }
    return rb_obj_freeze(list);
}

static VALUE
free_claims(VALUE data)
{
    bigip_claims_free(((struct claims_conversion *) data)->claims);
    return Qnil;
}

/* An Array with a Claim, or nil, for each key. Frees the claims. */
static VALUE
claims_value(bigip_claims *claims, const bigip_device *device, VALUE adaptor)
{
    struct claims_conversion data = {claims, device, adaptor};
    return rb_ensure(convert_claims, (VALUE) &data, free_claims, (VALUE) &data);
}

/* device.native_adopt(keys, owner, managed, actor, approval, view handle or nil, limit_ms) => [Claim] */
static VALUE
device_adopt(VALUE self, VALUE keys, VALUE owner, VALUE managed, VALUE actor, VALUE approval, VALUE view,
             VALUE timeout)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    keys = rb_Array(keys);
    managed = rb_Array(managed);
    adopt_input input;
    memset(&input, 0, sizeof input);
    input.keys = arena_keys(memory, keys, &input.key_count);
    input.adoption.owner = arena_text(memory, owner, "the owner");
    const char **fields = arena_alloc(memory, sizeof(char *) * (size_t) RARRAY_LEN(managed));
    for (long i = 0; i < RARRAY_LEN(managed); ++i) {
        fields[i] = arena_text(memory, rb_ary_entry(managed, i), "a managed field");
    }
    input.adoption.managed = fields;
    input.adoption.managed_count = (size_t) RARRAY_LEN(managed);
    input.adoption.actor = arena_text(memory, actor, "the actor");
    input.adoption.approval = arena_text(memory, approval, "the approval");
    if (!NIL_P(view)) {
        input.adoption.expected = unwrap(view, &view_type, "BigIP::View::Handle")->pointer;
    }

    wait_call call = {.op = OP_ADOPT, .a = device->pointer, .b = &input, .limit = limit_ms(timeout)};
    bigip_claims *claims = wait_for(&call, device->adaptor);
    RB_GC_GUARD(keys);
    RB_GC_GUARD(managed);
    RB_GC_GUARD(view);
    RB_GC_GUARD(holder);
    return claims_value(claims, device->pointer, device->adaptor);
}

/* device.native_claims(keys) => [Claim or nil]. Reads the journal only. */
static VALUE
device_claims(VALUE self, VALUE keys)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    keys = rb_Array(keys);
    size_t count = 0;
    const bigip_key *const *list = arena_keys(memory, keys, &count);
    bigip_claims *claims = NULL;
    bigip_error *error = NULL;
    if (bigip_device_claims(device->pointer, list, count, &claims, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(keys);
    RB_GC_GUARD(holder);
    return claims_value(claims, device->pointer, device->adaptor);
}

/* device.native_relinquish(keys, owner, actor, approval) => [Claim]. Reads and writes the journal only. */
static VALUE
device_relinquish(VALUE self, VALUE keys, VALUE owner, VALUE actor, VALUE approval)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    keys = rb_Array(keys);
    size_t count = 0;
    const bigip_key *const *list = arena_keys(memory, keys, &count);
    bigip_adoption adoption;
    memset(&adoption, 0, sizeof adoption);
    adoption.owner = arena_text(memory, owner, "the owner");
    adoption.actor = arena_text(memory, actor, "the actor");
    adoption.approval = arena_text(memory, approval, "the approval");
    bigip_claims *claims = NULL;
    bigip_error *error = NULL;
    if (bigip_device_relinquish(device->pointer, list, count, &adoption, &claims, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(keys);
    RB_GC_GUARD(holder);
    return claims_value(claims, device->pointer, device->adaptor);
}

static VALUE
transaction_value(bigip_transaction *transaction, VALUE adaptor)
{
    VALUE object = wrap(cTransaction, &transaction_type, transaction, adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@request_id"), str(bigip_transaction_request_id(transaction)));
    return rb_obj_freeze(object);
}

static VALUE
device_transaction(VALUE self, VALUE request_id)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *id = arena_optional_text(memory, request_id, "the request ID");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    if (bigip_device_transaction(device->pointer, id, &transaction, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return transaction_value(transaction, device->adaptor);
}

static VALUE
device_restore(VALUE self, VALUE stored)
{
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, stored, "the stored preview");
    bigip_transaction *transaction = NULL;
    bigip_error *error = NULL;
    if (bigip_device_restore(device->pointer, text, &transaction, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, device->adaptor, Qnil);
    }
    RB_GC_GUARD(holder);
    return transaction_value(transaction, device->adaptor);
}

/* ---------------------------------------------------------------- Transaction */

static void
edited(bigip_result result, bigip_error *error, VALUE adaptor)
{
    if (result != BIGIP_SUCCEEDED) {
        raise_error(error, adaptor, Qnil);
    }
}

static VALUE
transaction_set(VALUE self, VALUE key, VALUE path, VALUE value)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    bigip_data data;
    arena_data(memory, value, &data);
    bigip_error *error = NULL;
    edited(bigip_transaction_set(tx->pointer, key_of(key), names, count, &data, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_clear(VALUE self, VALUE key, VALUE path)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    bigip_error *error = NULL;
    edited(bigip_transaction_clear(tx->pointer, key_of(key), names, count, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_pending(VALUE self, VALUE key, VALUE path, VALUE source)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    const char *text = arena_text(memory, source, "the source");
    bigip_error *error = NULL;
    edited(bigip_transaction_pending(tx->pointer, key_of(key), names, count, text, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static bigip_field_value *
field_values(arena *memory, VALUE fields, size_t *count)
{
    Check_Type(fields, T_HASH);
    VALUE pairs = rb_funcall(fields, rb_intern("to_a"), 0);
    long length = RARRAY_LEN(pairs);
    bigip_field_value *values = arena_alloc(memory, sizeof(bigip_field_value) * (size_t) length);
    for (long i = 0; i < length; ++i) {
        VALUE pair = rb_ary_entry(pairs, i);
        VALUE value = rb_ary_entry(pair, 1);
        values[i].name = arena_text(memory, rb_ary_entry(pair, 0), "the name of a field");
        if (rb_obj_is_kind_of(value, cPending)) {
            values[i].pending = arena_text(memory, rb_funcall(value, rb_intern("source"), 0), "the source");
        } else {
            arena_data(memory, value, &values[i].value);
        }
    }
    RB_GC_GUARD(pairs);
    *count = (size_t) length;
    return values;
}

static VALUE
transaction_add(VALUE self, VALUE key, VALUE fields)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    bigip_field_value *values = field_values(memory, fields, &count);
    bigip_error *error = NULL;
    edited(bigip_transaction_add(tx->pointer, key_of(key), values, count, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_delete(VALUE self, VALUE key)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    edited(bigip_transaction_delete(tx->pointer, key_of(key), &error), error, tx->adaptor);
    return self;
}

static VALUE
transaction_activation(VALUE self, VALUE key, VALUE mode)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, mode, "the mode");
    bigip_error *error = NULL;
    edited(bigip_transaction_activation(tx->pointer, key_of(key), text, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_converge(VALUE self, VALUE key, VALUE desired, VALUE managed)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0, managed_count = 0;
    bigip_field_value *values = field_values(memory, desired, &count);
    const char **names = NULL;
    if (!NIL_P(managed)) {
        managed = rb_Array(managed);
        managed_count = (size_t) RARRAY_LEN(managed);
        names = arena_alloc(memory, sizeof(char *) * managed_count);
        for (size_t i = 0; i < managed_count; ++i) {
            names[i] = arena_text(memory, rb_ary_entry(managed, (long) i), "a managed field");
        }
    }
    bigip_error *error = NULL;
    edited(bigip_transaction_converge(tx->pointer, key_of(key), values, count, names, managed_count, &error), error,
           tx->adaptor);
    RB_GC_GUARD(managed);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_secret(VALUE self, VALUE key, VALUE path, VALUE token)
{
    handle *tx = TRANSACTION(self);
    if (!rb_obj_is_kind_of(token, cSecretToken)) {
        rb_raise(rb_eTypeError, "a secret field takes a BigIP::SecretToken, not %s", rb_obj_classname(token));
    }
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    bigip_secret_token place = {
        arena_text(memory, rb_funcall(token, rb_intern("secret"), 0), "the secret"),
        arena_optional_text(memory, rb_funcall(token, rb_intern("source"), 0), "the source"),
        arena_optional_text(memory, rb_funcall(token, rb_intern("version"), 0), "the version"),
    };
    bigip_error *error = NULL;
    edited(bigip_transaction_secret(tx->pointer, key_of(key), names, count, &place, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_stored(VALUE self)
{
    handle *tx = TRANSACTION(self);
    char *stored = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_stored(tx->pointer, &stored, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    VALUE text = rb_utf8_str_new_cstr(stored);
    bigip_text_free(stored);
    return text;
}

static VALUE
transaction_load(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_TX_LOAD, .subject = tx->pointer, .limit = limit_ms(timeout)};
    wait_for(&call, tx->adaptor);
    return self;
}

static VALUE
transaction_preview(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_preview *preview = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_preview(tx->pointer, &preview, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    struct preview_conversion data = {preview, tx->adaptor};
    VALUE value = rb_ensure(convert_preview, (VALUE) &data, free_preview, (VALUE) &data);
    return value;
}

static VALUE
transaction_check(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_errors *errors = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_check(tx->pointer, &errors, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_errors_count(errors); ++i) {
        rb_ary_push(list, error_value(bigip_errors_at(errors, i), tx->adaptor));
    }
    bigip_errors_free(errors);
    return rb_obj_freeze(list);
}

static VALUE
transaction_qualify(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_QUALIFY, .subject = tx->pointer, .limit = limit_ms(timeout)};
    bigip_preview *preview = wait_for(&call, tx->adaptor);
    struct preview_conversion data = {preview, tx->adaptor};
    return rb_ensure(convert_preview, (VALUE) &data, free_preview, (VALUE) &data);
}

static VALUE
transaction_submit(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_SUBMIT, .subject = tx->pointer, .limit = limit_ms(timeout)};
    return run_value(wait_for(&call, tx->adaptor), tx->adaptor);
}

static VALUE
transaction_commit(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_COMMIT, .subject = tx->pointer, .limit = limit_ms(timeout)};
    return outcome_value(wait_for(&call, tx->adaptor), tx->adaptor);
}

static VALUE
transaction_prepare(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_PREPARE, .subject = tx->pointer, .limit = limit_ms(timeout)};
    bigip_prepared *prepared = wait_for(&call, tx->adaptor);
    RB_GC_GUARD(self);
    return rb_obj_freeze(wrap(cPrepared, &prepared_type, prepared, tx->adaptor, Qnil));
}

/* transaction.native_set_owner(owner) */
static VALUE
transaction_set_owner(VALUE self, VALUE owner)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, owner, "the owner");
    bigip_error *error = NULL;
    edited(bigip_transaction_set_owner(tx->pointer, text, &error), error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

/* transaction.native_set_hold_limit(seconds): seconds is an Integer that is not negative. */
static VALUE
transaction_set_hold_limit(VALUE self, VALUE seconds)
{
    handle *tx = TRANSACTION(self);
    const uint64_t limit = NUM2ULL(seconds);
    bigip_error *error = NULL;
    edited(bigip_transaction_set_hold_limit(tx->pointer, limit, &error), error, tx->adaptor);
    return self;
}

static VALUE
transaction_accept_irreversible(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    if (bigip_transaction_accept_irreversible(tx->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    return self;
}

static VALUE
transaction_accept_ordered(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    if (bigip_transaction_accept_ordered(tx->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    return self;
}

static VALUE
transaction_forbid_irreversible(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    if (bigip_transaction_forbid_irreversible(tx->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    return self;
}

static VALUE
transaction_run(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_run *run = NULL;
    if (!bigip_transaction_run(tx->pointer, &run) || run == NULL) {
        return Qnil;
    }
    return run_value(run, tx->adaptor);
}

/* ---------------------------------------------------------------- Prepared */

static VALUE
prepared_run(VALUE self)
{
    handle *prepared = PREPARED(self);
    bigip_run *run = NULL;
    if (!bigip_prepared_run(prepared->pointer, &run) || run == NULL) {
        rb_raise(rb_eRuntimeError, "the prepared transaction has no run");
    }
    return run_value(run, prepared->adaptor);
}

static VALUE
prepared_preview(VALUE self)
{
    handle *prepared = PREPARED(self);
    bigip_preview *preview = NULL;
    if (!bigip_prepared_preview(prepared->pointer, &preview) || preview == NULL) {
        rb_raise(rb_eRuntimeError, "the prepared transaction has no preview");
    }
    struct preview_conversion data = {preview, prepared->adaptor};
    return rb_ensure(convert_preview, (VALUE) &data, free_preview, (VALUE) &data);
}

/* The library takes the prepared transaction before the wait, so an interrupt ends only the
 * wait: the run continues, and Run#outcome gives its outcome. */
static VALUE
prepared_commit(VALUE self, VALUE timeout)
{
    handle *prepared = PREPARED(self);
    wait_call call = {.op = OP_PREPARED_COMMIT, .subject = prepared->pointer, .limit = limit_ms(timeout)};
    bigip_outcome *outcome = wait_for(&call, prepared->adaptor);
    RB_GC_GUARD(self);
    return outcome_value(outcome, prepared->adaptor);
}

static VALUE
prepared_stop(VALUE self)
{
    handle *prepared = PREPARED(self);
    wait_call call = {.op = OP_PREPARED_STOP, .subject = prepared->pointer};
    bigip_run_status *status = wait_for(&call, prepared->adaptor);
    RB_GC_GUARD(self);
    VALUE value = status_value(status);
    bigip_run_status_free(status);
    return value;
}

/* ---------------------------------------------------------------- Run and Outcome */

static VALUE
run_status(VALUE self)
{
    handle *run = RUN(self);
    wait_call call = {.op = OP_RUN_STATUS, .a = run->pointer};
    bigip_run_status *status = wait_for(&call, run->adaptor);
    VALUE value = status_value(status);
    bigip_run_status_free(status);
    return value;
}

static VALUE
run_outcome(VALUE self, VALUE timeout)
{
    handle *run = RUN(self);
    wait_call call = {.op = OP_RUN_OUTCOME, .a = run->pointer, .limit = limit_ms(timeout)};
    return outcome_value(wait_for(&call, run->adaptor), run->adaptor);
}

static VALUE
run_stop(VALUE self)
{
    handle *run = RUN(self);
    wait_call call = {.op = OP_RUN_STOP, .a = run->pointer};
    bigip_run_status *status = wait_for(&call, run->adaptor);
    VALUE value = status_value(status);
    bigip_run_status_free(status);
    return value;
}

static VALUE
outcome_run(VALUE self)
{
    handle *outcome = OUTCOME(self);
    bigip_run *run = NULL;
    if (!bigip_outcome_run(outcome->pointer, &run) || run == NULL) {
        return Qnil;
    }
    return run_value(run, outcome->adaptor);
}

static VALUE
outcome_accept_irreversible(VALUE self)
{
    bigip_outcome_accept_irreversible(OUTCOME(self)->pointer);
    return self;
}

static VALUE
outcome_accept_ordered(VALUE self)
{
    bigip_outcome_accept_ordered(OUTCOME(self)->pointer);
    return self;
}

static VALUE
outcome_forbid_irreversible(VALUE self)
{
    bigip_outcome_forbid_irreversible(OUTCOME(self)->pointer);
    return self;
}

static VALUE
outcome_revert(VALUE self, VALUE timeout)
{
    handle *outcome = OUTCOME(self);
    wait_call call = {.op = OP_REVERT, .a = outcome->pointer, .limit = limit_ms(timeout)};
    return outcome_value(wait_for(&call, outcome->adaptor), outcome->adaptor);
}

/* ---------------------------------------------------------------- FixtureDevice */

static VALUE
fixture_with_pool(VALUE klass, VALUE pool, VALUE members)
{
    (void) klass;
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *name = arena_text(memory, pool, "the pool");
    members = rb_funcall(members, rb_intern("to_a"), 0);
    long count = RARRAY_LEN(members);
    bigip_fixture_member *list = arena_alloc(memory, sizeof(bigip_fixture_member) * (size_t) count);
    for (long i = 0; i < count; ++i) {
        VALUE member = rb_Array(rb_ary_entry(members, i));
        list[i].name = arena_text(memory, rb_ary_entry(member, 0), "the name of a member");
        list[i].ratio = NUM2LL(rb_ary_entry(member, 1));
    }
    bigip_fixture_device *device = NULL;
    bigip_error *error = NULL;
    if (bigip_fixture_device_pool(name, list, (size_t) count, &device, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    RB_GC_GUARD(members);
    RB_GC_GUARD(holder);
    return wrap(cFixtureDevice, &fixture_type, device, Qnil, Qnil);
}

static VALUE
fixture_verified(VALUE self)
{
    return wrap(cFixtureDevice, &fixture_type, bigip_fixture_device_verified(FIXTURE(self)->pointer), Qnil, Qnil);
}

static VALUE
fixture_add_monitor(VALUE self, VALUE name, VALUE interval)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool added = bigip_fixture_device_add_monitor(FIXTURE(self)->pointer, arena_text(memory, name, "the monitor"),
                                                  NUM2LL(interval));
    RB_GC_GUARD(holder);
    if (!added) {
        rb_raise(rb_eArgError, "the fixture did not add the monitor");
    }
    return self;
}

static VALUE
fixture_ratio(VALUE self, VALUE pool, VALUE member)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    int64_t ratio = 0;
    bool found = bigip_fixture_device_ratio(FIXTURE(self)->pointer, arena_text(memory, pool, "the pool"),
                                            arena_text(memory, member, "the member"), &ratio);
    RB_GC_GUARD(holder);
    return found ? LL2NUM(ratio) : Qnil;
}

/* Adds an access profile with a policy of two items. See bigip_fixture_device_add_portal. */
static VALUE
fixture_add_portal(VALUE self, VALUE profile)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool added = bigip_fixture_device_add_portal(FIXTURE(self)->pointer, arena_text(memory, profile, "the profile"));
    RB_GC_GUARD(holder);
    if (!added) {
        rb_raise(rb_eArgError, "the fixture did not add the portal");
    }
    return self;
}

/* Adds a virtual server that uses the profile, so traffic uses it. */
static VALUE
fixture_serve(VALUE self, VALUE virtual_server, VALUE profile)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool served = bigip_fixture_device_serve(FIXTURE(self)->pointer,
                                             arena_text(memory, virtual_server, "the virtual server"),
                                             arena_text(memory, profile, "the profile"));
    RB_GC_GUARD(holder);
    if (!served) {
        rb_raise(rb_eArgError, "the fixture did not add the virtual server");
    }
    return self;
}

/* The number of profiles of a virtual server. */
static VALUE
fixture_virtual_profiles(VALUE self, VALUE virtual_server)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = bigip_fixture_device_virtual_profiles(FIXTURE(self)->pointer,
                                                         arena_text(memory, virtual_server, "the virtual server"));
    RB_GC_GUARD(holder);
    return SIZET2NUM(count);
}

static VALUE
fixture_locks(VALUE self)
{
    return SIZET2NUM(bigip_fixture_device_locks(FIXTURE(self)->pointer));
}

static VALUE
fixture_has_password(VALUE self, VALUE monitor)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bool found = bigip_fixture_device_has_password(FIXTURE(self)->pointer, arena_text(memory, monitor, "the monitor"));
    RB_GC_GUARD(holder);
    return found ? Qtrue : Qfalse;
}

static VALUE
fixture_commits(VALUE self)
{
    return UINT2NUM(bigip_fixture_device_commits(FIXTURE(self)->pointer));
}

static VALUE
fixture_writes(VALUE self)
{
    return ULL2NUM(bigip_fixture_device_writes(FIXTURE(self)->pointer));
}

/* Answers a RestRequest that a driver got in this call of the driver. */
static VALUE
fixture_answer(VALUE self, VALUE request)
{
    handle *device = FIXTURE(self);
    VALUE holder = rb_obj_is_kind_of(request, cRestRequest) ? rb_ivar_get(request, id_exchange) : Qnil;
    if (NIL_P(holder) || !rb_typeddata_is_kind_of(holder, &exchange_type)) {
        rb_raise(rb_eArgError, "the request is not from the library");
    }
    exchange *place = RTYPEDDATA_DATA(holder);
    if (place->request == NULL || place->answered) {
        rb_raise(rb_eArgError, "the call of the driver for this request ended, or has an answer");
    }
    place->answered = bigip_fixture_device_answer(device->pointer, place->request, place->answer);
    return place->answered ? Qtrue : Qfalse;
}

/* ---------------------------------------------------------------- the interface of the generated classes */

/* The JSON text of the interface of one module of the catalogue, with the names of Ruby.
 * lib/bigip/model/kinds.rb builds the generated classes from it. */
static VALUE
front_interface_module(VALUE self, VALUE module)
{
    (void) self;
    char *json = NULL;
    bigip_error *error = NULL;
    if (bigip_interface_module("ruby", StringValueCStr(module), &json, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    VALUE text = rb_utf8_str_new_cstr(json);
    bigip_text_free(json);
    RB_GC_GUARD(module);
    return text;
}

/* The fields of the error of one record of the library, or nil if the text is not a record. */
static VALUE
front_error_fields(VALUE self, VALUE record)
{
    (void) self;
    bigip_error *error = bigip_error_from_record(StringValueCStr(record));
    RB_GC_GUARD(record);
    if (error == NULL) {
        return Qnil;
    }
    VALUE fields = error_fields(error);
    bigip_error_free(error);
    return fields;
}

/* ---------------------------------------------------------------- Init */

static VALUE
klass(const char *path)
{
    return rb_path2class(path);
}

void
bigip_front_init(void)
{
    id_new = rb_intern("new");
    id_call = rb_intern("call");
    id_drive_answer = rb_intern("driver_answer");
    id_resolve = rb_intern("resolve_secret");
    id_error = rb_intern("error");
    id_raise_error = rb_intern("raise_error");
    id_exchange = rb_intern("bigip_exchange"); /* no @: Ruby code cannot see it */
    eUncaughtThrow = rb_path2class("UncaughtThrowError");

    mFront = klass("BigIP::Front");
    cAdaptor = klass("BigIP::Adaptor");
    cDevice = klass("BigIP::Device");
    cKey = klass("BigIP::Key");
    cView = klass("BigIP::View");
    cObservation = klass("BigIP::Observation");
    cField = klass("BigIP::Field");
    cTransaction = klass("BigIP::Transaction");
    cPreview = klass("BigIP::Preview");
    cChange = klass("BigIP::Change");
    cPrepared = klass("BigIP::Prepared");
    cRun = klass("BigIP::Run");
    cRunStatus = klass("BigIP::RunStatus");
    cOutcome = klass("BigIP::Outcome");
    cFixtureDevice = klass("BigIP::FixtureDevice");
    cRestRequest = klass("BigIP::RestRequest");
    cPending = klass("BigIP::Pending");
    cSecretToken = klass("BigIP::SecretToken");
    cClaim = klass("BigIP::Claim");
    cExchange = rb_define_class_under(mFront, "Exchange", rb_cObject);
    rb_undef_alloc_func(cExchange);
    cViewHandle = rb_define_class_under(cView, "Handle", rb_cObject);
    rb_undef_alloc_func(cViewHandle);
    rb_funcall(cView, rb_intern("private_constant"), 1, ID2SYM(rb_intern("Handle")));

    /* Ruby calls the mark function only for a data pointer that is not NULL. */
    registry_root = TypedData_Wrap_Struct(0, &registry_type, &registry);
    rb_gc_register_address(&registry_root);
    rb_gc_register_address(&dispatcher_thread);

    VALUE handles[] = {cAdaptor, cDevice, cKey, cTransaction, cPrepared, cRun, cOutcome, cFixtureDevice};
    for (size_t i = 0; i < sizeof handles / sizeof handles[0]; ++i) {
        rb_undef_alloc_func(handles[i]);
    }

    rb_define_private_method(rb_singleton_class(cAdaptor), "native_open", adaptor_open, 2);
    rb_define_private_method(cAdaptor, "native_device", adaptor_device, 1);
    rb_define_private_method(cAdaptor, "native_run", adaptor_run, 1);
    rb_define_private_method(cAdaptor, "native_recover", adaptor_recover, 0);

    rb_define_private_method(cDevice, "native_key", device_key, 2);
    rb_define_private_method(cDevice, "native_load", device_load, 5);
    rb_define_private_method(cDevice, "native_transaction", device_transaction, 1);
    rb_define_private_method(cDevice, "native_restore", device_restore, 1);
    rb_define_private_method(cDevice, "native_adopt", device_adopt, 7);
    rb_define_private_method(cDevice, "native_claims", device_claims, 1);
    rb_define_private_method(cDevice, "native_relinquish", device_relinquish, 4);

    rb_define_private_method(cTransaction, "native_set", transaction_set, 3);
    rb_define_private_method(cTransaction, "native_clear", transaction_clear, 2);
    rb_define_private_method(cTransaction, "native_pending", transaction_pending, 3);
    rb_define_private_method(cTransaction, "native_add", transaction_add, 2);
    rb_define_private_method(cTransaction, "native_delete", transaction_delete, 1);
    rb_define_private_method(cTransaction, "native_activation", transaction_activation, 2);
    rb_define_private_method(cTransaction, "native_converge", transaction_converge, 3);
    rb_define_private_method(cTransaction, "native_secret", transaction_secret, 3);
    rb_define_private_method(cTransaction, "native_stored", transaction_stored, 0);
    rb_define_private_method(cTransaction, "native_load", transaction_load, 1);
    rb_define_private_method(cTransaction, "native_preview", transaction_preview, 0);
    rb_define_private_method(cTransaction, "native_check", transaction_check, 0);
    rb_define_private_method(cTransaction, "native_qualify", transaction_qualify, 1);
    rb_define_private_method(cTransaction, "native_submit", transaction_submit, 1);
    rb_define_private_method(cTransaction, "native_commit", transaction_commit, 1);
    rb_define_private_method(cTransaction, "native_prepare", transaction_prepare, 1);
    rb_define_private_method(cTransaction, "native_set_hold_limit", transaction_set_hold_limit, 1);
    rb_define_private_method(cTransaction, "native_set_owner", transaction_set_owner, 1);
    rb_define_private_method(cTransaction, "native_accept_irreversible", transaction_accept_irreversible, 0);
    rb_define_private_method(cTransaction, "native_accept_ordered", transaction_accept_ordered, 0);
    rb_define_private_method(cTransaction, "native_forbid_irreversible", transaction_forbid_irreversible, 0);
    rb_define_private_method(cTransaction, "native_run", transaction_run, 0);

    rb_define_private_method(cPrepared, "native_run", prepared_run, 0);
    rb_define_private_method(cPrepared, "native_preview", prepared_preview, 0);
    rb_define_private_method(cPrepared, "native_commit", prepared_commit, 1);
    rb_define_private_method(cPrepared, "native_stop", prepared_stop, 0);

    rb_define_private_method(cRun, "native_status", run_status, 0);
    rb_define_private_method(cRun, "native_outcome", run_outcome, 1);
    rb_define_private_method(cRun, "native_stop", run_stop, 0);
    rb_define_private_method(cOutcome, "native_run", outcome_run, 0);
    rb_define_private_method(cOutcome, "native_accept_irreversible", outcome_accept_irreversible, 0);
    rb_define_private_method(cOutcome, "native_accept_ordered", outcome_accept_ordered, 0);
    rb_define_private_method(cOutcome, "native_forbid_irreversible", outcome_forbid_irreversible, 0);
    rb_define_private_method(cOutcome, "native_revert", outcome_revert, 1);

    rb_define_private_method(rb_singleton_class(cFixtureDevice), "native_with_pool", fixture_with_pool, 2);
    rb_define_private_method(cFixtureDevice, "native_verified", fixture_verified, 0);
    rb_define_private_method(cFixtureDevice, "native_add_monitor", fixture_add_monitor, 2);
    rb_define_private_method(cFixtureDevice, "native_ratio", fixture_ratio, 2);
    rb_define_private_method(cFixtureDevice, "native_add_portal", fixture_add_portal, 1);
    rb_define_private_method(cFixtureDevice, "native_serve", fixture_serve, 2);
    rb_define_private_method(cFixtureDevice, "native_virtual_profiles", fixture_virtual_profiles, 1);
    rb_define_private_method(cFixtureDevice, "native_locks", fixture_locks, 0);
    rb_define_private_method(cFixtureDevice, "native_has_password", fixture_has_password, 1);
    rb_define_private_method(cFixtureDevice, "native_commits", fixture_commits, 0);
    rb_define_private_method(cFixtureDevice, "native_writes", fixture_writes, 0);
    rb_define_private_method(cFixtureDevice, "native_answer", fixture_answer, 1);

    rb_define_singleton_method(mFront, "interface_module", front_interface_module, 1);
    rb_define_singleton_method(mFront, "native_error_fields", front_error_fields, 1);
}

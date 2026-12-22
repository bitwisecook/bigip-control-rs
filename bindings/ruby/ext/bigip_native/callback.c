/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The registry of callbacks, the calls of an exchange, a resolver and a credentials function,
 * and the dispatcher: the Ruby thread that starts a thread for each.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- the registry of callbacks */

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

void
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

VALUE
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

callback *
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
void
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

/* Set only while this thread waits without the GVL. */
_Thread_local call_context *current_call;

enum { JOB_DRIVER, JOB_RESOLVER, JOB_CREDENTIALS };

typedef struct job {
    int kind;
    callback *entry;
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    const bigip_secret_lookup *lookup;
    const char *authority, *account; /* of a credentials function */
    bigip_secret_answer *secret_answer;
    call_context *context; /* NULL on the dispatcher */
    uint64_t wait;         /* on the dispatcher: the wait that gets an exception, or 0 */
    VALUE error;           /* on the dispatcher: the exception of the job, or Qnil */
    VALUE body, secret;    /* copies that this module overwrites */
    VALUE keep;            /* an Array on the stack of the Ruby thread that runs the job: the GC
                            * does not see the stack of a thread of the library */
    struct exchange *exchange;
    bool ok;
    bool none;             /* a resolver or a credentials function gave nil */
    int state;             /* on the dispatcher: a jump to continue after the job */
    int done;
    struct job *next;
} job;


const rb_data_type_t exchange_type = {.wrap_struct_name = "BigIP::AdaptorNative::Exchange",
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
    VALUE answer = rb_funcall(mAdaptorNative, id_drive_answer, 1, found);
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
    VALUE found = rb_funcallv(mAdaptorNative, id_resolve, 7, arguments);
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

static VALUE
credentials_body(VALUE data)
{
    job *self = (job *) data;
    VALUE found = rb_funcall(mAdaptorNative, id_credentials, 3, self->entry->target,
                             rb_utf8_str_new_cstr(self->authority), rb_utf8_str_new_cstr(self->account));
    if (NIL_P(found)) {
        self->none = true;
        return Qtrue;
    }
    StringValue(found);
    rb_ary_push(self->keep, found);
    self->secret = found;
    if (!bigip_secret_answer_set(self->secret_answer, RSTRING_PTR(found), (size_t) RSTRING_LEN(found))) {
        rb_raise(rb_eArgError, "the library refused the password");
    }
    return Qtrue;
}

static VALUE
credentials_call(VALUE data)
{
    return rb_ensure(credentials_body, data, resolver_cleanup, data);
}

static VALUE (*const job_functions[])(VALUE) = {driver_call, resolver_call, credentials_call};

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
    self->none = false;
    rb_protect(job_functions[self->kind], (VALUE) self, &state);
    RB_GC_GUARD(keep);
    self->ok = state == 0 && !(self->kind == JOB_CREDENTIALS && self->none);
    if (state != 0) {
        VALUE error = rb_errinfo();
        const bool object = RB_TYPE_P(error, T_OBJECT) && RTEST(rb_obj_is_kind_of(error, rb_eException));
        if (self->kind == JOB_CREDENTIALS && object && RTEST(rb_obj_is_kind_of(error, rb_eStandardError))) {
            /* Its text can contain the password, so it is not the cause. */
            rb_set_errinfo(Qnil);
        } else if (self->context != NULL) {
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
void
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

void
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

/* ------------------------------------------------ the dispatcher: Ruby threads for callbacks */

/* The dispatcher starts one Ruby thread for each job. Thus a callback that waits, or that uses the
 * library again, does not stop the other callbacks. */

static pthread_mutex_t queue_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t queue_ready = PTHREAD_COND_INITIALIZER;
static pthread_cond_t job_done = PTHREAD_COND_INITIALIZER;
static job *queue_head, *queue_tail;
static int dispatcher_open, dispatcher_wake;
static size_t unserved; /* the jobs of the queue that have no thread */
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
    ++unserved;
    pthread_cond_signal(&queue_ready);
    while (!self->done) {
        pthread_cond_wait(&job_done, &queue_lock);
    }
    pthread_mutex_unlock(&queue_lock);
    return self->ok;
}

/* Waits for a job without a thread. NULL after a wake for an interrupt. */
static void *
await_job(void *found)
{
    pthread_mutex_lock(&queue_lock);
    while (unserved == 0 && !dispatcher_wake) {
        pthread_cond_wait(&queue_ready, &queue_lock);
    }
    if (unserved != 0) {
        --unserved;
    } else {
        found = NULL;
    }
    dispatcher_wake = 0;
    pthread_mutex_unlock(&queue_lock);
    return found;
}

static job *
take_job(void)
{
    pthread_mutex_lock(&queue_lock);
    job *next = queue_head;
    if (next != NULL) {
        queue_head = next->next;
        if (queue_head == NULL) {
            queue_tail = NULL;
        }
    }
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
job_thread(void *unused)
{
    (void) unused;
    job *self = take_job();
    if (self == NULL) {
        return Qnil; /* the dispatcher closed */
    }
    self->context = NULL;
    self->state = 0;
    job_run(self);
    volatile VALUE error = self->error;
    give_exception(self, error);
    RB_GC_GUARD(error);
    const int state = self->state;
    pthread_mutex_lock(&queue_lock);
    self->done = 1; /* the thread of the library can now free the job */
    pthread_cond_broadcast(&job_done);
    pthread_mutex_unlock(&queue_lock);
    if (state != 0) {
        rb_jump_tag(state);
    }
    return Qnil;
}

static VALUE
start_thread(VALUE (*body)(void *))
{
    VALUE thread = rb_thread_create(body, NULL);
    rb_funcall(thread, rb_intern("name="), 1, rb_str_new_cstr("bigip-callbacks"));
    rb_funcall(thread, rb_intern("report_on_exception="), 1, Qfalse);
    return thread;
}

static VALUE
dispatcher_loop(VALUE unused)
{
    (void) unused;
    for (;;) {
        if (rb_thread_call_without_gvl(await_job, &unserved, wake_dispatcher, NULL) == NULL) {
            rb_thread_check_ints();
        } else {
            start_thread(job_thread);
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
    unserved = 0;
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
void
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
        unserved = 0;
    }
    pthread_mutex_lock(&queue_lock);
    dispatcher_open = 1;
    dispatcher_wake = 0;
    dispatcher_pid = pid;
    pthread_mutex_unlock(&queue_lock);
    dispatcher_thread = start_thread(dispatcher_main);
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

bool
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

bool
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

bool
give_credentials(void *context, const char *authority, const char *account, bigip_secret_answer *answer)
{
    job self;
    memset(&self, 0, sizeof self);
    self.kind = JOB_CREDENTIALS;
    self.entry = context;
    self.authority = authority;
    self.account = account;
    self.secret_answer = answer;
    return run_job(&self);
}

/* With the GVL, one time, from the init. */
void
callbacks_init(void)
{
    /* Ruby calls the mark function only for a data pointer that is not NULL. */
    registry_root = TypedData_Wrap_Struct(0, &registry_type, &registry);
    rb_gc_register_address(&registry_root);
    rb_gc_register_address(&dispatcher_thread);
}

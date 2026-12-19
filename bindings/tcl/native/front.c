/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The front door for Tcl: one internal command, ::bigip::_front, over the C ABI in control.h.
 * The TclOO classes in adaptor/front.tcl are its only callers.
 *
 * Each handle of the C ABI is in a table of the interpreter, by name. A TclOO object holds the
 * name and frees it in its destructor. A handle that another handle needs, such as the device of a
 * transaction, has a count of references, so the order of the destructors has no effect. When the
 * interpreter is deleted, the table frees each handle that is left.
 *
 * A driver and a resolver of secrets are Tcl command prefixes, which run only on the thread of
 * their interpreter. Each wait uses a bigip_call: its limit is the -timeout of the wait. A thread of
 * this module makes the call of the library, and the library does the work on its own thread. The
 * thread of the interpreter waits: it runs each callback that the library gives to its queue, and
 * it cancels the call if the interpreter is cancelled (interp cancel). A callback that comes after
 * its wait runs at the next wait of the thread, or in the event loop. */

#define USE_TCL_STUBS
/* The mutexes and the conditions of Tcl 8.6 are empty macros without this. A Tcl without threads
 * cannot start a thread, and then a wait runs on the thread of the interpreter (see wait_for). */
#ifndef TCL_THREADS
#define TCL_THREADS 1
#endif
#include <tcl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "../../c/bigip/control.h"

#if TCL_MAJOR_VERSION < 9
typedef int Tcl_Size;
#endif

#define STATE_KEY "bigip::front"

typedef enum { ADAPTOR, DEVICE, TRANSACTION, RUN, PREPARED, OUTCOME, FIXTURE } Type;

static const char *const TYPE_NAMES[] = {"adaptor", "device", "transaction", "run", "prepared", "outcome", "fixture"};

typedef struct Handle {
    Type type;
    void *pointer;
    unsigned refs;
    /* The device of a transaction, which makes its keys. */
    struct Handle *parent;
} Handle;

/* The answer of the driver call in progress, for `fixture_answer`. */
typedef struct {
    bigip_rest_answer *answer;
    bool used;
    bool ok;
} Pending;

typedef struct {
    Tcl_HashTable handles;
    unsigned long next;
    Tcl_Encoding utf8;
    Pending pending;
    int depth;
} State;

/* A driver or a resolver of the program: a command prefix of one interpreter. */
typedef struct {
    Tcl_Interp *interp;
    Tcl_ThreadId thread;
    Tcl_Obj *command;
} Callback;

/* Texts and arrays that live until the end of one command. */
typedef struct {
    void **items;
    size_t count;
    size_t capacity;
} Arena;

static void *
arena_alloc(Arena *arena, size_t size)
{
    if (arena->count == arena->capacity) {
        arena->capacity = arena->capacity ? arena->capacity * 2 : 16;
        arena->items = (void **) Tcl_Realloc((char *) arena->items, arena->capacity * sizeof(void *));
    }
    void *item = Tcl_Alloc(size ? size : 1);
    memset(item, 0, size ? size : 1);
    arena->items[arena->count++] = item;
    return item;
}

static void
arena_free(Arena *arena)
{
    for (size_t i = 0; i < arena->count; ++i) {
        Tcl_Free((char *) arena->items[i]);
    }
    Tcl_Free((char *) arena->items);
    arena->items = NULL;
    arena->count = arena->capacity = 0;
}

static const char *
arena_text(Arena *arena, State *state, Tcl_Obj *value)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    Tcl_DString converted;
    Tcl_UtfToExternalDString(state->utf8, text, size, &converted);
    size_t length = (size_t) Tcl_DStringLength(&converted);
    char *copy = arena_alloc(arena, length + 1);
    memcpy(copy, Tcl_DStringValue(&converted), length);
    Tcl_DStringFree(&converted);
    return copy;
}

static Tcl_Obj *
new_text(State *state, const char *text)
{
    if (text == NULL) {
        return Tcl_NewObj();
    }
    Tcl_DString converted;
    Tcl_ExternalToUtfDString(state->utf8, text, -1, &converted);
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&converted), Tcl_DStringLength(&converted));
    Tcl_DStringFree(&converted);
    return value;
}

static Tcl_Obj *
new_bytes(bigip_bytes bytes)
{
    return Tcl_NewByteArrayObj(bytes.data, (Tcl_Size) bytes.length);
}

static void
put(Tcl_Obj *dict, const char *key, Tcl_Obj *value)
{
    Tcl_DictObjPut(NULL, dict, Tcl_NewStringObj(key, -1), value);
}

/* Errors. -errorcode is {BIGIP TYPE code fields}, as in docs/design/errors.md. */

static Tcl_Obj *error_value(State *state, const bigip_error *error);

/* The POSIX name of the class, such as ECONNREFUSED, or NULL. An error in doubt and a partial error
 * have none, because they are never a network failure or a timeout. */
static const char *
error_errno(const bigip_error *error)
{
    const char *kind = bigip_error_kind(error);
    int number = bigip_error_errno(error);
    if (number == 0 || bigip_error_is_in_doubt(error) || (kind != NULL && strcmp(kind, "partial") == 0)) {
        return NULL;
    }
    int saved = Tcl_GetErrno();
    Tcl_SetErrno(number);
    const char *name = Tcl_ErrnoId();
    Tcl_SetErrno(saved);
    return name;
}

static Tcl_Obj *
error_fields(State *state, const bigip_error *error)
{
    Tcl_Obj *fields = Tcl_NewDictObj();
    put(fields, "class", new_text(state, bigip_error_class(error)));
    put(fields, "kind", new_text(state, bigip_error_kind(error)));
    put(fields, "code", new_text(state, bigip_error_code(error)));
    put(fields, "retry", new_text(state, bigip_error_retry(error)));
    put(fields, "delivery", new_text(state, bigip_error_delivery(error)));
    put(fields, "retryable", Tcl_NewBooleanObj(bigip_error_retryable(error)));
    const char *optional[][2] = {
        {"run", bigip_error_run(error)},
        {"attempt", bigip_error_attempt(error)},
        {"winner", bigip_error_winner(error)},
        {"operation", bigip_error_operation(error)},
        {"device", bigip_error_device(error)},
        {"source", bigip_error_source(error)},
        {"step", bigip_error_step(error)},
        {"errno", error_errno(error)},
    };
    for (size_t i = 0; i < sizeof optional / sizeof optional[0]; ++i) {
        if (optional[i][1] != NULL) {
            put(fields, optional[i][0], new_text(state, optional[i][1]));
        }
    }
    if (bigip_error_native_status(error) != 0) {
        put(fields, "status", Tcl_NewIntObj(bigip_error_native_status(error)));
    }
    if (bigip_error_retry_after(error) != 0) {
        put(fields, "retry_after", Tcl_NewWideIntObj((Tcl_WideInt) bigip_error_retry_after(error)));
    }
    put(fields, "attempts", Tcl_NewWideIntObj((Tcl_WideInt) bigip_error_attempts(error)));
    put(fields, "in_doubt", Tcl_NewBooleanObj(bigip_error_is_in_doubt(error)));
    const bigip_error *cause = bigip_error_cause(error);
    if (cause != NULL) {
        put(fields, "cause", error_value(state, cause));
    }
    return fields;
}

/* A problem as a value, such as a blocker of a preview: its fields and its message. */
static Tcl_Obj *
error_value(State *state, const bigip_error *error)
{
    Tcl_Obj *value = error_fields(state, error);
    put(value, "message", new_text(state, bigip_error_message(error)));
    return value;
}

static Tcl_Obj *
upper(const char *text)
{
    Tcl_DString copy;
    Tcl_DStringInit(&copy);
    Tcl_DStringAppend(&copy, text, -1);
    Tcl_Size length = (Tcl_Size) Tcl_UtfToUpper(Tcl_DStringValue(&copy));
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&copy), length);
    Tcl_DStringFree(&copy);
    return value;
}

static Tcl_Obj *
error_type(const bigip_error *error)
{
    const char *kind = bigip_error_kind(error);
    if (kind != NULL && strcmp(kind, "in-doubt") == 0) {
        return Tcl_NewStringObj("IN-DOUBT", -1);
    }
    if (kind != NULL && strcmp(kind, "partial") == 0) {
        return Tcl_NewStringObj("PARTIAL", -1);
    }
    const char *class = bigip_error_class(error);
    return upper(class != NULL ? class : "internal");
}

/* Frees the error. */
static int
fail(Tcl_Interp *interp, State *state, bigip_error *error)
{
    if (error == NULL) {
        Tcl_SetObjResult(interp, Tcl_NewStringObj("the library failed without an error", -1));
        Tcl_SetErrorCode(interp, "BIGIP", "INTERNAL", "bigip.tcl.internal", NULL);
        return TCL_ERROR;
    }
    Tcl_Obj *parts[] = {
        Tcl_NewStringObj("BIGIP", -1), error_type(error),
        new_text(state, bigip_error_code(error)), error_fields(state, error),
    };
    Tcl_SetObjResult(interp, new_text(state, bigip_error_message(error)));
    Tcl_SetObjErrorCode(interp, Tcl_NewListObj(4, parts));
    bigip_error_free(error);
    return TCL_ERROR;
}

/* An error of the binding, with the same form as an error of the library. */
static int
refuse(Tcl_Interp *interp, const char *class, const char *code, const char *message)
{
    Tcl_Obj *fields = Tcl_NewDictObj();
    put(fields, "class", Tcl_NewStringObj(class, -1));
    put(fields, "kind", Tcl_NewStringObj("error", -1));
    put(fields, "code", Tcl_NewStringObj(code, -1));
    put(fields, "retry", Tcl_NewStringObj("never", -1));
    put(fields, "delivery", Tcl_NewStringObj("not-sent", -1));
    put(fields, "retryable", Tcl_NewBooleanObj(0));
    Tcl_Obj *parts[] = {Tcl_NewStringObj("BIGIP", -1), upper(class), Tcl_NewStringObj(code, -1), fields};
    Tcl_SetObjResult(interp, Tcl_NewStringObj(message, -1));
    Tcl_SetObjErrorCode(interp, Tcl_NewListObj(4, parts));
    return TCL_ERROR;
}

static int
invalid(Tcl_Interp *interp, const char *message)
{
    return refuse(interp, "invalid", "bigip.tcl.argument", message);
}

/* Handles. */

static void
release(Handle *handle)
{
    if (handle == NULL || --handle->refs > 0) {
        return;
    }
    switch (handle->type) {
    case ADAPTOR: bigip_adaptor_free(handle->pointer); break;
    case DEVICE: bigip_device_free(handle->pointer); break;
    case TRANSACTION: bigip_transaction_free(handle->pointer); break;
    case RUN: bigip_run_free(handle->pointer); break;
    case PREPARED: bigip_prepared_free(handle->pointer); break;
    case OUTCOME: bigip_outcome_free(handle->pointer); break;
    case FIXTURE: bigip_fixture_device_free(handle->pointer); break;
    }
    release(handle->parent);
    Tcl_Free((char *) handle);
}

static Tcl_Obj *
add_handle(State *state, Type type, void *pointer, Handle *parent)
{
    Handle *handle = (Handle *) Tcl_Alloc(sizeof(Handle));
    handle->type = type;
    handle->pointer = pointer;
    handle->refs = 1;
    handle->parent = parent;
    if (parent != NULL) {
        ++parent->refs;
    }
    Tcl_Obj *name = Tcl_ObjPrintf("bigip-%s-%lu", TYPE_NAMES[type], ++state->next);
    int created;
    Tcl_HashEntry *entry = Tcl_CreateHashEntry(&state->handles, Tcl_GetString(name), &created);
    Tcl_SetHashValue(entry, handle);
    return name;
}

static Handle *
get_handle(Tcl_Interp *interp, State *state, Tcl_Obj *name, Type type)
{
    Tcl_HashEntry *entry = Tcl_FindHashEntry(&state->handles, Tcl_GetString(name));
    Handle *handle = entry != NULL ? (Handle *) Tcl_GetHashValue(entry) : NULL;
    if (handle == NULL || handle->type != type) {
        Tcl_Obj *message = Tcl_ObjPrintf("no %s handle %s", TYPE_NAMES[type], Tcl_GetString(name));
        Tcl_IncrRefCount(message);
        refuse(interp, "invalid", "bigip.tcl.handle", Tcl_GetString(message));
        Tcl_DecrRefCount(message);
        return NULL;
    }
    return handle;
}

static void
delete_state(ClientData data, Tcl_Interp *interp)
{
    (void) interp;
    State *state = data;
    /* The callbacks of the handles cannot run now. */
    state->depth = 1;
    Tcl_HashSearch search;
    for (Tcl_HashEntry *entry = Tcl_FirstHashEntry(&state->handles, &search); entry != NULL;
         entry = Tcl_NextHashEntry(&search)) {
        release((Handle *) Tcl_GetHashValue(entry));
    }
    Tcl_DeleteHashTable(&state->handles);
    Tcl_FreeEncoding(state->utf8);
    Tcl_Free((char *) state);
}

/* Callbacks of the program. A callback runs only on the thread of its interpreter. A thread of the
 * library gives it to the queue of that thread, and waits: the thread runs it in a wait of this
 * module, or in its event loop. */

typedef enum { JOB_DRIVER, JOB_RESOLVER, JOB_RELEASE } JobKind;

/* One callback for the thread of its interpreter. The thread of the library that posts a driver or
 * a resolver waits on `ready` until `done`. The thread frees a release. */
typedef struct Job {
    JobKind kind;
    Callback *callback;
    const bigip_rest_message *request;
    bigip_rest_answer *answer;
    const bigip_secret_lookup *lookup;
    bigip_secret_answer *secret;
    bool result;
    bool done;
    Tcl_Condition ready;
    struct Job *next;
} Job;

/* The jobs of one thread with an interpreter. jobLock guards each queue and the list. */
typedef struct Queue {
    Tcl_ThreadId thread;
    Job *head;
    Job *tail;
    /* A new job, or the end of a wait of this thread. */
    Tcl_Condition ready;
    /* The event that wakes the event loop, or NULL while it is in the queue of events. */
    Tcl_Event *kick;
    struct Queue *next;
} Queue;

TCL_DECLARE_MUTEX(jobLock)
static Queue *queues;
static Tcl_ThreadDataKey queueKey;

static bool job_here(Job *job);
static int serve_event(Tcl_Event *event, int flags);

static void
release_callback(Callback *callback)
{
    Tcl_DecrRefCount(callback->command);
    Tcl_Release(callback->interp);
    Tcl_Free((char *) callback);
}

static Tcl_Event *
new_kick(void)
{
    Tcl_Event *event = (Tcl_Event *) Tcl_Alloc(sizeof(Tcl_Event));
    event->proc = serve_event;
    event->nextPtr = NULL;
    return event;
}

/* With jobLock. */
static Job *
take_job(Queue *queue)
{
    Job *job = queue->head;
    if (job != NULL) {
        queue->head = job->next;
        if (queue->head == NULL) {
            queue->tail = NULL;
        }
    }
    return job;
}

/* On the thread of the queue, with jobLock, which it releases while the job runs. */
static void
serve_job(Job *job)
{
    Tcl_MutexUnlock(&jobLock);
    if (job->kind == JOB_RELEASE) {
        release_callback(job->callback);
        free(job);
        Tcl_MutexLock(&jobLock);
        return;
    }
    bool result = job_here(job);
    Tcl_MutexLock(&jobLock);
    job->result = result;
    job->done = true;
    Tcl_ConditionNotify(&job->ready);
}

/* With jobLock: the queue of a thread, or NULL after the thread ends. */
static Queue *
find_queue(Tcl_ThreadId thread)
{
    Queue *queue = queues;
    while (queue != NULL && queue->thread != thread) {
        queue = queue->next;
    }
    return queue;
}

/* At the end of the thread: each job that waits gets no answer. */
static void
close_queue(ClientData data)
{
    Queue *queue = data;
    Tcl_MutexLock(&jobLock);
    for (Queue **place = &queues; *place != NULL; place = &(*place)->next) {
        if (*place == queue) {
            *place = queue->next;
            break;
        }
    }
    for (Job *job = take_job(queue); job != NULL; job = take_job(queue)) {
        if (job->kind == JOB_RELEASE) {
            serve_job(job);
        } else {
            job->result = false;
            job->done = true;
            Tcl_ConditionNotify(&job->ready);
        }
    }
    Tcl_MutexUnlock(&jobLock);
    *(Queue **) Tcl_GetThreadData(&queueKey, sizeof(Queue *)) = NULL;
    Tcl_ConditionFinalize(&queue->ready);
    if (queue->kick != NULL) {
        Tcl_Free((char *) queue->kick);
    }
    Tcl_Free((char *) queue);
}

/* The queue of this thread. */
static Queue *
thread_queue(void)
{
    Queue **slot = Tcl_GetThreadData(&queueKey, sizeof(Queue *));
    if (*slot == NULL) {
        Queue *queue = (Queue *) Tcl_Alloc(sizeof(Queue));
        memset(queue, 0, sizeof *queue);
        queue->thread = Tcl_GetCurrentThread();
        queue->kick = new_kick();
        Tcl_MutexLock(&jobLock);
        queue->next = queues;
        queues = queue;
        Tcl_MutexUnlock(&jobLock);
        Tcl_CreateThreadExitHandler(close_queue, queue);
        *slot = queue;
    }
    return *slot;
}

/* With jobLock, on any thread: puts a job in the queue of the thread of its callback, and wakes
 * a wait of that thread and its event loop. False if that thread has ended. */
static bool
post_job(Job *job)
{
    Queue *queue = find_queue(job->callback->thread);
    if (queue == NULL) {
        return false;
    }
    job->next = NULL;
    if (queue->tail == NULL) {
        queue->head = job;
    } else {
        queue->tail->next = job;
    }
    queue->tail = job;
    Tcl_ConditionNotify(&queue->ready);
    if (queue->kick != NULL) {
        Tcl_ThreadQueueEvent(queue->thread, queue->kick, TCL_QUEUE_TAIL);
        queue->kick = NULL;
        Tcl_ThreadAlert(queue->thread);
    }
    return true;
}

/* The event loop of the thread runs the jobs that no wait ran. */
static int
serve_event(Tcl_Event *event, int flags)
{
    (void) event;
    if (!(flags & TCL_FILE_EVENTS)) {
        return 0;
    }
    Queue *queue = *(Queue **) Tcl_GetThreadData(&queueKey, sizeof(Queue *));
    if (queue == NULL) {
        return 1;
    }
    /* Tcl frees this event. The next job queues the spare. */
    Tcl_Event *spare = new_kick();
    Tcl_MutexLock(&jobLock);
    if (queue->kick == NULL) {
        queue->kick = spare;
        spare = NULL;
    }
    for (Job *job = take_job(queue); job != NULL; job = take_job(queue)) {
        serve_job(job);
    }
    Tcl_MutexUnlock(&jobLock);
    if (spare != NULL) {
        Tcl_Free((char *) spare);
    }
    return 1;
}

/* A callback from the library, on any thread. */
static bool
run_job(Job *job)
{
    if (Tcl_GetCurrentThread() == job->callback->thread) {
        return job_here(job);
    }
    job->result = false;
    job->done = false;
    job->ready = NULL;
    Tcl_MutexLock(&jobLock);
    if (post_job(job)) {
        while (!job->done) {
            Tcl_ConditionWait(&job->ready, &jobLock, NULL);
        }
    }
    Tcl_MutexUnlock(&jobLock);
    Tcl_ConditionFinalize(&job->ready);
    return job->result;
}

static Callback *
new_callback(Tcl_Interp *interp, Tcl_Obj *command)
{
    thread_queue();
    Callback *callback = (Callback *) Tcl_Alloc(sizeof(Callback));
    callback->interp = interp;
    callback->thread = Tcl_GetCurrentThread();
    callback->command = command;
    Tcl_IncrRefCount(command);
    Tcl_Preserve(interp);
    return callback;
}

/* The library calls this on any thread, after the last use. The thread of the interpreter frees
 * the Tcl values. If that thread has ended, they are gone with it. */
static void
free_callback(void *context)
{
    Callback *callback = context;
    if (Tcl_GetCurrentThread() == callback->thread) {
        release_callback(callback);
        return;
    }
    Job *job = calloc(1, sizeof *job);
    if (job == NULL) {
        return;
    }
    job->kind = JOB_RELEASE;
    job->callback = callback;
    Tcl_MutexLock(&jobLock);
    bool posted = post_job(job);
    Tcl_MutexUnlock(&jobLock);
    if (!posted) {
        free(job);
    }
}

/* The state of the interpreter of a callback, if the callback can run now: on its thread, in an
 * interpreter that exists. */
static State *
callback_state(const Callback *callback)
{
    if (Tcl_GetCurrentThread() != callback->thread || Tcl_InterpDeleted(callback->interp)) {
        return NULL;
    }
    return Tcl_GetAssocData(callback->interp, STATE_KEY, NULL);
}

static int
call_back(Tcl_Interp *interp, State *state, Tcl_Obj *prefix, Tcl_Obj *argument)
{
    Tcl_Obj *command = Tcl_DuplicateObj(prefix);
    Tcl_IncrRefCount(command);
    int status = Tcl_ListObjAppendElement(interp, command, argument);
    if (status == TCL_OK) {
        ++state->depth;
        status = Tcl_EvalObjEx(interp, command, TCL_EVAL_GLOBAL | TCL_EVAL_DIRECT);
        --state->depth;
    }
    Tcl_DecrRefCount(command);
    return status;
}

/* A cancel of the interpreter (interp cancel) also cancels the callback that runs. Tcl resets the
 * cancel when the callback sees it, so this marks it again: the wait then sees it and ends. */
static void
keep_cancel(Tcl_Interp *interp, int status)
{
    if (status != TCL_ERROR) {
        return;
    }
    Tcl_Obj *options = Tcl_GetReturnOptions(interp, status);
    Tcl_IncrRefCount(options);
    Tcl_Obj *code = NULL;
    Tcl_Obj **parts;
    Tcl_Size count;
    Tcl_DictObjGet(NULL, options, Tcl_NewStringObj("-errorcode", -1), &code);
    if (code != NULL && Tcl_ListObjGetElements(NULL, code, &count, &parts) == TCL_OK && count >= 2 &&
        strcmp(Tcl_GetString(parts[0]), "TCL") == 0 && strcmp(Tcl_GetString(parts[1]), "CANCEL") == 0) {
        /* Tcl_CancelEval releases the value that it gets. */
        Tcl_CancelEval(interp, Tcl_DuplicateObj(Tcl_GetObjResult(interp)), NULL, 0);
    }
    Tcl_DecrRefCount(options);
}

/* Bytes of a Tcl value, or NULL if it has a character above U+00FF. */
static const unsigned char *
bytes_of(Tcl_Obj *value, Tcl_Size *length)
{
#if TCL_MAJOR_VERSION >= 9
    return Tcl_GetBytesFromObj(NULL, value, length);
#else
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    for (const char *p = text; p < text + size;) {
        Tcl_UniChar c = 0;
        p += Tcl_UtfToUniChar(p, &c);
        if (c > 0xFF) {
            return NULL;
        }
    }
    return Tcl_GetByteArrayFromObj(value, length);
#endif
}

static Tcl_Obj *
request_value(State *state, const bigip_rest_message *request)
{
    Tcl_Obj *message = Tcl_NewDictObj();
    put(message, "method", new_text(state, request->method));
    put(message, "target", new_text(state, request->target));
    Tcl_Obj *headers = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < request->header_count; ++i) {
        Tcl_DString text;
        Tcl_ExternalToUtfDString(state->utf8, (const char *) request->headers[i].name.data,
                                 (Tcl_Size) request->headers[i].name.length, &text);
        Tcl_ListObjAppendElement(NULL, headers, Tcl_NewStringObj(Tcl_DStringValue(&text), Tcl_DStringLength(&text)));
        Tcl_DStringFree(&text);
        Tcl_ExternalToUtfDString(state->utf8, (const char *) request->headers[i].value.data,
                                 (Tcl_Size) request->headers[i].value.length, &text);
        Tcl_ListObjAppendElement(NULL, headers, Tcl_NewStringObj(Tcl_DStringValue(&text), Tcl_DStringLength(&text)));
        Tcl_DStringFree(&text);
    }
    put(message, "headers", headers);
    put(message, "body", new_bytes(request->body));
    return message;
}

static bool
answer_from(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_rest_answer *answer)
{
    Tcl_Obj *status, *headers = NULL, *body = NULL;
    int code;
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("status", -1), &status) != TCL_OK || status == NULL ||
        Tcl_GetIntFromObj(interp, status, &code) != TCL_OK || code < 100 || code > 999 ||
        !bigip_rest_answer_set_status(answer, (uint16_t) code)) {
        return false;
    }
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("headers", -1), &headers) != TCL_OK) {
        return false;
    }
    if (headers != NULL) {
        Tcl_Obj **items;
        Tcl_Size count;
        if (Tcl_ListObjGetElements(interp, headers, &count, &items) != TCL_OK || count % 2) {
            return false;
        }
        for (Tcl_Size i = 0; i < count; i += 2) {
            Arena arena = {0};
            bool added = bigip_rest_answer_add_header(answer, arena_text(&arena, state, items[i]),
                                                      arena_text(&arena, state, items[i + 1]));
            arena_free(&arena);
            if (!added) {
                return false;
            }
        }
    }
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("body", -1), &body) != TCL_OK) {
        return false;
    }
    if (body != NULL) {
        Tcl_Size length;
        const unsigned char *data = bytes_of(body, &length);
        if (data == NULL || (length > 0 && !bigip_rest_answer_add_body(answer, data, (size_t) length))) {
            return false;
        }
    }
    return true;
}

/* Gives a request to the command of a driver. The error of the command can contain the request, so
 * the interpreter gets its earlier state again, and the library reports a result that is not
 * known. */
static bool
drive_here(Callback *callback, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    State *state = callback_state(callback);
    if (state == NULL) {
        return false;
    }
    Tcl_Interp *interp = callback->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    Pending previous = state->pending;
    state->pending = (Pending) {answer, false, false};
    int status = call_back(interp, state, callback->command, request_value(state, request));
    bool answered;
    if (state->pending.used) {
        answered = status == TCL_OK && state->pending.ok;
    } else {
        answered = status == TCL_OK && answer_from(interp, state, Tcl_GetObjResult(interp), answer);
    }
    keep_cancel(interp, status);
    state->pending = previous;
    Tcl_RestoreInterpState(interp, saved);
    return answered;
}

/* Gives a lookup to the command of a resolver, as ::bigip::_resolve does. */
static bool
resolve_here(Callback *callback, const bigip_secret_lookup *lookup, bigip_secret_answer *answer)
{
    State *state = callback_state(callback);
    if (state == NULL) {
        return false;
    }
    Tcl_Interp *interp = callback->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    Tcl_Obj *request = Tcl_NewDictObj();
    put(request, "location", new_text(state, lookup->location));
    put(request, "source", new_text(state, lookup->source));
    put(request, "version", new_text(state, lookup->version));
    put(request, "kind", new_text(state, lookup->kind));
    Tcl_Obj *settings = Tcl_NewDictObj();
    for (size_t i = 0; i < lookup->setting_count; ++i) {
        put(settings, lookup->settings[i].name, new_text(state, lookup->settings[i].value));
    }
    put(request, "settings", settings);
    put(request, "application", new_text(state, lookup->application));
    int status = call_back(interp, state, callback->command, request);
    bool result = false;
    if (status == TCL_OK) {
        Tcl_Size size;
        const char *text = Tcl_GetStringFromObj(Tcl_GetObjResult(interp), &size);
        Tcl_DString value;
        Tcl_UtfToExternalDString(state->utf8, text, size, &value);
        result = bigip_secret_answer_set(answer, Tcl_DStringValue(&value), (size_t) Tcl_DStringLength(&value));
        memset(Tcl_DStringValue(&value), 0, (size_t) Tcl_DStringLength(&value));
        Tcl_DStringFree(&value);
    } else if (status == TCL_ERROR) {
        /* {BIGIP SECRET not_found}: the store does not have the secret. */
        Tcl_Obj *code = NULL;
        Tcl_Obj *options = Tcl_GetReturnOptions(interp, status);
        Tcl_IncrRefCount(options);
        Tcl_DictObjGet(NULL, options, Tcl_NewStringObj("-errorcode", -1), &code);
        Tcl_Obj **parts;
        Tcl_Size count;
        if (code != NULL && Tcl_ListObjGetElements(NULL, code, &count, &parts) == TCL_OK && count >= 3 &&
            strcmp(Tcl_GetString(parts[0]), "BIGIP") == 0 && strcmp(Tcl_GetString(parts[1]), "SECRET") == 0 &&
            strcmp(Tcl_GetString(parts[2]), "not_found") == 0) {
            result = true;
        }
        Tcl_DecrRefCount(options);
    }
    keep_cancel(interp, status);
    Tcl_RestoreInterpState(interp, saved);
    return result;
}

static bool
job_here(Job *job)
{
    return job->kind == JOB_DRIVER ? drive_here(job->callback, job->request, job->answer)
                                   : resolve_here(job->callback, job->lookup, job->secret);
}

static bool
send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    Job job = {.kind = JOB_DRIVER, .callback = context, .request = request, .answer = answer};
    return run_job(&job);
}

static bool
resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer)
{
    Job job = {.kind = JOB_RESOLVER, .callback = context, .lookup = lookup, .secret = answer};
    return run_job(&job);
}

/* Values. Untagged text that is a canonical decimal integer is an integer; other text is text. A
 * value from ::bigip::value keeps its type, and one from ::bigip::pending is pending. */

static bool
is_integer(Tcl_Obj *value, Tcl_WideInt *number)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    const char *p = text;
    if (size == 0) {
        return false;
    }
    if (*p == '-') {
        ++p;
    }
    if (*p == '\0' || (*p == '0' && p[1] != '\0')) {
        return false;
    }
    for (const char *q = p; *q != '\0'; ++q) {
        if (*q < '0' || *q > '9') {
            return false;
        }
    }
    if (p - text + 19 < size) {
        return false;
    }
    return Tcl_GetWideIntFromObj(NULL, value, number) == TCL_OK;
}

static bool
tagged(Tcl_Obj *value, const char *tag, Tcl_Obj **payload)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    size_t length = strlen(tag);
    if ((size_t) size <= length || strncmp(text, tag, length) != 0 || text[length] != ' ') {
        return false;
    }
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(NULL, value, &count, &parts) != TCL_OK || count != 2) {
        return false;
    }
    *payload = parts[1];
    return true;
}

static int node_in(Tcl_Interp *, State *, Arena *, Tcl_Obj *, bigip_data *, int);

static int
scalar_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_data *out, int depth)
{
    Tcl_Obj *node;
    if (tagged(value, "@bigip/value", &node)) {
        return node_in(interp, state, arena, node, out, depth);
    }
    Tcl_WideInt number;
    if (is_integer(value, &number)) {
        out->type = BIGIP_DATA_INTEGER;
        out->integer = number;
    } else {
        out->type = BIGIP_DATA_TEXT;
        out->text = arena_text(arena, state, value);
    }
    return TCL_OK;
}

/* A node of ::bigip::value: {kind value}, with the kinds of ::bigip::_typed. */
static int
node_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *node, bigip_data *out, int depth)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    int kind;
    if (depth > 64 || Tcl_ListObjGetElements(NULL, node, &count, &parts) != TCL_OK || count != 2 ||
        Tcl_GetIntFromObj(NULL, parts[0], &kind) != TCL_OK) {
        return invalid(interp, "invalid typed value");
    }
    switch (kind) {
    case 0:
        out->type = BIGIP_DATA_NONE;
        return TCL_OK;
    case 1:
        out->type = BIGIP_DATA_TEXT;
        out->text = arena_text(arena, state, parts[1]);
        return TCL_OK;
    case 2: {
        Tcl_WideInt number;
        if (!is_integer(parts[1], &number)) {
            return invalid(interp, "a field takes an integer, not a decimal number");
        }
        out->type = BIGIP_DATA_INTEGER;
        out->integer = number;
        return TCL_OK;
    }
    case 3:
    case 4:
        out->type = BIGIP_DATA_FLAG;
        out->flag = kind == 4;
        return TCL_OK;
    case 5: {
        Tcl_Obj **items;
        Tcl_Size length;
        if (Tcl_ListObjGetElements(interp, parts[1], &length, &items) != TCL_OK) {
            return TCL_ERROR;
        }
        bigip_data *data = arena_alloc(arena, (size_t) length * sizeof(bigip_data));
        for (Tcl_Size i = 0; i < length; ++i) {
            if (node_in(interp, state, arena, items[i], &data[i], depth + 1) != TCL_OK) {
                return TCL_ERROR;
            }
            if (data[i].type == BIGIP_DATA_NONE) {
                return invalid(interp, "a list has no null");
            }
        }
        out->type = BIGIP_DATA_LIST;
        out->items = data;
        out->count = (size_t) length;
        return TCL_OK;
    }
    case 7:
        /* A plain item of ::bigip::value list. */
        if (strcmp(Tcl_GetString(parts[1]), "true") == 0 || strcmp(Tcl_GetString(parts[1]), "false") == 0) {
            out->type = BIGIP_DATA_FLAG;
            out->flag = Tcl_GetString(parts[1])[0] == 't';
            return TCL_OK;
        }
        return scalar_in(interp, state, arena, parts[1], out, depth + 1);
    default:
        return invalid(interp, "a field takes a null, text, an integer, a Boolean or a list");
    }
}

/* A value of an edit. `pending` gets the source of a value from ::bigip::pending, or NULL. */
static int
value_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_data *out, const char **pending)
{
    Tcl_Obj *source;
    memset(out, 0, sizeof *out);
    if (pending != NULL) {
        *pending = NULL;
        if (tagged(value, "@bigip/pending", &source)) {
            *pending = arena_text(arena, state, source);
            return TCL_OK;
        }
    }
    return scalar_in(interp, state, arena, value, out, 0);
}

static int
texts_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *list, const char *const **texts, size_t *count)
{
    Tcl_Obj **items;
    Tcl_Size length;
    if (Tcl_ListObjGetElements(interp, list, &length, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    const char **result = arena_alloc(arena, (size_t) length * sizeof(char *));
    for (Tcl_Size i = 0; i < length; ++i) {
        result[i] = arena_text(arena, state, items[i]);
    }
    *texts = result;
    *count = (size_t) length;
    return TCL_OK;
}

static Tcl_Obj *
data_out(State *state, const bigip_data *data)
{
    switch (data->type) {
    case BIGIP_DATA_INTEGER: return Tcl_NewWideIntObj((Tcl_WideInt) data->integer);
    case BIGIP_DATA_FLAG: return Tcl_NewBooleanObj(data->flag);
    case BIGIP_DATA_LIST: {
        Tcl_Obj *list = Tcl_NewListObj(0, NULL);
        for (size_t i = 0; i < data->count; ++i) {
            Tcl_ListObjAppendElement(NULL, list, data_out(state, &data->items[i]));
        }
        return list;
    }
    case BIGIP_DATA_NONE: return Tcl_NewObj();
    default: return new_text(state, data->text);
    }
}

static const char *
data_type(const bigip_data *data)
{
    static const char *const names[] = {"null", "text", "integer", "flag", "address", "endpoint", "list"};
    return data->type <= BIGIP_DATA_LIST ? names[data->type] : "text";
}

/* The key of an object as a value: {kind name}. */
static Tcl_Obj *
key_out(State *state, const bigip_key *key)
{
    Tcl_Obj *parts[] = {new_text(state, bigip_key_kind(key)), new_text(state, bigip_key_name(key))};
    return Tcl_NewListObj(2, parts);
}

/* Makes the key of a value {kind name} on a device. The caller frees it. */
static int
key_in(Tcl_Interp *interp, State *state, const bigip_device *device, Tcl_Obj *value, bigip_key **key)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(NULL, value, &count, &parts) != TCL_OK || count != 2) {
        return invalid(interp, "a key is a list of a kind and a name, as $device key gives");
    }
    Arena arena = {0};
    bigip_error *error = NULL;
    bigip_result result = bigip_device_key(device, arena_text(&arena, state, parts[0]),
                                           arena_text(&arena, state, parts[1]), key, &error);
    arena_free(&arena);
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

static Tcl_Obj *
field_out(State *state, const bigip_field *field)
{
    static const char *const states[] = {"known", "null", "unset", "unread", "opaque"};
    Tcl_Obj *item = Tcl_NewDictObj();
    put(item, "state", Tcl_NewStringObj(field->state <= BIGIP_FIELD_OPAQUE ? states[field->state] : "unread", -1));
    if (field->state == BIGIP_FIELD_KNOWN) {
        put(item, "type", Tcl_NewStringObj(data_type(&field->value), -1));
        put(item, "value", data_out(state, &field->value));
    } else if (field->state == BIGIP_FIELD_OPAQUE) {
        put(item, "value", new_text(state, field->value.text));
    }
    return item;
}

static bool
same_key(const bigip_key *one, const bigip_key *other)
{
    return strcmp(bigip_key_kind(one), bigip_key_kind(other)) == 0 &&
           strcmp(bigip_key_name(one), bigip_key_name(other)) == 0;
}

static Tcl_Obj *
observation_out(State *state, const bigip_observation *observation, const bigip_view *view)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    const bigip_key *key = bigip_observation_key(observation);
    const char *source = bigip_observation_source(observation);
    put(value, "key", key_out(state, key));
    put(value, "source", new_text(state, source));
    int32_t presence = bigip_observation_presence(observation);
    put(value, "presence", Tcl_NewStringObj(presence > 0 ? "present" : presence == 0 ? "absent" : "unknown", -1));
    uint64_t revision;
    if (bigip_observation_revision(observation, &revision)) {
        put(value, "revision", Tcl_NewWideIntObj((Tcl_WideInt) revision));
    }
    Tcl_Obj *fields = Tcl_NewDictObj();
    /* The driver of each field that another driver gave, because the driver of the source does
     * not give it. */
    Tcl_Obj *sources = Tcl_NewDictObj();
    size_t count = bigip_observation_field_count(observation);
    for (size_t i = 0; i < count; ++i) {
        const bigip_field *field = bigip_observation_field_at(observation, i);
        Tcl_DictObjPut(NULL, fields, new_text(state, field->name), field_out(state, field));
        const char *driver = bigip_observation_field_source(observation, field->name);
        if (driver != NULL && source != NULL && strcmp(driver, source) != 0) {
            Tcl_DictObjPut(NULL, sources, new_text(state, field->name), new_text(state, driver));
        }
    }
    put(value, "fields", fields);
    put(value, "sources", sources);
    /* Each field that another driver gives with a different value: a dictionary from that driver
     * to its value. The field keeps the value of the first driver. */
    Tcl_Obj *differences = Tcl_NewDictObj();
    count = bigip_view_difference_count(view);
    for (size_t i = 0; i < count; ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL || !same_key(difference->key, key)) {
            continue;
        }
        Tcl_Obj *name = new_text(state, difference->field);
        Tcl_Obj *others = NULL;
        if (Tcl_DictObjGet(NULL, differences, name, &others) != TCL_OK || others == NULL) {
            others = Tcl_NewDictObj();
        } else if (Tcl_IsShared(others)) {
            others = Tcl_DuplicateObj(others);
        }
        Tcl_DictObjPut(NULL, others, new_text(state, difference->source), field_out(state, difference->other));
        Tcl_DictObjPut(NULL, differences, name, others);
    }
    put(value, "differences", differences);
    Tcl_Obj *parts = Tcl_NewDictObj();
    count = bigip_observation_part_count(observation);
    for (size_t i = 0; i < count; ++i) {
        Tcl_DictObjPut(NULL, parts, new_text(state, bigip_observation_part_name(observation, i)),
                       observation_out(state, bigip_observation_part_at(observation, i), view));
    }
    put(value, "parts", parts);
    return value;
}

/* Each field that two drivers give with different values: a list of dictionaries with the key,
 * the field, the source of the kept value, the kept value if there is one, and the others, a
 * dictionary from each other driver to its value. */
static Tcl_Obj *
differences_out(State *state, const bigip_view *view)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const bigip_difference *last = NULL;
    Tcl_Obj *item = NULL, *others = NULL;
    size_t count = bigip_view_difference_count(view);
    for (size_t i = 0; i < count; ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL) {
            continue;
        }
        /* The library gives one entry for each other driver, and the entries of a field are
         * together. */
        if (last == NULL || !same_key(last->key, difference->key) || strcmp(last->field, difference->field) != 0) {
            if (item != NULL) {
                put(item, "others", others);
                Tcl_ListObjAppendElement(NULL, list, item);
            }
            item = Tcl_NewDictObj();
            others = Tcl_NewDictObj();
            put(item, "key", key_out(state, difference->key));
            put(item, "field", new_text(state, difference->field));
            put(item, "source", new_text(state, difference->kept_source));
            if (difference->kept != NULL) {
                put(item, "kept", field_out(state, difference->kept));
            }
        }
        Tcl_DictObjPut(NULL, others, new_text(state, difference->source), field_out(state, difference->other));
        last = difference;
    }
    if (item != NULL) {
        put(item, "others", others);
        Tcl_ListObjAppendElement(NULL, list, item);
    }
    return list;
}

static Tcl_Obj *
view_out(State *state, const bigip_view *view)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "authority", new_text(state, bigip_view_authority(view)));
    Tcl_Obj *objects = Tcl_NewDictObj();
    size_t count = bigip_view_count(view);
    for (size_t i = 0; i < count; ++i) {
        const bigip_observation *observation = bigip_view_at(view, i);
        Tcl_DictObjPut(NULL, objects, key_out(state, bigip_observation_key(observation)),
                       observation_out(state, observation, view));
    }
    put(value, "objects", objects);
    put(value, "differences", differences_out(state, view));
    return value;
}

/* The view of the library behind the `native` value of a view, for `adopt -expected`. Its text is
 * only a name: a value that lost this type, such as one read back from a file, has no view. A copy
 * of the value shares the view, and the last one frees it. */
typedef struct {
    size_t refs;
    bigip_view *view;
} Retained;

static void
retained_release(Retained *retained)
{
    if (retained != NULL && --retained->refs == 0) {
        bigip_view_free(retained->view);
        Tcl_Free((char *) retained);
    }
}

static void
retained_free(Tcl_Obj *value)
{
    retained_release(value->internalRep.twoPtrValue.ptr1);
}

static void retained_dup(Tcl_Obj *source, Tcl_Obj *copy);

static void
retained_string(Tcl_Obj *value)
{
    static const char prefix[] = "bigip view of ";
    const Retained *retained = value->internalRep.twoPtrValue.ptr1;
    const char *authority = bigip_view_authority(retained->view);
    size_t length = sizeof prefix - 1 + strlen(authority);
    value->bytes = Tcl_Alloc(length + 1);
    memcpy(value->bytes, prefix, sizeof prefix - 1);
    memcpy(value->bytes + sizeof prefix - 1, authority, strlen(authority) + 1);
    value->length = (Tcl_Size) length;
}

static const Tcl_ObjType RETAINED_VIEW = {
    .name = "bigip-view",
    .freeIntRepProc = retained_free,
    .dupIntRepProc = retained_dup,
    .updateStringProc = retained_string,
    .setFromAnyProc = NULL,
};

static void
retained_dup(Tcl_Obj *source, Tcl_Obj *copy)
{
    Retained *retained = source->internalRep.twoPtrValue.ptr1;
    ++retained->refs;
    copy->internalRep.twoPtrValue.ptr1 = retained;
    copy->internalRep.twoPtrValue.ptr2 = NULL;
    copy->typePtr = &RETAINED_VIEW;
}

/* Takes the view. */
static Tcl_Obj *
retained_out(bigip_view *view)
{
    Retained *retained = (Retained *) Tcl_Alloc(sizeof(Retained));
    retained->refs = 1;
    retained->view = view;
    Tcl_Obj *value = Tcl_NewObj();
    Tcl_InvalidateStringRep(value);
    value->internalRep.twoPtrValue.ptr1 = retained;
    value->internalRep.twoPtrValue.ptr2 = NULL;
    value->typePtr = &RETAINED_VIEW;
    return value;
}

/* The view of the `native` value of a view, or NULL for an empty value. The caller holds it, and
 * gives it back with retained_release(). */
static int
retained_in(Tcl_Interp *interp, Tcl_Obj *value, Retained **retained)
{
    *retained = NULL;
    if (value->typePtr == &RETAINED_VIEW) {
        *retained = value->internalRep.twoPtrValue.ptr1;
        ++(*retained)->refs;
        return TCL_OK;
    }
    if (Tcl_GetCharLength(value) == 0) {
        return TCL_OK;
    }
    return invalid(interp, "-expected takes a view of a load: its native value has no view");
}

static Tcl_Obj *
claim_out(State *state, const bigip_claim *claim)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "authority", new_text(state, bigip_claim_authority(claim)));
    put(value, "key", key_out(state, bigip_claim_key(claim)));
    put(value, "owner", new_text(state, bigip_claim_owner(claim)));
    Tcl_Obj *managed = Tcl_NewListObj(0, NULL);
    size_t count = bigip_claim_managed_count(claim);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, managed, new_text(state, bigip_claim_managed_at(claim, i)));
    }
    put(value, "managed", managed);
    uint64_t revision;
    if (bigip_claim_revision(claim, &revision)) {
        put(value, "revision", Tcl_NewWideIntObj((Tcl_WideInt) revision));
    }
    put(value, "digest", new_text(state, bigip_claim_digest(claim)));
    put(value, "actor", new_text(state, bigip_claim_actor(claim)));
    put(value, "approval", new_text(state, bigip_claim_approval(claim)));
    put(value, "at", Tcl_NewWideIntObj((Tcl_WideInt) bigip_claim_at(claim)));
    return value;
}

/* A list of the claims. With `each_key`, an empty value stands for a key without a claim. */
static Tcl_Obj *
claims_out(State *state, const bigip_claims *claims, bool each_key)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    size_t count = bigip_claims_count(claims);
    for (size_t i = 0; i < count; ++i) {
        const bigip_claim *claim = bigip_claims_at(claims, i);
        if (claim != NULL) {
            Tcl_ListObjAppendElement(NULL, list, claim_out(state, claim));
        } else if (each_key) {
            Tcl_ListObjAppendElement(NULL, list, Tcl_NewObj());
        }
    }
    return list;
}

static Tcl_Obj *
preview_out(State *state, const bigip_preview *preview)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "digest", new_text(state, bigip_preview_digest(preview)));
    put(value, "ready", Tcl_NewBooleanObj(bigip_preview_ready(preview)));
    Tcl_Obj *changes = Tcl_NewListObj(0, NULL);
    size_t count = bigip_preview_change_count(preview);
    for (size_t i = 0; i < count; ++i) {
        const bigip_change *change = bigip_preview_change_at(preview, i);
        Tcl_Obj *item = Tcl_NewDictObj();
        Tcl_Obj *key[] = {new_text(state, change->kind), new_text(state, change->name)};
        put(item, "key", Tcl_NewListObj(2, key));
        Tcl_Obj *path = Tcl_NewListObj(0, NULL);
        for (size_t j = 0; j < change->path_count; ++j) {
            Tcl_ListObjAppendElement(NULL, path, new_text(state, change->path[j]));
        }
        put(item, "path", path);
        put(item, "classification", new_text(state, change->classification));
        put(item, "operation", new_text(state, change->operation));
        if (change->before.type != BIGIP_DATA_NONE) {
            put(item, "before", data_out(state, &change->before));
        }
        if (change->value.type != BIGIP_DATA_NONE) {
            put(item, "value", data_out(state, &change->value));
        }
        Tcl_ListObjAppendElement(NULL, changes, item);
    }
    put(value, "changes", changes);
    Tcl_Obj *blockers = Tcl_NewListObj(0, NULL);
    count = bigip_preview_blocker_count(preview);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, blockers, error_value(state, bigip_preview_blocker_at(preview, i)));
    }
    put(value, "blockers", blockers);
    /* Each step that has no inverse: its code, target and reason. */
    Tcl_Obj *irreversible = Tcl_NewListObj(0, NULL);
    count = bigip_preview_irreversible_count(preview);
    for (size_t i = 0; i < count; ++i) {
        const bigip_error *step = bigip_preview_irreversible_at(preview, i);
        Tcl_Obj *item = Tcl_NewDictObj();
        put(item, "code", new_text(state, bigip_error_code(step)));
        put(item, "target", new_text(state, bigip_error_target(step)));
        put(item, "reason", new_text(state, bigip_error_message(step)));
        Tcl_ListObjAppendElement(NULL, irreversible, item);
    }
    put(value, "irreversible", irreversible);
    /* Each owner that traffic uses and that changes in place: its target and the effect. */
    Tcl_Obj *in_place = Tcl_NewListObj(0, NULL);
    count = bigip_preview_in_place_count(preview);
    for (size_t i = 0; i < count; ++i) {
        const bigip_error *owner = bigip_preview_in_place_at(preview, i);
        Tcl_Obj *item = Tcl_NewDictObj();
        put(item, "target", new_text(state, bigip_error_target(owner)));
        put(item, "reason", new_text(state, bigip_error_message(owner)));
        Tcl_ListObjAppendElement(NULL, in_place, item);
    }
    put(value, "in_place", in_place);
    /* The ordered groups, each with its driver and its keys: none when one driver carries the
     * whole change as one switch. */
    Tcl_Obj *groups = Tcl_NewListObj(0, NULL);
    count = bigip_preview_group_count(preview);
    for (size_t i = 0; i < count; ++i) {
        Tcl_Obj *item = Tcl_NewDictObj();
        const char *driver = bigip_preview_group_driver(preview, i);
        put(item, "driver", new_text(state, driver != NULL ? driver : ""));
        Tcl_Obj *keys = Tcl_NewListObj(0, NULL);
        size_t key_count = bigip_preview_group_key_count(preview, i);
        for (size_t j = 0; j < key_count; ++j) {
            const bigip_key *key = bigip_preview_group_key_at(preview, i, j);
            if (key != NULL) {
                Tcl_ListObjAppendElement(NULL, keys, key_out(state, key));
            }
        }
        put(item, "keys", keys);
        Tcl_ListObjAppendElement(NULL, groups, item);
    }
    put(value, "groups", groups);
    put(value, "json", new_text(state, bigip_preview_json(preview)));
    return value;
}

static Tcl_Obj *
status_out(State *state, const bigip_run_status *status)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "id", new_text(state, bigip_run_status_id(status)));
    put(value, "state", new_text(state, bigip_run_status_state(status)));
    put(value, "attempts", Tcl_NewWideIntObj((Tcl_WideInt) bigip_run_status_attempts(status)));
    return value;
}

/* Subcommands. Each gets the arguments after its name. */

typedef int Subcommand(Tcl_Interp *, State *, Tcl_Obj *const[]);

/* The limit of a wait, in ms, or 0 for none. */
static int
limit_in(Tcl_Interp *interp, Tcl_Obj *value, uint32_t *limit)
{
    Tcl_WideInt ms;
    if (Tcl_GetWideIntFromObj(NULL, value, &ms) != TCL_OK || ms < 0 || ms > UINT32_MAX) {
        return invalid(interp, "-timeout takes a number of milliseconds from 0");
    }
    *limit = (uint32_t) ms;
    return TCL_OK;
}

/* Waits. A thread of this module makes the call of the library. The thread of the interpreter runs
 * the callbacks of its queue until the call returns. */

typedef enum {
    OP_OPEN, OP_LOAD, OP_TX_LOAD, OP_QUALIFY, OP_SUBMIT, OP_PREPARE, OP_COMMIT, OP_PREPARED_COMMIT,
    OP_PREPARED_STOP, OP_RUN_STATUS, OP_RUN_STOP, OP_RUN_OUTCOME, OP_REVERT, OP_ADAPTOR_RUN, OP_RECOVER,
    OP_ADOPT, OP_RELINQUISH
} Operation;

/* The keys and the record of an adoption or a relinquishment. */
typedef struct {
    const bigip_key *const *keys;
    size_t count;
    bigip_adoption adoption;
} Ownership;

typedef struct {
    Operation op;
    void *subject;        /* the handle of the call: the profiles of an open */
    const void *argument; /* the providers of an open, the options of a load, or an ID */
    const bigip_call *call;
    Queue *queue;
    bool done;            /* with jobLock */
    bigip_result result;
    void *out;
    bigip_error *error;
} Wait;

static void
wait_thread_body(Wait *wait)
{
    const bigip_call *call = wait->call;
    void **out = &wait->out;
    bigip_error **error = &wait->error;
    switch (wait->op) {
    case OP_OPEN:
        wait->result = bigip_adaptor_open(wait->subject, wait->argument, call, (bigip_adaptor **) out, error);
        break;
    case OP_LOAD:
        ((bigip_load_options *) wait->argument)->call = call;
        wait->result = bigip_device_load(wait->subject, wait->argument, (bigip_view **) out, error);
        break;
    case OP_TX_LOAD:
        wait->result = bigip_transaction_load(wait->subject, call, error);
        break;
    case OP_QUALIFY:
        wait->result = bigip_transaction_qualify(wait->subject, call, (bigip_preview **) out, error);
        break;
    case OP_SUBMIT:
        wait->result = bigip_transaction_submit(wait->subject, call, (bigip_run **) out, error);
        break;
    case OP_PREPARE:
        wait->result = bigip_transaction_prepare(wait->subject, call, (bigip_prepared **) out, error);
        break;
    case OP_COMMIT:
        wait->result = bigip_transaction_commit(wait->subject, call, (bigip_outcome **) out, error);
        break;
    case OP_PREPARED_COMMIT:
        wait->result = bigip_prepared_commit(wait->subject, call, (bigip_outcome **) out, error);
        break;
    case OP_PREPARED_STOP:
        wait->result = bigip_prepared_stop(wait->subject, call, (bigip_run_status **) out, error);
        break;
    case OP_RUN_STATUS:
        wait->result = bigip_run_status_of(wait->subject, call, (bigip_run_status **) out, error);
        break;
    case OP_RUN_STOP:
        wait->result = bigip_run_stop(wait->subject, call, (bigip_run_status **) out, error);
        break;
    case OP_RUN_OUTCOME:
        wait->result = bigip_run_outcome(wait->subject, call, (bigip_outcome **) out, error);
        break;
    case OP_REVERT:
        wait->result = bigip_outcome_revert(wait->subject, call, (bigip_outcome **) out, error);
        break;
    case OP_ADAPTOR_RUN:
        wait->result = bigip_adaptor_run(wait->subject, wait->argument, call, (bigip_run **) out, error);
        break;
    case OP_RECOVER:
        wait->result = bigip_adaptor_recover(wait->subject, call, (bigip_run_statuses **) out, error);
        break;
    case OP_ADOPT:
    case OP_RELINQUISH: {
        Ownership *ownership = (Ownership *) wait->argument;
        ownership->adoption.call = call;
        wait->result = (wait->op == OP_ADOPT ? bigip_device_adopt : bigip_device_relinquish)(
            wait->subject, ownership->keys, ownership->count, &ownership->adoption, (bigip_claims **) out, error);
        break;
    }
    }
}

static Tcl_ThreadCreateType
wait_thread(ClientData data)
{
    Wait *wait = data;
    wait_thread_body(wait);
    Tcl_MutexLock(&jobLock);
    wait->done = true;
    Tcl_ConditionNotify(&wait->queue->ready);
    Tcl_MutexUnlock(&jobLock);
    Tcl_ExitThread(TCL_OK);
    TCL_THREAD_CREATE_RETURN;
}

static void
free_output(Operation op, void *out)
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
    case OP_ADOPT: case OP_RELINQUISH: bigip_claims_free(out); break;
    case OP_TX_LOAD: break;
    }
}

/* Not TCL_OK if the interpreter was cancelled (interp cancel), or if an async handler, such as one
 * for a signal, failed. Then the interpreter has the error. As `after ms` does. */
static int
interrupted(Tcl_Interp *interp)
{
    if (Tcl_AsyncReady()) {
        int code = Tcl_AsyncInvoke(interp, TCL_OK);
        if (code != TCL_OK) {
            return code;
        }
    }
    return Tcl_Canceled(interp, TCL_LEAVE_ERR_MSG) == TCL_ERROR ? TCL_ERROR : TCL_OK;
}

static int wait_result(Tcl_Interp *interp, State *state, Wait *wait, Tcl_InterpState interruption);

/* Runs a wait with a limit in ms, or 0. On TCL_OK, wait->out is the output, which belongs to the
 * caller. Otherwise the interpreter has the error of the call, or of the cancel of the interpreter,
 * which ends the wait but not a run that was admitted. */
static int
wait_for(Tcl_Interp *interp, State *state, Wait *wait, uint32_t limit)
{
    wait->queue = thread_queue();
    wait->done = false;
    wait->result = BIGIP_FAILED;
    wait->out = NULL;
    wait->error = NULL;
    bigip_call *call = bigip_call_new(limit);
    wait->call = call;
    Tcl_ThreadId helper;
    if (Tcl_CreateThread(&helper, wait_thread, wait, TCL_THREAD_STACK_DEFAULT, TCL_THREAD_JOINABLE) != TCL_OK) {
        bigip_call_free(call);
        if (limit != 0) {
            return refuse(interp, "unsupported", "bigip.tcl.thread",
                          "-timeout needs a Tcl with threads: the binding cannot start a thread for the wait");
        }
        /* With no thread, the work runs here, with no limit and no cancel. */
        wait->call = NULL;
        wait->done = true;
        wait_thread_body(wait);
        return wait_result(interp, state, wait, NULL);
    }
    /* A callback or an async handler cannot start another wait of this interpreter. */
    ++state->depth;
    int code = TCL_OK;
    Tcl_InterpState interruption = NULL;
    Tcl_MutexLock(&jobLock);
    while (!wait->done) {
        /* After a cancel, a callback waits for the event loop or the next wait: here, the cancel
         * of the interpreter would end it with no answer. */
        Job *job = code == TCL_OK ? take_job(wait->queue) : NULL;
        if (job != NULL) {
            serve_job(job);
        } else {
            /* Tcl has no wake for a cancel from another thread, so the wait looks each 10 ms. */
            Tcl_Time slice = {0, 10000};
            Tcl_ConditionWait(&wait->queue->ready, &jobLock, &slice);
        }
        if (code == TCL_OK) {
            Tcl_MutexUnlock(&jobLock);
            code = interrupted(interp);
            if (code != TCL_OK) {
                interruption = Tcl_SaveInterpState(interp, code);
                bigip_call_cancel(call);
            }
            Tcl_MutexLock(&jobLock);
        }
    }
    Tcl_MutexUnlock(&jobLock);
    int ended;
    Tcl_JoinThread(helper, &ended);
    bigip_call_free(call);
    --state->depth;
    return wait_result(interp, state, wait, interruption);
}

/* The result of a wait: the interruption of the interpreter, the error of the call, or TCL_OK. */
static int
wait_result(Tcl_Interp *interp, State *state, Wait *wait, Tcl_InterpState interruption)
{
    if (interruption != NULL) {
        free_output(wait->op, wait->out);
        wait->out = NULL;
        bigip_error_free(wait->error);
        return Tcl_RestoreInterpState(interp, interruption);
    }
    if (wait->result != BIGIP_SUCCEEDED) {
        free_output(wait->op, wait->out);
        wait->out = NULL;
        return fail(interp, state, wait->error);
    }
    return TCL_OK;
}

static int
busy(Tcl_Interp *interp, State *state)
{
    if (state->depth > 0) {
        refuse(interp, "invalid", "bigip.tcl.reentry",
               "a driver or a resolver cannot call the library while the library waits for it");
        return 1;
    }
    return 0;
}

#define PROFILE_USAGE "a profile is {fixture device}, {tmsh device}, {rest command ?verifies?}, " \
    "{ordered profile ?profile ...?} or {archive name bytes}"

/* Makes the profile value of {fixture device}, {tmsh device}, {rest command ?verifies?} or
 * {ordered profile ?profile ...?}. The caller frees it. */
static int
profile_in(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_profile **profile, int depth)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, value, &count, &parts) != TCL_OK) {
        return TCL_ERROR;
    }
    const char *kind = count > 0 ? Tcl_GetString(parts[0]) : "";
    bigip_error *error = NULL;
    bigip_result result;
    if ((strcmp(kind, "fixture") == 0 || strcmp(kind, "tmsh") == 0) && count == 2) {
        Handle *fixture = get_handle(interp, state, parts[1], FIXTURE);
        if (fixture == NULL) {
            return TCL_ERROR;
        }
        result = kind[0] == 'f' ? bigip_profile_fixture(fixture->pointer, profile, &error)
                                : bigip_profile_fixture_tmsh(fixture->pointer, profile, &error);
    } else if (strcmp(kind, "rest") == 0 && (count == 2 || count == 3)) {
        int verifies = 0;
        if (count == 3 && Tcl_GetBooleanFromObj(interp, parts[2], &verifies) != TCL_OK) {
            return TCL_ERROR;
        }
        Callback *callback = new_callback(interp, parts[1]);
        char *message = NULL;
        const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, callback, free_callback, &message);
        if (driver == NULL) {
            free_callback(callback);
            bigip_parse_error_free(message);
            return refuse(interp, "internal", "bigip.tcl.driver", "the library cannot make the driver");
        }
        bigip_rest_driver_set_verifies_tls(driver, verifies != 0);
        result = bigip_profile_driver(driver, profile, &error);
        bigip_rest_driver_free(driver);
    } else if (strcmp(kind, "ordered") == 0 && count > 1 && depth < 16) {
        /* The parts in this order. Each part stays ours, so it is freed after. */
        bigip_profile **inner = (bigip_profile **) Tcl_Alloc((size_t) (count - 1) * sizeof(bigip_profile *));
        Tcl_Size made = 0;
        int status = TCL_OK;
        for (; made < count - 1 && status == TCL_OK; ++made) {
            inner[made] = NULL;
            status = profile_in(interp, state, parts[made + 1], &inner[made], depth + 1);
        }
        result = BIGIP_SUCCEEDED;
        if (status == TCL_OK) {
            result = bigip_profile_ordered((const bigip_profile *const *) inner, (size_t) made, profile, &error);
        }
        for (Tcl_Size i = 0; i < made; ++i) {
            bigip_profile_free(inner[i]);
        }
        Tcl_Free((char *) inner);
        if (status != TCL_OK) {
            return status;
        }
    } else {
        return invalid(interp, PROFILE_USAGE);
    }
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

static int
add_profile(Tcl_Interp *interp, State *state, bigip_profiles *profiles, const char *authority, Tcl_Obj *value)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, value, &count, &parts) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    bigip_result result;
    if (count == 3 && strcmp(Tcl_GetString(parts[0]), "archive") == 0) {
        Tcl_Size length;
        const unsigned char *data = bytes_of(parts[2], &length);
        if (data == NULL) {
            return invalid(interp, "the content of an archive is bytes");
        }
        Arena arena = {0};
        bigip_bytes content = {length > 0 ? data : NULL, (size_t) length};
        result = bigip_profiles_add_archive(profiles, authority, arena_text(&arena, state, parts[1]), content, &error);
        arena_free(&arena);
    } else {
        bigip_profile *profile = NULL;
        if (profile_in(interp, state, value, &profile, 0) != TCL_OK) {
            return TCL_ERROR;
        }
        result = bigip_profiles_add(profiles, authority, profile, &error);
        bigip_profile_free(profile);
    }
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

/* open profiles providers: profiles is a dictionary from an authority to a profile; providers is a
 * dictionary with the optional keys journal and secrets. */
static int
cmd_open(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Tcl_Obj *journal = NULL, *secrets = NULL;
    if (Tcl_DictObjGet(interp, objv[1], Tcl_NewStringObj("journal", -1), &journal) != TCL_OK ||
        Tcl_DictObjGet(interp, objv[1], Tcl_NewStringObj("secrets", -1), &secrets) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_DictSearch search;
    Tcl_Obj *authority, *profile;
    int done;
    if (Tcl_DictObjFirst(interp, objv[0], &search, &authority, &profile, &done) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_profiles *profiles = bigip_profiles_new();
    int status = TCL_OK;
    Arena arena = {0};
    for (; !done && status == TCL_OK; Tcl_DictObjNext(&search, &authority, &profile, &done)) {
        status = add_profile(interp, state, profiles, arena_text(&arena, state, authority), profile);
    }
    Tcl_DictObjDone(&search);
    bigip_providers *providers = NULL;
    bigip_error *error = NULL;
    if (status == TCL_OK) {
        if (journal != NULL) {
            if (bigip_providers_journal(arena_text(&arena, state, journal), &providers, &error) != BIGIP_SUCCEEDED) {
                status = fail(interp, state, error);
            }
        } else {
            providers = bigip_providers_in_memory();
        }
    }
    if (status == TCL_OK && secrets != NULL) {
        Callback *callback = new_callback(interp, secrets);
        char *message = NULL;
        const bigip_secret_resolver *resolver = bigip_secret_resolver_new(resolve_secret, callback, free_callback, &message);
        if (resolver == NULL) {
            free_callback(callback);
            bigip_parse_error_free(message);
            status = refuse(interp, "invalid", "bigip.tcl.resolver", "the resolver failed");
        } else {
            bigip_providers_set_secrets(providers, resolver);
            bigip_secret_resolver_free(resolver);
        }
    }
    if (status == TCL_OK) {
        Wait wait = {.op = OP_OPEN, .subject = profiles, .argument = providers};
        status = wait_for(interp, state, &wait, 0);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, add_handle(state, ADAPTOR, wait.out, NULL));
        }
    }
    arena_free(&arena);
    bigip_providers_free(providers);
    bigip_profiles_free(profiles);
    return status;
}

static int
cmd_free(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    (void) interp;
    Tcl_HashEntry *entry = Tcl_FindHashEntry(&state->handles, Tcl_GetString(objv[0]));
    if (entry != NULL) {
        Handle *handle = Tcl_GetHashValue(entry);
        Tcl_DeleteHashEntry(entry);
        release(handle);
    }
    return TCL_OK;
}

static int
cmd_device(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_adaptor_device(adaptor->pointer, arena_text(&arena, state, objv[1]), &device, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, DEVICE, device, NULL));
    return TCL_OK;
}

static int
cmd_authority(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_device_authority(device->pointer)));
    return TCL_OK;
}

static int
cmd_key(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *parts[] = {objv[1], objv[2]};
    bigip_key *key = NULL;
    if (key_in(interp, state, device->pointer, Tcl_NewListObj(2, parts), &key) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, key_out(state, key));
    bigip_key_free(key);
    return TCL_OK;
}

/* load device kind keys follow whole timeout */
static int
cmd_load(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    bigip_load_options options = {0};
    int whole;
    uint32_t limit;
    if (Tcl_GetBooleanFromObj(interp, objv[4], &whole) != TCL_OK || limit_in(interp, objv[5], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    options.whole = whole != 0;
    Arena arena = {0};
    Tcl_Obj **items;
    Tcl_Size count = 0;
    int status = Tcl_ListObjGetElements(interp, objv[2], &count, &items);
    bigip_key **keys = arena_alloc(&arena, (size_t) count * sizeof(bigip_key *));
    for (Tcl_Size i = 0; status == TCL_OK && i < count; ++i) {
        status = key_in(interp, state, device->pointer, items[i], &keys[i]);
    }
    if (status == TCL_OK) {
        if (Tcl_GetCharLength(objv[1]) > 0) {
            options.kind = arena_text(&arena, state, objv[1]);
        }
        options.keys = (const bigip_key *const *) keys;
        options.key_count = (size_t) count;
        status = texts_in(interp, state, &arena, objv[3], &options.follow, &options.follow_count);
    }
    if (status == TCL_OK) {
        Wait wait = {.op = OP_LOAD, .subject = device->pointer, .argument = &options};
        status = wait_for(interp, state, &wait, limit);
        if (status == TCL_OK) {
            /* The view keeps the view of the library for `adopt -expected`. */
            Tcl_Obj *view = view_out(state, wait.out);
            put(view, "native", retained_out(wait.out));
            Tcl_SetObjResult(interp, view);
        }
    }
    for (Tcl_Size i = 0; i < count; ++i) {
        bigip_key_free(keys[i]);
    }
    arena_free(&arena);
    return status;
}

static int
cmd_transaction(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const char *id = Tcl_GetCharLength(objv[1]) > 0 ? arena_text(&arena, state, objv[1]) : NULL;
    bigip_result result = bigip_device_transaction(device->pointer, id, &tx, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

static int
cmd_restore(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_restore(device->pointer, arena_text(&arena, state, objv[1]), &tx, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

/* The keys of a list, made by the device. The caller frees each one. */
static int
keys_in(Tcl_Interp *interp, State *state, Arena *arena, const bigip_device *device, Tcl_Obj *list,
        bigip_key ***keys, Tcl_Size *count)
{
    Tcl_Obj **items;
    *count = 0;
    if (Tcl_ListObjGetElements(interp, list, count, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    *keys = arena_alloc(arena, (size_t) *count * sizeof(bigip_key *));
    for (Tcl_Size i = 0; i < *count; ++i) {
        if (key_in(interp, state, device, items[i], &(*keys)[i]) != TCL_OK) {
            return TCL_ERROR;
        }
    }
    return TCL_OK;
}

static void
keys_free(bigip_key **keys, Tcl_Size count)
{
    for (Tcl_Size i = 0; keys != NULL && i < count; ++i) {
        bigip_key_free(keys[i]);
    }
}

/* adopt device keys owner managed actor approval expected timeout, and
 * relinquish device keys owner actor approval timeout */
static int
ownership(Tcl_Interp *interp, State *state, Handle *device, Operation op, Tcl_Obj *const objv[])
{
    uint32_t limit;
    Tcl_Obj *timeout = op == OP_ADOPT ? objv[7] : objv[5];
    if (limit_in(interp, timeout, &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Ownership ownership = {0};
    Retained *expected = NULL;
    bigip_key **keys = NULL;
    Tcl_Size count = 0;
    int status = keys_in(interp, state, &arena, device->pointer, objv[1], &keys, &count);
    ownership.keys = (const bigip_key *const *) keys;
    ownership.count = (size_t) count;
    ownership.adoption.owner = arena_text(&arena, state, objv[2]);
    if (op == OP_ADOPT) {
        ownership.adoption.actor = arena_text(&arena, state, objv[4]);
        ownership.adoption.approval = arena_text(&arena, state, objv[5]);
        if (status == TCL_OK) {
            status = texts_in(interp, state, &arena, objv[3], &ownership.adoption.managed,
                              &ownership.adoption.managed_count);
        }
        if (status == TCL_OK) {
            status = retained_in(interp, objv[6], &expected);
            ownership.adoption.expected = expected != NULL ? expected->view : NULL;
        }
    } else {
        ownership.adoption.actor = arena_text(&arena, state, objv[3]);
        ownership.adoption.approval = arena_text(&arena, state, objv[4]);
    }
    if (status == TCL_OK) {
        Wait wait = {.op = op, .subject = device->pointer, .argument = &ownership};
        status = wait_for(interp, state, &wait, limit);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, claims_out(state, wait.out, false));
            bigip_claims_free(wait.out);
        }
    }
    retained_release(expected);
    keys_free(keys, count);
    arena_free(&arena);
    return status;
}

static int
cmd_adopt(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    return ownership(interp, state, device, OP_ADOPT, objv);
}

static int
cmd_relinquish(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    return ownership(interp, state, device, OP_RELINQUISH, objv);
}

/* The claim of each key, or an empty value. It reads the journal only. */
static int
cmd_claims(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_key **keys = NULL;
    Tcl_Size count = 0;
    int status = keys_in(interp, state, &arena, device->pointer, objv[1], &keys, &count);
    if (status == TCL_OK) {
        bigip_claims *claims = NULL;
        bigip_error *error = NULL;
        if (bigip_device_claims(device->pointer, (const bigip_key *const *) keys, (size_t) count, &claims, &error)
            != BIGIP_SUCCEEDED) {
            status = fail(interp, state, error);
        } else {
            Tcl_SetObjResult(interp, claims_out(state, claims, true));
            bigip_claims_free(claims);
        }
    }
    keys_free(keys, count);
    arena_free(&arena);
    return status;
}

static int
cmd_set_owner(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_error *error = NULL;
    bigip_result result = bigip_transaction_set_owner(tx->pointer, arena_text(&arena, state, objv[1]), &error);
    arena_free(&arena);
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

static int
cmd_request_id(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_transaction_request_id(tx->pointer)));
    return TCL_OK;
}

/* The transaction, its key and its path, for an edit. */
typedef struct {
    Handle *tx;
    bigip_key *key;
    const char *const *path;
    size_t path_count;
    Arena arena;
} Edit;

static int
edit_begin(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Tcl_Obj *path, Edit *edit)
{
    memset(edit, 0, sizeof *edit);
    edit->tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (edit->tx == NULL || key_in(interp, state, edit->tx->parent->pointer, objv[1], &edit->key) != TCL_OK) {
        return TCL_ERROR;
    }
    if (path != NULL && texts_in(interp, state, &edit->arena, path, &edit->path, &edit->path_count) != TCL_OK) {
        return TCL_ERROR;
    }
    return TCL_OK;
}

static int
edit_end(Tcl_Interp *interp, State *state, Edit *edit, int status, bigip_result result, bigip_error *error)
{
    bigip_key_free(edit->key);
    arena_free(&edit->arena);
    if (status != TCL_OK) {
        bigip_error_free(error);
        return status;
    }
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

static int
cmd_set(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, objv[2], &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    bigip_data value;
    if (status == TCL_OK) {
        status = value_in(interp, state, &edit.arena, objv[3], &value, NULL);
    }
    if (status == TCL_OK && value.type == BIGIP_DATA_NONE) {
        status = invalid(interp, "a null is not a value: use clear to give the field its default");
    }
    if (status == TCL_OK) {
        result = bigip_transaction_set(edit.tx->pointer, edit.key, edit.path, edit.path_count, &value, &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

static int
cmd_clear(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, objv[2], &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    if (status == TCL_OK) {
        result = bigip_transaction_clear(edit.tx->pointer, edit.key, edit.path, edit.path_count, &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

static int
cmd_pending(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, objv[2], &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    if (status == TCL_OK) {
        result = bigip_transaction_pending(edit.tx->pointer, edit.key, edit.path, edit.path_count,
                                           arena_text(&edit.arena, state, objv[3]), &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

/* The fields of a dictionary, for an add and a converge. */
static int
fields_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *dict, bigip_field_value **fields, size_t *count)
{
    Tcl_Size size;
    if (Tcl_DictObjSize(interp, dict, &size) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_field_value *result = arena_alloc(arena, (size_t) size * sizeof(bigip_field_value));
    Tcl_DictSearch search;
    Tcl_Obj *name, *value;
    int done;
    Tcl_DictObjFirst(interp, dict, &search, &name, &value, &done);
    int status = TCL_OK;
    for (size_t i = 0; !done && status == TCL_OK; ++i, Tcl_DictObjNext(&search, &name, &value, &done)) {
        result[i].name = arena_text(arena, state, name);
        status = value_in(interp, state, arena, value, &result[i].value, &result[i].pending);
    }
    Tcl_DictObjDone(&search);
    *fields = result;
    *count = (size_t) size;
    return status;
}

static int
cmd_add(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, NULL, &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    bigip_field_value *fields = NULL;
    size_t count = 0;
    if (status == TCL_OK) {
        status = fields_in(interp, state, &edit.arena, objv[2], &fields, &count);
    }
    if (status == TCL_OK) {
        result = bigip_transaction_add(edit.tx->pointer, edit.key, fields, count, &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

static int
cmd_delete(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, NULL, &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    if (status == TCL_OK) {
        result = bigip_transaction_delete(edit.tx->pointer, edit.key, &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

/* activation tx key mode: copy or in-place, for an owner that traffic uses. */
static int
cmd_activation(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, NULL, &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    if (status == TCL_OK) {
        result = bigip_transaction_activation(edit.tx->pointer, edit.key, arena_text(&edit.arena, state, objv[2]),
                                              &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

/* converge tx key desired managed hasManaged */
static int
cmd_converge(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, NULL, &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    bigip_field_value *fields = NULL;
    size_t count = 0;
    const char *const *managed = NULL;
    size_t managed_count = 0;
    int has_managed = 0;
    if (status == TCL_OK) {
        status = fields_in(interp, state, &edit.arena, objv[2], &fields, &count);
    }
    if (status == TCL_OK) {
        status = Tcl_GetBooleanFromObj(interp, objv[4], &has_managed);
    }
    if (status == TCL_OK && has_managed) {
        status = texts_in(interp, state, &edit.arena, objv[3], &managed, &managed_count);
    }
    if (status == TCL_OK) {
        result = bigip_transaction_converge(edit.tx->pointer, edit.key, fields, count,
                                            has_managed ? managed : NULL, managed_count, &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

/* secret tx key path secret source version: an empty source or version is none. */
static int
cmd_secret(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Edit edit;
    int status = edit_begin(interp, state, objv, objv[2], &edit);
    bigip_result result = BIGIP_FAILED;
    bigip_error *error = NULL;
    if (status == TCL_OK) {
        bigip_secret_token token = {
            arena_text(&edit.arena, state, objv[3]),
            Tcl_GetCharLength(objv[4]) > 0 ? arena_text(&edit.arena, state, objv[4]) : NULL,
            Tcl_GetCharLength(objv[5]) > 0 ? arena_text(&edit.arena, state, objv[5]) : NULL,
        };
        result = bigip_transaction_secret(edit.tx->pointer, edit.key, edit.path, edit.path_count, &token, &error);
    }
    return edit_end(interp, state, &edit, status, result, error);
}

static int
cmd_stored(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    char *stored = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_stored(tx->pointer, &stored, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, new_text(state, stored));
    bigip_text_free(stored);
    return TCL_OK;
}

static int
cmd_tx_load(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    uint32_t limit;
    if (tx == NULL || busy(interp, state) || limit_in(interp, objv[1], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_TX_LOAD, .subject = tx->pointer};
    return wait_for(interp, state, &wait, limit);
}

static int
cmd_preview(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_preview *preview = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_preview(tx->pointer, &preview, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, preview_out(state, preview));
    bigip_preview_free(preview);
    return TCL_OK;
}

static int
cmd_check(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_errors *errors = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_check(tx->pointer, &errors, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_Obj *problems = Tcl_NewListObj(0, NULL);
    size_t count = bigip_errors_count(errors);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, problems, error_value(state, bigip_errors_at(errors, i)));
    }
    bigip_errors_free(errors);
    Tcl_SetObjResult(interp, problems);
    return TCL_OK;
}

static int
cmd_qualify(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    uint32_t limit;
    if (tx == NULL || busy(interp, state) || limit_in(interp, objv[1], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_QUALIFY, .subject = tx->pointer};
    if (wait_for(interp, state, &wait, limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, preview_out(state, wait.out));
    bigip_preview_free(wait.out);
    return TCL_OK;
}

/* Accepts or forbids the steps of a transaction that have no inverse. */
static int
tx_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], bool accept)
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    bigip_result result = accept ? bigip_transaction_accept_irreversible(tx->pointer, &error)
                                 : bigip_transaction_forbid_irreversible(tx->pointer, &error);
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

static int
cmd_accept_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return tx_irreversible(interp, state, objv, true);
}

static int
cmd_forbid_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return tx_irreversible(interp, state, objv, false);
}

/* Accepts an ordered plan: a change that no single driver carries runs as the groups of the
 * preview, each in its own native transaction. */
static int
cmd_accept_ordered(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    return bigip_transaction_accept_ordered(tx->pointer, &error) == BIGIP_SUCCEEDED ? TCL_OK
                                                                                    : fail(interp, state, error);
}

/* hold_limit transaction seconds: how long a prepared transaction waits for the program before it
 * aborts. */
static int
cmd_hold_limit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    Tcl_WideInt seconds;
    if (Tcl_GetWideIntFromObj(NULL, objv[1], &seconds) != TCL_OK || seconds < 0) {
        return invalid(interp, "a hold limit is a number of seconds from 0");
    }
    bigip_error *error = NULL;
    bigip_result result = bigip_transaction_set_hold_limit(tx->pointer, (uint64_t) seconds, &error);
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

/* A wait of a transaction, a prepared transaction, a run or an outcome that gives a handle. */
static int
handle_wait(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Type from, Operation op, Type to)
{
    Handle *handle = get_handle(interp, state, objv[0], from);
    uint32_t limit;
    if (handle == NULL || busy(interp, state) || limit_in(interp, objv[1], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Wait wait = {.op = op, .subject = handle->pointer};
    if (wait_for(interp, state, &wait, limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, add_handle(state, to, wait.out, NULL));
    return TCL_OK;
}

static int
cmd_submit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, TRANSACTION, OP_SUBMIT, RUN);
}

static int
cmd_prepare(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, TRANSACTION, OP_PREPARE, PREPARED);
}

static int
cmd_commit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, TRANSACTION, OP_COMMIT, OUTCOME);
}

static int
cmd_tx_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_run *run = NULL;
    if (bigip_transaction_run(tx->pointer, &run)) {
        Tcl_SetObjResult(interp, add_handle(state, RUN, run, NULL));
    }
    return TCL_OK;
}

static int
cmd_run_id(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *run = get_handle(interp, state, objv[0], RUN);
    if (run == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_run_id(run->pointer)));
    return TCL_OK;
}

/* A wait of a run or a prepared transaction that gives a status. */
static int
run_status(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Type from, Operation op)
{
    Handle *handle = get_handle(interp, state, objv[0], from);
    if (handle == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Wait wait = {.op = op, .subject = handle->pointer};
    if (wait_for(interp, state, &wait, 0) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, status_out(state, wait.out));
    bigip_run_status_free(wait.out);
    return TCL_OK;
}

static int
cmd_run_status(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return run_status(interp, state, objv, RUN, OP_RUN_STATUS);
}

static int
cmd_run_stop(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return run_status(interp, state, objv, RUN, OP_RUN_STOP);
}

static int
cmd_prepared_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *prepared = get_handle(interp, state, objv[0], PREPARED);
    if (prepared == NULL) {
        return TCL_ERROR;
    }
    bigip_run *run = NULL;
    if (!bigip_prepared_run(prepared->pointer, &run)) {
        return refuse(interp, "internal", "bigip.tcl.handle", "the prepared transaction has no run");
    }
    Tcl_SetObjResult(interp, add_handle(state, RUN, run, NULL));
    return TCL_OK;
}

static int
cmd_prepared_preview(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *prepared = get_handle(interp, state, objv[0], PREPARED);
    if (prepared == NULL) {
        return TCL_ERROR;
    }
    bigip_preview *preview = NULL;
    if (!bigip_prepared_preview(prepared->pointer, &preview)) {
        return refuse(interp, "internal", "bigip.tcl.handle", "the prepared transaction has no preview");
    }
    Tcl_SetObjResult(interp, preview_out(state, preview));
    bigip_preview_free(preview);
    return TCL_OK;
}

static int
cmd_prepared_commit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, PREPARED, OP_PREPARED_COMMIT, OUTCOME);
}

static int
cmd_prepared_stop(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return run_status(interp, state, objv, PREPARED, OP_PREPARED_STOP);
}

static int
cmd_run_outcome(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, RUN, OP_RUN_OUTCOME, OUTCOME);
}

static int
cmd_committed(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, Tcl_NewBooleanObj(bigip_outcome_committed(outcome->pointer)));
    return TCL_OK;
}

static int
cmd_attempt(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_outcome_attempt(outcome->pointer)));
    return TCL_OK;
}

static int
cmd_outcome_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_run *run = NULL;
    if (bigip_outcome_run(outcome->pointer, &run)) {
        Tcl_SetObjResult(interp, add_handle(state, RUN, run, NULL));
    }
    return TCL_OK;
}

static int
cmd_outcome_accept_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_outcome_accept_irreversible(outcome->pointer);
    return TCL_OK;
}

static int
cmd_outcome_accept_ordered(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_outcome_accept_ordered(outcome->pointer);
    return TCL_OK;
}

static int
cmd_outcome_forbid_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_outcome_forbid_irreversible(outcome->pointer);
    return TCL_OK;
}

static int
cmd_revert(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, OUTCOME, OP_REVERT, OUTCOME);
}

static int
cmd_adaptor_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Wait wait = {.op = OP_ADAPTOR_RUN, .subject = adaptor->pointer, .argument = arena_text(&arena, state, objv[1])};
    int status = wait_for(interp, state, &wait, 0);
    arena_free(&arena);
    if (status != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, add_handle(state, RUN, wait.out, NULL));
    return TCL_OK;
}

static int
cmd_recover(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_RECOVER, .subject = adaptor->pointer};
    if (wait_for(interp, state, &wait, 0) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_run_statuses *statuses = wait.out;
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    size_t count = bigip_run_statuses_count(statuses);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, list, status_out(state, bigip_run_statuses_at(statuses, i)));
    }
    bigip_run_statuses_free(statuses);
    Tcl_SetObjResult(interp, list);
    return TCL_OK;
}

/* The fixture device, for tests. fixture pool members: members is a dictionary from a member to
 * its ratio. */
static int
cmd_fixture(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Tcl_Size size;
    if (Tcl_DictObjSize(interp, objv[1], &size) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_fixture_member *members = arena_alloc(&arena, (size_t) size * sizeof(bigip_fixture_member));
    Tcl_DictSearch search;
    Tcl_Obj *name, *ratio;
    int done, status = TCL_OK;
    Tcl_DictObjFirst(interp, objv[1], &search, &name, &ratio, &done);
    for (size_t i = 0; !done && status == TCL_OK; ++i, Tcl_DictObjNext(&search, &name, &ratio, &done)) {
        Tcl_WideInt value;
        status = Tcl_GetWideIntFromObj(interp, ratio, &value);
        members[i].name = arena_text(&arena, state, name);
        members[i].ratio = (int64_t) value;
    }
    Tcl_DictObjDone(&search);
    if (status == TCL_OK) {
        bigip_fixture_device *device = NULL;
        bigip_error *error = NULL;
        if (bigip_fixture_device_pool(arena_text(&arena, state, objv[0]), members, (size_t) size, &device, &error) ==
            BIGIP_SUCCEEDED) {
            Tcl_SetObjResult(interp, add_handle(state, FIXTURE, device, NULL));
        } else {
            status = fail(interp, state, error);
        }
    }
    arena_free(&arena);
    return status;
}

static int
cmd_fixture_verified(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    bigip_fixture_device *copy = bigip_fixture_device_verified(fixture->pointer);
    if (copy == NULL) {
        return refuse(interp, "internal", "bigip.tcl.fixture", "the fixture has no verified copy");
    }
    Tcl_SetObjResult(interp, add_handle(state, FIXTURE, copy, NULL));
    return TCL_OK;
}

static int
cmd_fixture_monitor(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    Tcl_WideInt interval;
    if (fixture == NULL || Tcl_GetWideIntFromObj(interp, objv[2], &interval) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bool added = bigip_fixture_device_add_monitor(fixture->pointer, arena_text(&arena, state, objv[1]), interval);
    arena_free(&arena);
    return added ? TCL_OK : invalid(interp, "the fixture cannot add the monitor");
}

static int
cmd_fixture_portal(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bool added = bigip_fixture_device_add_portal(fixture->pointer, arena_text(&arena, state, objv[1]));
    arena_free(&arena);
    return added ? TCL_OK : invalid(interp, "the fixture cannot add the portal");
}

/* fixture_serve fixture virtual profile: adds a virtual server that uses the profile. */
static int
cmd_fixture_serve(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bool served = bigip_fixture_device_serve(fixture->pointer, arena_text(&arena, state, objv[1]),
                                             arena_text(&arena, state, objv[2]));
    arena_free(&arena);
    return served ? TCL_OK : invalid(interp, "the fixture cannot add the virtual server");
}

/* fixture_virtual_profiles fixture virtual: the number of profiles of a virtual server. */
static int
cmd_fixture_virtual_profiles(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    size_t count = bigip_fixture_device_virtual_profiles(fixture->pointer, arena_text(&arena, state, objv[1]));
    arena_free(&arena);
    Tcl_SetObjResult(interp, Tcl_NewWideIntObj((Tcl_WideInt) count));
    return TCL_OK;
}

static int
cmd_fixture_ratio(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    int64_t ratio = 0;
    bool found = bigip_fixture_device_ratio(fixture->pointer, arena_text(&arena, state, objv[1]),
                                            arena_text(&arena, state, objv[2]), &ratio);
    arena_free(&arena);
    if (!found) {
        return refuse(interp, "not-found", "bigip.tcl.fixture", "the fixture has no such member");
    }
    Tcl_SetObjResult(interp, Tcl_NewWideIntObj((Tcl_WideInt) ratio));
    return TCL_OK;
}

static int
cmd_fixture_password(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bool has = bigip_fixture_device_has_password(fixture->pointer, arena_text(&arena, state, objv[1]));
    arena_free(&arena);
    Tcl_SetObjResult(interp, Tcl_NewBooleanObj(has));
    return TCL_OK;
}

static int
cmd_fixture_counts(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *counts = Tcl_NewDictObj();
    put(counts, "commits", Tcl_NewWideIntObj((Tcl_WideInt) bigip_fixture_device_commits(fixture->pointer)));
    put(counts, "writes", Tcl_NewWideIntObj((Tcl_WideInt) bigip_fixture_device_writes(fixture->pointer)));
    put(counts, "locks", Tcl_NewWideIntObj((Tcl_WideInt) bigip_fixture_device_locks(fixture->pointer)));
    Tcl_SetObjResult(interp, counts);
    return TCL_OK;
}

/* fixture_answer fixture request: gives the request to the fixture, which writes the answer of the
 * driver call in progress. */
static int
cmd_fixture_answer(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    if (state->pending.answer == NULL || state->pending.used) {
        return invalid(interp, "a fixture answers one time, in the command of a driver that the library calls");
    }
    Tcl_Obj *method, *target, *headers, *body;
    Tcl_Obj *names[] = {Tcl_NewStringObj("method", -1), Tcl_NewStringObj("target", -1),
                        Tcl_NewStringObj("headers", -1), Tcl_NewStringObj("body", -1)};
    Tcl_Obj **values[] = {&method, &target, &headers, &body};
    for (int i = 0; i < 4; ++i) {
        Tcl_IncrRefCount(names[i]);
        int status = Tcl_DictObjGet(interp, objv[1], names[i], values[i]);
        Tcl_DecrRefCount(names[i]);
        if (status != TCL_OK) {
            return TCL_ERROR;
        }
        if (*values[i] == NULL) {
            return invalid(interp, "a request has a method, a target, headers and a body");
        }
    }
    Tcl_Obj **items;
    Tcl_Size count, length;
    if (Tcl_ListObjGetElements(interp, headers, &count, &items) != TCL_OK || count % 2) {
        return invalid(interp, "the headers are a list of names and values");
    }
    const unsigned char *data = bytes_of(body, &length);
    if (data == NULL) {
        return invalid(interp, "the body is bytes");
    }
    Arena arena = {0};
    bigip_rest_header *list = arena_alloc(&arena, (size_t) (count / 2) * sizeof(bigip_rest_header));
    for (Tcl_Size i = 0; i < count; i += 2) {
        const char *name = arena_text(&arena, state, items[i]);
        const char *value = arena_text(&arena, state, items[i + 1]);
        list[i / 2].name = (bigip_bytes) {(const uint8_t *) name, strlen(name)};
        list[i / 2].value = (bigip_bytes) {(const uint8_t *) value, strlen(value)};
    }
    bigip_rest_message message = {
        arena_text(&arena, state, method), arena_text(&arena, state, target), list, (size_t) (count / 2),
        {length > 0 ? data : NULL, (size_t) length},
    };
    state->pending.used = true;
    state->pending.ok = bigip_fixture_device_answer(fixture->pointer, &message, state->pending.answer);
    arena_free(&arena);
    return TCL_OK;
}

/* The error of a record from another process: the command fails with it. */
static int
cmd_raise(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    bigip_error *error = bigip_error_from_record(arena_text(&arena, state, objv[0]));
    arena_free(&arena);
    if (error == NULL) {
        return invalid(interp, "the text is not the record of an error");
    }
    return fail(interp, state, error);
}

typedef struct {
    const char *name;
    Subcommand *function;
    int argc;
    const char *usage;
} Entry;

static const Entry ENTRIES[] = {
    {"open", cmd_open, 2, "profiles providers"},
    {"free", cmd_free, 1, "handle"},
    {"device", cmd_device, 2, "adaptor authority"},
    {"authority", cmd_authority, 1, "device"},
    {"key", cmd_key, 3, "device kind path"},
    {"load", cmd_load, 6, "device kind keys follow whole timeout"},
    {"transaction", cmd_transaction, 2, "device requestId"},
    {"restore", cmd_restore, 2, "device stored"},
    {"adopt", cmd_adopt, 8, "device keys owner managed actor approval expected timeout"},
    {"claims", cmd_claims, 2, "device keys"},
    {"relinquish", cmd_relinquish, 6, "device keys owner actor approval timeout"},
    {"set_owner", cmd_set_owner, 2, "transaction owner"},
    {"request_id", cmd_request_id, 1, "transaction"},
    {"set", cmd_set, 4, "transaction key path value"},
    {"clear", cmd_clear, 3, "transaction key path"},
    {"pending", cmd_pending, 4, "transaction key path source"},
    {"add", cmd_add, 3, "transaction key fields"},
    {"delete", cmd_delete, 2, "transaction key"},
    {"activation", cmd_activation, 3, "transaction key mode"},
    {"converge", cmd_converge, 5, "transaction key desired managed hasManaged"},
    {"secret", cmd_secret, 6, "transaction key path secret source version"},
    {"stored", cmd_stored, 1, "transaction"},
    {"tx_load", cmd_tx_load, 2, "transaction timeout"},
    {"preview", cmd_preview, 1, "transaction"},
    {"check", cmd_check, 1, "transaction"},
    {"accept_irreversible", cmd_accept_irreversible, 1, "transaction"},
    {"forbid_irreversible", cmd_forbid_irreversible, 1, "transaction"},
    {"accept_ordered", cmd_accept_ordered, 1, "transaction"},
    {"hold_limit", cmd_hold_limit, 2, "transaction seconds"},
    {"qualify", cmd_qualify, 2, "transaction timeout"},
    {"submit", cmd_submit, 2, "transaction timeout"},
    {"commit", cmd_commit, 2, "transaction timeout"},
    {"prepare", cmd_prepare, 2, "transaction timeout"},
    {"tx_run", cmd_tx_run, 1, "transaction"},
    {"prepared_run", cmd_prepared_run, 1, "prepared"},
    {"prepared_preview", cmd_prepared_preview, 1, "prepared"},
    {"prepared_commit", cmd_prepared_commit, 2, "prepared timeout"},
    {"prepared_stop", cmd_prepared_stop, 1, "prepared"},
    {"run_id", cmd_run_id, 1, "run"},
    {"run_status", cmd_run_status, 1, "run"},
    {"run_stop", cmd_run_stop, 1, "run"},
    {"run_outcome", cmd_run_outcome, 2, "run timeout"},
    {"committed", cmd_committed, 1, "outcome"},
    {"attempt", cmd_attempt, 1, "outcome"},
    {"outcome_run", cmd_outcome_run, 1, "outcome"},
    {"outcome_accept_irreversible", cmd_outcome_accept_irreversible, 1, "outcome"},
    {"outcome_forbid_irreversible", cmd_outcome_forbid_irreversible, 1, "outcome"},
    {"outcome_accept_ordered", cmd_outcome_accept_ordered, 1, "outcome"},
    {"revert", cmd_revert, 2, "outcome timeout"},
    {"adaptor_run", cmd_adaptor_run, 2, "adaptor id"},
    {"recover", cmd_recover, 1, "adaptor"},
    {"fixture", cmd_fixture, 2, "pool members"},
    {"fixture_verified", cmd_fixture_verified, 1, "fixture"},
    {"fixture_monitor", cmd_fixture_monitor, 3, "fixture name interval"},
    {"fixture_portal", cmd_fixture_portal, 2, "fixture profile"},
    {"fixture_serve", cmd_fixture_serve, 3, "fixture virtual profile"},
    {"fixture_virtual_profiles", cmd_fixture_virtual_profiles, 2, "fixture virtual"},
    {"fixture_ratio", cmd_fixture_ratio, 3, "fixture pool member"},
    {"fixture_password", cmd_fixture_password, 2, "fixture monitor"},
    {"fixture_counts", cmd_fixture_counts, 1, "fixture"},
    {"fixture_answer", cmd_fixture_answer, 2, "fixture request"},
    {"raise", cmd_raise, 1, "record"},
    {NULL, NULL, 0, NULL},
};

static int
front(ClientData data, Tcl_Interp *interp, Tcl_Size objc, Tcl_Obj *const objv[])
{
    (void) data;
    if (objc < 2) {
        Tcl_WrongNumArgs(interp, 1, objv, "operation ?arg ...?");
        return TCL_ERROR;
    }
    State *state = Tcl_GetAssocData(interp, STATE_KEY, NULL);
    int index;
    if (state == NULL ||
        Tcl_GetIndexFromObjStruct(interp, objv[1], ENTRIES, sizeof(Entry), "operation", 0, &index) != TCL_OK) {
        return TCL_ERROR;
    }
    const Entry *entry = &ENTRIES[index];
    if (objc - 2 != entry->argc) {
        Tcl_WrongNumArgs(interp, 2, objv, entry->usage);
        return TCL_ERROR;
    }
    return entry->function(interp, state, objv + 2);
}

int
Bigipfront_Init(Tcl_Interp *interp)
{
    State *state = (State *) Tcl_Alloc(sizeof(State));
    memset(state, 0, sizeof *state);
    Tcl_InitHashTable(&state->handles, TCL_STRING_KEYS);
    state->utf8 = Tcl_GetEncoding(interp, "utf-8");
    if (state->utf8 == NULL) {
        Tcl_DeleteHashTable(&state->handles);
        Tcl_Free((char *) state);
        return TCL_ERROR;
    }
    Tcl_SetAssocData(interp, STATE_KEY, delete_state, state);
#if TCL_MAJOR_VERSION >= 9
    Tcl_CreateObjCommand2(interp, "::bigip::_front", front, NULL, NULL);
#else
    Tcl_CreateObjCommand(interp, "::bigip::_front", front, NULL, NULL);
#endif
    return TCL_OK;
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The queue of callbacks of each thread, and the waits that run them. */

#include "internal.h"

/* Callbacks of the program. A callback runs only on the thread of its interpreter. A thread of the
 * library gives it to the queue of that thread, and waits: the thread runs it in a wait of this
 * module, or in its event loop. */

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

/* With jobLock. Refuse a callback belonging to the cancelled wait so its
 * worker can return and join. Leave other calls' jobs on the queue. */
static bool
refuse_worker_job(Queue *queue, Tcl_ThreadId worker)
{
    Job *prior = NULL;
    for (Job *job = queue->head; job != NULL; prior = job, job = job->next) {
        if (job->sender != worker) continue;
        if (prior == NULL) {
            queue->head = job->next;
        } else {
            prior->next = job->next;
        }
        if (queue->tail == job) queue->tail = prior;
        job->result = false;
        job->done = true;
        Tcl_ConditionNotify(&job->ready);
        return true;
    }
    return false;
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
bool
run_job(Job *job)
{
    if (Tcl_GetCurrentThread() == job->callback->thread) {
        return job_here(job);
    }
    job->sender = Tcl_GetCurrentThread();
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

Callback *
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
void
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

/* The limit of a wait, in ms, or 0 for none. */
int
limit_in(Tcl_Interp *interp, Tcl_Obj *value, uint32_t *limit)
{
    Tcl_WideInt ms;
    if (Tcl_GetWideIntFromObj(NULL, value, &ms) != TCL_OK || ms < 0 || ms > UINT32_MAX) {
        return invalid(interp, "-timeout takes a number of milliseconds from 0");
    }
    *limit = (uint32_t) ms;
    return TCL_OK;
}

int
unsigned_in(Tcl_Interp *interp, Tcl_Obj *value, uint64_t *number, const char *message)
{
#if TCL_MAJOR_VERSION >= 9
    Tcl_WideUInt parsed;
    if (Tcl_GetWideUIntFromObj(NULL, value, &parsed) != TCL_OK) {
        return invalid(interp, message);
    }
#else
    double sign;
    Tcl_WideInt parsed;
    /* Tcl can represent a wide unsigned integer in the bits of a signed
     * value. Check the original sign before taking those bits. */
    if (Tcl_GetDoubleFromObj(NULL, value, &sign) != TCL_OK || sign < 0 ||
        Tcl_GetWideIntFromObj(NULL, value, &parsed) != TCL_OK) {
        return invalid(interp, message);
    }
#endif
    *number = (uint64_t) parsed;
    return TCL_OK;
}

/* Waits. A thread of this module makes the call of the library. The thread of the interpreter runs
 * the callbacks of its queue until the call returns. */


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
    case OP_DOWNLOAD_ENCRYPTED_UCS: {
        const UcsDownload *input = wait->argument;
        wait->result = bigip_device_download_encrypted_ucs(wait->subject, &input->request, input->max_bytes,
            &input->writer, call, (bigip_ucs_receipt **) out, error);
        break;
    }
    case OP_LOAD: {
        Load request = *(const Load *) wait->argument;
        request.options.call = call;
        wait->result = bigip_device_load_kept(wait->subject, &request.options, request.max_age_ms,
                                               (bigip_view **) out, error);
        break;
    }
    case OP_PRESENT_COPY: {
        PresentCopy *copy = (PresentCopy *) ckalloc(sizeof *copy);
        *copy = (PresentCopy) {0};
        *out = copy;
        wait->result = bigip_device_present_copy(wait->subject, wait->argument, call, &copy->key, &copy->version, error);
        break;
    }
    case OP_NAMES: {
        const Names *names = wait->argument;
        wait->result = bigip_device_names_kept(wait->subject, names->kind, names->max_age_ms, call,
                                               (bigip_keys **) out, error);
        break;
    }
    case OP_STATISTICS: {
        const Statistics *statistics = wait->argument;
        wait->result = bigip_device_statistics(wait->subject, statistics->view, statistics->kind, call,
                                              (char **) out, error);
        break;
    }
    case OP_PERSISTENCE_COUNT:
        wait->result = bigip_device_persistence_count(wait->subject, wait->argument, call, (char **) out, error);
        break;
    case OP_BASH_CAPABILITIES:
        wait->result = bigip_bash_driver_capabilities(wait->subject, wait->argument, call, (char **) out, error);
        break;
    case OP_INVENTORY_SNAPSHOT: {
        const InventoryInput *input = wait->argument;
        wait->result = bigip_driver_inventory_snapshot_rest(wait->subject, input->providers, input->requests,
            input->count, call, (bigip_inventory_snapshot **)out, error);
        break;
    }
    case OP_INVENTORY_SET: {
        const InventoryInput *input = wait->argument;
        wait->result = bigip_driver_inventory_set(wait->subject, input->providers, input->requests,
            input->count, call, (bigip_inventory_set **)out, error);
        break;
    }
    case OP_INVENTORY_SET_REFRESH: {
        const InventoryRefreshInput *input = wait->argument;
        wait->result = bigip_inventory_set_refresh(wait->subject, input->scopes, input->count, call, error);
        break;
    }
    case OP_INVENTORY_SET_SNAPSHOT:
        wait->result = bigip_inventory_set_snapshot(wait->subject, call,
            (bigip_inventory_snapshot **)out, error);
        break;
    case OP_INVENTORY_SCAN:
        wait->result = bigip_inventory_snapshot_scan(wait->subject, wait->argument, call,
            (bigip_inventory_scan **)out, error);
        break;
    case OP_INVENTORY_SEARCH:
        wait->result = bigip_inventory_snapshot_search(wait->subject, wait->argument, call,
            (bigip_inventory_scan **)out, error);
        break;
    case OP_INVENTORY_PAGE: {
        const InventoryPageInput *input = wait->argument;
        wait->result = bigip_inventory_scan_page(wait->subject, input->limit, input->after, call,
            (bigip_inventory_page **)out, error);
        break;
    }
    case OP_INVOKE: {
        const Invocation *invocation = wait->argument;
        wait->result = bigip_driver_invoke(wait->subject, invocation->providers, invocation->request, call,
                                           (char **) out, error);
        break;
    }
    case OP_INVOKE_DRIVERS: {
        const Invocation *invocation = wait->argument;
        wait->result = bigip_drivers_invoke(wait->subject, invocation->providers, invocation->request, call,
                                            (char **) out, error);
        break;
    }
    case OP_HTTP_PROBE:
        wait->result = bigip_http_probe_observe(wait->argument, (bigip_http_probe_evidence **) out, error);
        break;
    case OP_TLS_HANDSHAKE: {
        const TlsProbe *probe = wait->argument;
        wait->result = bigip_tls_probe_handshake(probe->endpoint, probe->name, probe->sni, probe->roots,
                                                 probe->timeout, (bigip_tls_handshake **) out, error);
        break;
    }
    case OP_TX_LOAD:
        wait->result = bigip_transaction_load(wait->subject, call, error);
        break;
    case OP_TX_COMPARE:
        wait->result = bigip_transaction_compare(wait->subject, call, error);
        break;
    case OP_FAST_RENDER:
        wait->result = bigip_device_fast_render(wait->subject, wait->argument, call,
                                                (bigip_fast_application **) out, error);
        break;
    case OP_TEMPORARY_FILES:
        wait->result = bigip_run_temporary_files(wait->subject, call, (bigip_temporary_files **) out, error);
        break;
    case OP_ONBOARDING_EXTENSION:
        wait->result = bigip_device_onboarding_extension(wait->subject, call, (char **) out, error);
        break;
    case OP_ONBOARDING_PREVIEW:
        wait->result = bigip_device_onboarding_preview(wait->subject, wait->argument, call, (char **) out, error);
        break;
    case OP_ONBOARDING_CHANGES:
        wait->result = bigip_device_onboarding_changes(wait->subject, wait->argument, call, (char **) out, error);
        break;
    case OP_ONBOARDING_TASK:
        wait->result = bigip_device_onboarding_task(wait->subject, wait->argument, call, (char **) out, error);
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
    case OP_DOWNLOAD_ENCRYPTED_UCS: bigip_ucs_receipt_free(out); break;
    case OP_LOAD: bigip_view_free(out); break;
    case OP_NAMES: bigip_keys_free(out); break;
    case OP_PRESENT_COPY: present_copy_free(out); break;
    case OP_INVENTORY_SET: bigip_inventory_set_free(out); break;
    case OP_INVENTORY_SET_SNAPSHOT: case OP_INVENTORY_SNAPSHOT: bigip_inventory_snapshot_free(out); break;
    case OP_INVENTORY_SCAN: case OP_INVENTORY_SEARCH: bigip_inventory_scan_free(out); break;
    case OP_INVENTORY_PAGE: bigip_inventory_page_free(out); break;
    case OP_STATISTICS: case OP_PERSISTENCE_COUNT: case OP_INVOKE: case OP_INVOKE_DRIVERS: case OP_BASH_CAPABILITIES:
    case OP_ONBOARDING_EXTENSION: case OP_ONBOARDING_PREVIEW: case OP_ONBOARDING_CHANGES: case OP_ONBOARDING_TASK:
        bigip_text_free(out); break;
    case OP_QUALIFY: bigip_preview_free(out); break;
    case OP_SUBMIT: case OP_ADAPTOR_RUN: bigip_run_free(out); break;
    case OP_PREPARE: bigip_prepared_free(out); break;
    case OP_COMMIT: case OP_PREPARED_COMMIT: case OP_RUN_OUTCOME: case OP_REVERT: bigip_outcome_free(out); break;
    case OP_PREPARED_STOP: case OP_RUN_STATUS: case OP_RUN_STOP: bigip_run_status_free(out); break;
    case OP_RECOVER: bigip_run_statuses_free(out); break;
    case OP_ADOPT: case OP_RELINQUISH: bigip_claims_free(out); break;
    case OP_FAST_RENDER: bigip_fast_application_free(out); break;
    case OP_TEMPORARY_FILES: bigip_temporary_files_free(out); break;
    case OP_TLS_HANDSHAKE: bigip_tls_handshake_free(out); break;
    case OP_HTTP_PROBE: bigip_http_probe_free(out); break;
    case OP_TX_LOAD: case OP_TX_COMPARE: case OP_INVENTORY_SET_REFRESH: break;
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
int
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
        if (code != TCL_OK && wait->op == OP_DOWNLOAD_ENCRYPTED_UCS && refuse_worker_job(wait->queue, helper)) {
            continue;
        }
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

int
busy(Tcl_Interp *interp, State *state)
{
    if (state->depth > 0) {
        refuse(interp, "invalid", "bigip.tcl.reentry",
               "a driver or a resolver cannot call the library while the library waits for it");
        return 1;
    }
    return 0;
}

/* A wait of a transaction, a prepared transaction, a run or an outcome that gives a handle. */
int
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

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The waits without the GVL.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- waits without the GVL */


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
        self->result = bigip_device_load_kept(self->a, self->b, self->max_age_ms,
                                             (bigip_view **) &self->out, &self->error);
        break;
    case OP_RRD_ARCHIVE: {
        const rrd_archive_input *input = self->b;
        self->result = bigip_device_rrd_archive(self->a, &input->expected, input->dataset, input->max_bytes,
                                              &input->provider, call, (bigip_rrd_archive **) &self->out, &self->error);
        break;
    }
    case OP_WORKLOAD_ASSOCIATIONS: {
        const association_input *input = self->b;
        bigip_estate *estate = NULL;
        self->result = bigip_estate_open(self->a, NULL, 0, &estate, &self->error);
        if (self->result == BIGIP_SUCCEEDED) {
            self->result = bigip_estate_workload_associations(
                estate, &input->lookup, &input->resolver, call,
                (bigip_association_report **) &self->out, &self->error);
        }
        bigip_estate_free(estate);
        break;
    }
    case OP_DOWNLOAD_ENCRYPTED_UCS: {
        const ucs_download_input *input = self->b;
        self->result = bigip_device_download_encrypted_ucs(self->a, &input->request, input->max_bytes,
            &input->writer, call, (bigip_ucs_receipt **) &self->out, &self->error);
        break;
    }
    case OP_STATISTICS: {
        const statistics_input *input = self->b;
        self->result = bigip_device_statistics(self->a, input->view, input->kind, call,
                                              (char **) &self->out, &self->error);
        break;
    }
    case OP_PERSISTENCE_COUNT:
        self->result = bigip_device_persistence_count(self->a, self->b, call, (char **) &self->out, &self->error);
        break;
    case OP_IDENTITY:
        self->result = bigip_device_identity(self->a, call, (char **) &self->out, &self->error);
        break;
    case OP_ACCESS:
        self->result = bigip_device_access(self->a, call, (char **) &self->out, &self->error);
        break;
    case OP_TX_LOAD:
        self->result = bigip_transaction_load(self->subject, call, &self->error);
        break;
    case OP_TX_COMPARE:
        self->result = bigip_transaction_compare(self->subject, call, &self->error);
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
    case OP_INVENTORY_SNAPSHOT: {
        const inventory_input *input = self->subject;
        self->result = bigip_driver_inventory_snapshot_rest(self->a, self->b, input->requests, input->count, call,
                                                           (bigip_inventory_snapshot **)&self->out, &self->error);
        break;
    }
    case OP_INVENTORY_SET: {
        const inventory_input *input = self->subject;
        self->result = bigip_driver_inventory_set(self->a, self->b, input->requests, input->count, call,
                                                  (bigip_inventory_set **)&self->out, &self->error);
        break;
    }
    case OP_INVENTORY_SET_REFRESH: {
        const inventory_refresh_input *input = self->b;
        self->result = bigip_inventory_set_refresh(self->a, input->scopes, input->count, call, &self->error);
        break;
    }
    case OP_INVENTORY_SET_SNAPSHOT:
        self->result = bigip_inventory_set_snapshot(self->a, call,
                                                     (bigip_inventory_snapshot **)&self->out, &self->error);
        break;
    case OP_INVENTORY_SCAN:
        self->result = bigip_inventory_snapshot_scan(self->a, self->b, call,
                                                     (bigip_inventory_scan **)&self->out, &self->error);
        break;
    case OP_INVENTORY_SEARCH:
        self->result = bigip_inventory_snapshot_search_json(self->a, self->b, call,
                                                            (bigip_inventory_scan **)&self->out, &self->error);
        break;
    case OP_INVENTORY_PAGE: {
        const inventory_page_input *input = self->b;
        self->result = bigip_inventory_scan_page(self->a, input->limit, input->after, call,
                                                 (bigip_inventory_page **)&self->out, &self->error);
        break;
    }
    case OP_INVOKE:
        self->result = bigip_driver_invoke(self->a, self->b, self->subject, call, (char **) &self->out, &self->error);
        break;
    case OP_FAST_RENDER:
        self->result = bigip_device_fast_render(self->a, self->b, call, (bigip_fast_application **) &self->out,
                                                &self->error);
        break;
    case OP_TEMPORARY_FILES:
        self->result = bigip_run_temporary_files(self->a, call, (bigip_temporary_files **) &self->out, &self->error);
        break;
    case OP_ONBOARDING_EXTENSION:
        self->result = bigip_device_onboarding_extension(self->a, call, (char **) &self->out, &self->error);
        break;
    case OP_ONBOARDING_PREVIEW:
        self->result = bigip_device_onboarding_preview(self->a, self->b, call, (char **) &self->out, &self->error);
        break;
    case OP_ONBOARDING_CHANGES:
        self->result = bigip_device_onboarding_changes(self->a, self->b, call, (char **) &self->out, &self->error);
        break;
    case OP_ONBOARDING_TASK:
        self->result = bigip_device_onboarding_task(self->a, self->b, call, (char **) &self->out, &self->error);
        break;
    case OP_INVOKE_DRIVERS:
        self->result = bigip_drivers_invoke(self->a, self->b, self->subject, call, (char **) &self->out, &self->error);
        break;
    case OP_NAMES:
        self->result = bigip_device_names_kept(self->a, self->b, self->max_age_ms, call, (bigip_keys **) &self->out,
                                               &self->error);
        break;
    case OP_PRESENT_COPY: {
        present_copy *copy = self->out = calloc(1, sizeof *copy);
        self->result = copy == NULL ? BIGIP_FAILED
            : bigip_device_present_copy(self->a, self->b, call, &copy->key, &copy->version, &self->error);
        break;
    }
    default:
        self->result = BIGIP_FAILED;
    }
    current_call = self->saved;
    return NULL;
}

void
present_copy_free(present_copy *copy)
{
    bigip_key_free(copy->key);
    bigip_text_free(copy->version);
    free(copy);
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
    case OP_DOWNLOAD_ENCRYPTED_UCS: bigip_ucs_receipt_free(out); break;
    case OP_RRD_ARCHIVE: bigip_rrd_archive_free(out); break;
    case OP_INVENTORY_SET: bigip_inventory_set_free(out); break;
    case OP_INVENTORY_SET_SNAPSHOT: case OP_INVENTORY_SNAPSHOT: bigip_inventory_snapshot_free(out); break;
    case OP_INVENTORY_SCAN: case OP_INVENTORY_SEARCH: bigip_inventory_scan_free(out); break;
    case OP_INVENTORY_PAGE: bigip_inventory_page_free(out); break;
    case OP_WORKLOAD_ASSOCIATIONS: bigip_association_report_free(out); break;
    case OP_STATISTICS: case OP_PERSISTENCE_COUNT: case OP_IDENTITY: case OP_ACCESS: case OP_INVOKE: case OP_INVOKE_DRIVERS:
    case OP_ONBOARDING_EXTENSION: case OP_ONBOARDING_PREVIEW: case OP_ONBOARDING_CHANGES: case OP_ONBOARDING_TASK:
        bigip_text_free(out); break;
    case OP_QUALIFY: bigip_preview_free(out); break;
    case OP_SUBMIT: case OP_ADAPTOR_RUN: bigip_run_free(out); break;
    case OP_PREPARE: bigip_prepared_free(out); break;
    case OP_COMMIT: case OP_PREPARED_COMMIT: case OP_RUN_OUTCOME: case OP_REVERT: bigip_outcome_free(out); break;
    case OP_PREPARED_STOP: case OP_RUN_STATUS: case OP_RUN_STOP: bigip_run_status_free(out); break;
    case OP_RECOVER: bigip_run_statuses_free(out); break;
    case OP_ADOPT: bigip_claims_free(out); break;
    case OP_FAST_RENDER: bigip_fast_application_free(out); break;
    case OP_TEMPORARY_FILES: bigip_temporary_files_free(out); break;
    case OP_NAMES: bigip_keys_free(out); break;
    case OP_PRESENT_COPY: present_copy_free(out); break;
    default: break;
    }
}

/* The inputs that the wait owns: the drivers, or the driver, and the providers. */
static void
free_inputs(wait_call *self)
{
    if (self->op == OP_OPEN || self->op == OP_INVOKE_DRIVERS) {
        bigip_drivers_free((bigip_drivers *) self->a);
        bigip_providers_free((bigip_providers *) self->b);
        self->a = self->b = NULL;
    } else if (self->op == OP_INVOKE || self->op == OP_INVENTORY_SNAPSHOT || self->op == OP_INVENTORY_SET) {
        bigip_driver_free((bigip_driver *) self->a);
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

VALUE eUncaughtThrow;

static VALUE
throw_again(VALUE error)
{
    rb_throw_obj(rb_funcall(error, rb_intern("tag"), 0), rb_funcall(error, rb_intern("value"), 0));
    return Qnil;
}

/* A throw in a callback on the dispatcher is an UncaughtThrowError there. The thread that waits
 * throws it again, to its catch. Returns if this thread has no catch for it either. */
void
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
void *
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
    self->cause = cause;
    RB_GC_GUARD(cause);
    RB_GC_GUARD(exception);
    return self->out;
}

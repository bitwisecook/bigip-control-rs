/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Run, RunStatus and Outcome.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- Run and Outcome */

VALUE
run_value(bigip_run *run, VALUE adaptor)
{
    VALUE object = wrap(cRun, &run_type, run, adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@id"), str(bigip_run_id(run)));
    return rb_obj_freeze(object);
}

VALUE
status_value(const bigip_run_status *status, VALUE adaptor)
{
    const bigip_error *cause = bigip_run_status_cause(status);
    return rb_funcall(cRunStatus, id_new, 4, str(bigip_run_status_id(status)), str(bigip_run_status_state(status)),
                      UINT2NUM(bigip_run_status_attempts(status)),
                      cause == NULL ? Qnil : error_value(cause, adaptor));
}

VALUE
outcome_value(bigip_outcome *outcome, VALUE adaptor)
{
    VALUE object = wrap(cOutcome, &outcome_type, outcome, adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@committed"), bigip_outcome_committed(outcome) ? Qtrue : Qfalse);
    rb_ivar_set(object, rb_intern("@attempt"), str(bigip_outcome_attempt(outcome)));
    return rb_obj_freeze(object);
}

static VALUE
run_status(VALUE self)
{
    handle *run = RUN(self);
    wait_call call = {.op = OP_RUN_STATUS, .a = run->pointer};
    bigip_run_status *status = wait_for(&call, run->adaptor);
    VALUE value = status_value(status, run->adaptor);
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
    VALUE value = status_value(status, run->adaptor);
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

void
define_run_methods(void)
{
    rb_define_private_method(cRun, "native_status", run_status, 0);
    rb_define_private_method(cRun, "native_outcome", run_outcome, 1);
    rb_define_private_method(cRun, "native_stop", run_stop, 0);
    rb_define_private_method(cOutcome, "native_run", outcome_run, 0);
    rb_define_private_method(cOutcome, "native_accept_irreversible", outcome_accept_irreversible, 0);
    rb_define_private_method(cOutcome, "native_accept_ordered", outcome_accept_ordered, 0);
    rb_define_private_method(cOutcome, "native_forbid_irreversible", outcome_forbid_irreversible, 0);
    rb_define_private_method(cOutcome, "native_revert", outcome_revert, 1);
}

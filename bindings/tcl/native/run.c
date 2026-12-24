/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The subcommands of a run and of an outcome, and the status of a run. */

#include "internal.h"

Tcl_Obj *
status_out(State *state, const bigip_run_status *status)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "id", new_text(state, bigip_run_status_id(status)));
    put(value, "state", new_text(state, bigip_run_status_state(status)));
    put(value, "attempts", Tcl_NewWideIntObj((Tcl_WideInt) bigip_run_status_attempts(status)));
    const bigip_error *cause = bigip_run_status_cause(status);
    if (cause != NULL) {
        put(value, "cause", error_value(state, cause));
    }
    return value;
}

int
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
int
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

int
cmd_run_status(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return run_status(interp, state, objv, RUN, OP_RUN_STATUS);
}

int
cmd_run_stop(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return run_status(interp, state, objv, RUN, OP_RUN_STOP);
}

int
cmd_run_outcome(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, RUN, OP_RUN_OUTCOME, OUTCOME);
}

int
cmd_committed(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, Tcl_NewBooleanObj(bigip_outcome_committed(outcome->pointer)));
    return TCL_OK;
}

int
cmd_attempt(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_outcome_attempt(outcome->pointer)));
    return TCL_OK;
}

int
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

int
cmd_outcome_accept_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_outcome_accept_irreversible(outcome->pointer);
    return TCL_OK;
}

int
cmd_outcome_accept_ordered(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_outcome_accept_ordered(outcome->pointer);
    return TCL_OK;
}

int
cmd_outcome_forbid_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *outcome = get_handle(interp, state, objv[0], OUTCOME);
    if (outcome == NULL) {
        return TCL_ERROR;
    }
    bigip_outcome_forbid_irreversible(outcome->pointer);
    return TCL_OK;
}

int
cmd_revert(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, OUTCOME, OP_REVERT, OUTCOME);
}

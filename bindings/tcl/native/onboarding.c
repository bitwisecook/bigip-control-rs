/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The reads and the deployment of Declarative Onboarding. */

#include "internal.h"

/* onboarding_read device report input timeout: the JSON of one report. */
int
cmd_onboarding_read(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    static const char *const reports[] = {"extension", "preview", "changes", "task", NULL};
    static const int operations[] = {
        OP_ONBOARDING_EXTENSION, OP_ONBOARDING_PREVIEW, OP_ONBOARDING_CHANGES, OP_ONBOARDING_TASK,
    };
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    int report;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[3], &limit) != TCL_OK
        || Tcl_GetIndexFromObj(interp, objv[1], reports, "report", TCL_EXACT, &report) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Wait wait = {.op = operations[report], .subject = device->pointer, .argument = arena_text(&arena, state, objv[2])};
    int status = wait_for(interp, state, &wait, limit);
    if (status == TCL_OK) {
        Tcl_SetObjResult(interp, new_text(state, wait.out));
        bigip_text_free(wait.out);
    }
    arena_free(&arena);
    return status;
}

/* onboarding device reviewed secret source version request_id: an empty source, version or ID is none. */
int
cmd_onboarding(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const bigip_secret_token token = {
        arena_text(&arena, state, objv[2]),
        Tcl_GetCharLength(objv[3]) > 0 ? arena_text(&arena, state, objv[3]) : NULL,
        Tcl_GetCharLength(objv[4]) > 0 ? arena_text(&arena, state, objv[4]) : NULL,
    };
    const char *id = Tcl_GetCharLength(objv[5]) > 0 ? arena_text(&arena, state, objv[5]) : NULL;
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result =
        bigip_device_onboarding(device->pointer, arena_text(&arena, state, objv[1]), &token, id, &tx, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

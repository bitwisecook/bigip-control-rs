/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* Deployment of AS3 tenants, and of applications that FAST renders. */

#include "internal.h"

/* An empty value has no text. */
static const char *
optional_text(Arena *arena, State *state, Tcl_Obj *value)
{
    return Tcl_GetCharLength(value) > 0 ? arena_text(arena, state, value) : NULL;
}

static int
planned(Tcl_Interp *interp, State *state, Handle *device, bigip_result result, bigip_transaction *tx,
        bigip_error *error)
{
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

int
cmd_as3_workload(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_as3_workload(
        device->pointer, arena_text(&arena, state, objv[1]), arena_text(&arena, state, objv[2]),
        arena_text(&arena, state, objv[3]), optional_text(&arena, state, objv[4]), &tx, &error);
    arena_free(&arena);
    return planned(interp, state, device, result, tx, error);
}

int
cmd_as3_retirement(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_as3_retirement(
        device->pointer, arena_text(&arena, state, objv[1]), arena_text(&arena, state, objv[2]),
        optional_text(&arena, state, objv[3]), &tx, &error);
    arena_free(&arena);
    return planned(interp, state, device, result, tx, error);
}

int
cmd_fast_render(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Wait wait = {.op = OP_FAST_RENDER, .subject = device->pointer, .argument = arena_text(&arena, state, objv[1])};
    int status = wait_for(interp, state, &wait, limit);
    if (status == TCL_OK) {
        Tcl_SetObjResult(interp, add_handle(state, FAST_APPLICATION, wait.out, NULL));
    }
    arena_free(&arena);
    return status;
}

int
cmd_fast_application(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *application = get_handle(interp, state, objv[0], FAST_APPLICATION);
    if (application == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *facts = Tcl_NewDictObj();
    put(facts, "template", new_text(state, bigip_fast_application_template(application->pointer)));
    put(facts, "tenant", new_text(state, bigip_fast_application_tenant(application->pointer)));
    put(facts, "name", new_text(state, bigip_fast_application_name(application->pointer)));
    put(facts, "declaration", new_text(state, bigip_fast_application_declaration(application->pointer)));
    Tcl_SetObjResult(interp, facts);
    return TCL_OK;
}

int
cmd_fast_workload(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    Handle *application = device != NULL ? get_handle(interp, state, objv[1], FAST_APPLICATION) : NULL;
    if (application == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_fast_workload(
        device->pointer, application->pointer, arena_text(&arena, state, objv[2]),
        optional_text(&arena, state, objv[3]), &tx, &error);
    arena_free(&arena);
    return planned(interp, state, device, result, tx, error);
}

int
cmd_fast_retirement(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_fast_retirement(
        device->pointer, arena_text(&arena, state, objv[1]), arena_text(&arena, state, objv[2]),
        arena_text(&arena, state, objv[3]), optional_text(&arena, state, objv[4]), &tx, &error);
    arena_free(&arena);
    return planned(interp, state, device, result, tx, error);
}

int
cmd_compare(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    uint32_t limit;
    if (tx == NULL || busy(interp, state) || limit_in(interp, objv[1], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_COMPARE, .subject = tx->pointer};
    return wait_for(interp, state, &wait, limit);
}

static Tcl_Obj *
changes_out(State *state, const bigip_tenant_change *changes, size_t count)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < count; ++i) {
        const bigip_tenant_change *change = &changes[i];
        Tcl_Obj *key[] = {new_text(state, change->kind), new_text(state, change->path)};
        Tcl_Obj *properties = Tcl_NewListObj(0, NULL);
        for (size_t j = 0; j < change->property_count; ++j) {
            Tcl_ListObjAppendElement(NULL, properties, new_text(state, change->properties[j]));
        }
        Tcl_Obj *value = Tcl_NewDictObj();
        put(value, "effect", new_text(state, change->effect));
        put(value, "key", Tcl_NewListObj(2, key));
        put(value, "properties", properties);
        put(value, "only_secrets", Tcl_NewBooleanObj(change->only_secrets));
        Tcl_ListObjAppendElement(NULL, list, value);
    }
    return list;
}

int
cmd_tenant_reviews(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_tenant_reviews *reviews = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_tenant_reviews(tx->pointer, &reviews, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const bigip_tenant_review *review;
    for (size_t i = 0; (review = bigip_tenant_reviews_at(reviews, i)) != NULL; ++i) {
        Tcl_Obj *value = Tcl_NewDictObj();
        put(value, "tenant", new_text(state, review->tenant));
        put(value, "version", new_text(state, review->version));
        if (review->lock_key != NULL) {
            put(value, "lock_key", new_text(state, review->lock_key));
        }
        put(value, "changes", changes_out(state, review->changes, review->change_count));
        put(value, "drift", changes_out(state, review->drift, review->drift_count));
        Tcl_ListObjAppendElement(NULL, list, value);
    }
    bigip_tenant_reviews_free(reviews);
    Tcl_SetObjResult(interp, list);
    return TCL_OK;
}

int
cmd_temporary_files(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *run = get_handle(interp, state, objv[0], RUN);
    if (run == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_TEMPORARY_FILES, .subject = run->pointer};
    if (wait_for(interp, state, &wait, 0) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const bigip_temporary_file *file;
    for (size_t i = 0; (file = bigip_temporary_files_at(wait.out, i)) != NULL; ++i) {
        Tcl_Obj *value = Tcl_NewDictObj();
        put(value, "path", new_text(state, file->path));
        put(value, "state", new_text(state, file->state));
        if (file->reason != NULL) {
            put(value, "reason", new_text(state, file->reason));
        }
        Tcl_ListObjAppendElement(NULL, list, value);
    }
    bigip_temporary_files_free(wait.out);
    Tcl_SetObjResult(interp, list);
    return TCL_OK;
}

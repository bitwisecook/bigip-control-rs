/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The fixture device, for tests. */

#include "internal.h"

/* The fixture device, for tests. fixture pool members: members is a dictionary from a member to
 * its ratio. */
int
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

int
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

int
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

int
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
int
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
int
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

int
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

int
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

int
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

/* fixture_answer fixture request: gives the request to the fixture. The result is its answer, as
 * the command of an exchange gives it. */
int
cmd_fixture_answer(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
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
    const bigip_rest_response *reply = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_fixture_device_exchange(fixture->pointer, &message, &reply, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_Obj *answer = Tcl_NewDictObj();
    put(answer, "status", Tcl_NewIntObj(bigip_rest_response_status(reply)));
    /* A header is bytes, as an exchange reads it: one character for each byte. */
    Tcl_Obj *pairs = Tcl_NewListObj(0, NULL);
    bigip_rest_header header;
    for (size_t i = 0; bigip_rest_response_header(reply, i, &header); ++i) {
        Tcl_ListObjAppendElement(NULL, pairs, new_bytes(header.name));
        Tcl_ListObjAppendElement(NULL, pairs, new_bytes(header.value));
    }
    put(answer, "headers", pairs);
    put(answer, "body", new_bytes(bigip_rest_response_body(reply)));
    bigip_rest_response_free(reply);
    Tcl_SetObjResult(interp, answer);
    return TCL_OK;
}

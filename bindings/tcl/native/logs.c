/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"

static const char *const KINDS[] = {
    [BIGIP_LOG_CREATED] = "created",
    [BIGIP_LOG_MODIFIED] = "modified",
    [BIGIP_LOG_DELETED] = "deleted",
    [BIGIP_LOG_RENAMED] = "renamed",
    [BIGIP_LOG_MONITOR_UP] = "monitor-up",
    [BIGIP_LOG_MONITOR_DOWN] = "monitor-down",
    [BIGIP_LOG_MONITOR_CHECKING] = "monitor-checking",
    [BIGIP_LOG_MONITOR_UNKNOWN] = "monitor-unknown",
    [BIGIP_LOG_SESSION_ENABLED] = "session-enabled",
    [BIGIP_LOG_SESSION_DISABLED] = "session-disabled",
    [BIGIP_LOG_SESSION_UNKNOWN] = "session-unknown",
    [BIGIP_LOG_INTERRUPTED] = "interrupted",
    [BIGIP_LOG_OVERSIZE_FRAME] = "oversize-frame",
};

static bool
contains_nul(Tcl_Obj *input)
{
    Tcl_Size length;
    const Tcl_UniChar *characters = Tcl_GetUnicodeFromObj(input, &length);
    for (Tcl_Size i = 0; i < length; ++i) {
        if (characters[i] == 0) {
            return true;
        }
    }
    return false;
}

int
cmd_log_open(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    static const char *const sources[] = {"audit", "ltm", NULL};
    int index;
    if (Tcl_GetIndexFromObj(NULL, objv[0], sources, "log source", TCL_EXACT, &index) != TCL_OK) {
        return invalid(interp, "log source must be audit or ltm");
    }
    for (int i = 1; i < 5; ++i) {
        if (contains_nul(objv[i])) {
            return invalid(interp, "log origin fields must not contain a NUL");
        }
    }

    Arena arena = {0};
    bigip_log_origin origin = {
        .source = index == 0 ? BIGIP_LOG_AUDIT : BIGIP_LOG_LTM,
        .authority = arena_text(&arena, state, objv[1]),
        .member = arena_text(&arena, state, objv[2]),
        .version = arena_text(&arena, state, objv[3]),
        .build = arena_text(&arena, state, objv[4]),
    };
    bigip_log_reader *reader = NULL;
    bigip_error *error = NULL;
    uint32_t status = bigip_log_reader_new(&origin, &reader, &error);
    arena_free(&arena);
    if (status != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, LOG_READER, reader, NULL));
    return TCL_OK;
}

static int
batch_result(Tcl_Interp *interp, State *state, bigip_log_batch *batch)
{
    bigip_log_origin origin;
    if (!bigip_log_batch_origin(batch, &origin)) {
        bigip_log_batch_free(batch);
        return refuse(interp, "internal", "bigip.tcl.reply", "native log batch has no origin");
    }

    Tcl_Obj *result = Tcl_NewDictObj();
    Tcl_IncrRefCount(result);
    Tcl_Obj *scope = Tcl_NewDictObj();
    put(scope, "source", Tcl_NewStringObj(origin.source == BIGIP_LOG_AUDIT ? "audit" : "ltm", -1));
    put(scope, "authority", new_text(state, origin.authority));
    put(scope, "member", new_text(state, origin.member));
    put(scope, "version", new_text(state, origin.version));
    put(scope, "build", new_text(state, origin.build));
    put(result, "origin", scope);
    put(result, "received_at_ms", new_revision(bigip_log_batch_received_at_ms(batch)));
    Tcl_Obj *evidence = Tcl_NewListObj(0, NULL);
    put(result, "evidence", evidence);
    size_t count = bigip_log_batch_count(batch);
    for (size_t i = 0; i < count; ++i) {
        bigip_log_evidence row;
        if (!bigip_log_batch_at(batch, i, &row) || row.kind >= sizeof(KINDS) / sizeof(KINDS[0])
            || KINDS[row.kind] == NULL) {
            bigip_log_batch_free(batch);
            Tcl_DecrRefCount(result);
            return refuse(interp, "internal", "bigip.tcl.reply", "invalid native log evidence row");
        }
        Tcl_Obj *event = Tcl_NewDictObj();
        put(event, "kind", Tcl_NewStringObj(KINDS[row.kind], -1));
        if (row.code != NULL) {
            put(event, "code", new_text(state, row.code));
        }
        if (row.pool != NULL) {
            put(event, "pool", new_text(state, row.pool));
        }
        if (row.member != NULL) {
            put(event, "member", new_text(state, row.member));
        }
        Tcl_ListObjAppendElement(NULL, evidence, event);
    }
    bigip_log_batch_free(batch);
    Tcl_SetObjResult(interp, result);
    Tcl_DecrRefCount(result);
    return TCL_OK;
}

int
cmd_log_push(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *reader = get_handle(interp, state, objv[0], LOG_READER);
    uint64_t millis;
    if (reader == NULL || unsigned_in(interp, objv[2], &millis, "expected Unix receipt milliseconds") != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_Size size;
    const unsigned char *bytes = bytes_of(objv[1], &size);
    if (bytes == NULL) {
        return invalid(interp, "log chunk must be bytes");
    }
    bigip_error *error = NULL;
    bigip_log_batch *batch = NULL;
    if (bigip_log_reader_push(reader->pointer, bytes, (size_t)size, millis, &batch, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    return batch_result(interp, state, batch);
}

int
cmd_log_interrupted(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *reader = get_handle(interp, state, objv[0], LOG_READER);
    uint64_t millis;
    if (reader == NULL || unsigned_in(interp, objv[1], &millis, "expected Unix receipt milliseconds") != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    bigip_log_batch *batch = NULL;
    if (bigip_log_reader_interrupted(reader->pointer, millis, &batch, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    return batch_result(interp, state, batch);
}

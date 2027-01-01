/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The subcommands of a transaction and of a prepared transaction, and the preview. */

#include "internal.h"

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
        put(item, "key", key_out(state, change->key));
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
    /* What the plan cannot check: its code, target and reason. */
    Tcl_Obj *warnings = Tcl_NewListObj(0, NULL);
    count = bigip_preview_warning_count(preview);
    for (size_t i = 0; i < count; ++i) {
        const bigip_error *warning = bigip_preview_warning_at(preview, i);
        Tcl_Obj *item = Tcl_NewDictObj();
        put(item, "code", new_text(state, bigip_error_code(warning)));
        put(item, "target", new_text(state, bigip_error_target(warning)));
        put(item, "reason", new_text(state, bigip_error_message(warning)));
        Tcl_ListObjAppendElement(NULL, warnings, item);
    }
    put(value, "warnings", warnings);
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

int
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

int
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

int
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

int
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

int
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

int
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

int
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
int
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

/* follow_copies tx: an edit of an original changes the copy that traffic uses. */
int
cmd_follow_copies(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    if (tx == NULL) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    return bigip_transaction_follow_copies(tx->pointer, &error) == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

/* converge tx key desired managed hasManaged */
int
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
int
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

int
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

int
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

int
cmd_tx_compare(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *tx = get_handle(interp, state, objv[0], TRANSACTION);
    uint32_t limit;
    if (tx == NULL || busy(interp, state) || limit_in(interp, objv[1], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_TX_COMPARE, .subject = tx->pointer};
    return wait_for(interp, state, &wait, limit);
}

int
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

int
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

int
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

int
cmd_accept_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return tx_irreversible(interp, state, objv, true);
}

int
cmd_forbid_irreversible(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return tx_irreversible(interp, state, objv, false);
}

/* Accepts an ordered plan: a change that no single driver carries runs as the groups of the
 * preview, each in its own native transaction. */
int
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
int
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

int
cmd_submit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, TRANSACTION, OP_SUBMIT, RUN);
}

int
cmd_prepare(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, TRANSACTION, OP_PREPARE, PREPARED);
}

int
cmd_commit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, TRANSACTION, OP_COMMIT, OUTCOME);
}

int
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

int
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

int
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

int
cmd_prepared_commit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return handle_wait(interp, state, objv, PREPARED, OP_PREPARED_COMMIT, OUTCOME);
}

int
cmd_prepared_stop(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return run_status(interp, state, objv, PREPARED, OP_PREPARED_STOP);
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"
#include <errno.h>
#include <inttypes.h>

static int
size_in(Tcl_Interp *interp, Tcl_Obj *obj, size_t *value)
{
    Tcl_WideInt count;
    if (Tcl_GetWideIntFromObj(interp, obj, &count) != TCL_OK) return TCL_ERROR;
    if (count < 1 || (uint64_t)count > SIZE_MAX)
        return refuse(interp, "invalid", "bigip.tcl.argument", "an inventory limit must be positive");
    *value = (size_t)count;
    return TCL_OK;
}

static int
capture_inventory(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], bool retained)
{
    Handle *driver = get_handle(interp, state, objv[0], DRIVER);
    uint32_t timeout;
    if (driver == NULL || busy(interp, state) || limit_in(interp, objv[3], &timeout) != TCL_OK) return TCL_ERROR;
    Tcl_Size length;
    Tcl_Obj **rows;
    if (Tcl_ListObjGetElements(interp, objv[2], &length, &rows) != TCL_OK) return TCL_ERROR;
    if (length == 0) return refuse(interp, "invalid", "bigip.tcl.argument", "an inventory capture needs a projection");

    Arena arena = {0};
    bigip_rest_inventory_request *requests = arena_alloc(&arena, (size_t)length * sizeof(*requests));
    int status = TCL_OK;
    for (Tcl_Size i = 0; i < length && status == TCL_OK; ++i) {
        Tcl_Size count;
        Tcl_Obj **parts;
        status = Tcl_ListObjGetElements(interp, rows[i], &count, &parts);
        if (status != TCL_OK) break;
        if (count != 6) {
            status = refuse(interp, "invalid", "bigip.tcl.argument", "invalid inventory projection");
            break;
        }
        bigip_rest_inventory_request request = {
            .authority = arena_text(&arena, state, parts[0]),
            .kind = arena_text(&arena, state, parts[1]),
            .partition = arena_text(&arena, state, parts[2]),
        };
        if (texts_in(interp, state, &arena, parts[3], &request.fields, &request.field_count) != TCL_OK ||
            size_in(interp, parts[4], &request.page_size) != TCL_OK ||
            size_in(interp, parts[5], &request.max_rows) != TCL_OK) status = TCL_ERROR;
        requests[i] = request;
    }
    bigip_providers *providers = NULL;
    if (status == TCL_OK) status = providers_in(interp, state, objv[1], &providers);
    if (status == TCL_OK) {
        const InventoryInput input = {providers, requests, (size_t)length};
        Wait wait = {.op = retained ? OP_INVENTORY_SET : OP_INVENTORY_SNAPSHOT, .subject = driver->pointer, .argument = &input};
        status = wait_for(interp, state, &wait, timeout);
        if (status == TCL_OK)
            Tcl_SetObjResult(interp, add_handle(state, retained ? INVENTORY_SET : INVENTORY_SNAPSHOT, wait.out, NULL));
    }
    bigip_providers_free(providers);
    arena_free(&arena);
    return status;
}

int
cmd_inventory_snapshot(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return capture_inventory(interp, state, objv, false);
}

int
cmd_inventory_set(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return capture_inventory(interp, state, objv, true);
}

static int
scope_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *obj, bigip_inventory_scope *scope)
{
    Tcl_Size count;
    Tcl_Obj **parts;
    if (Tcl_ListObjGetElements(interp, obj, &count, &parts) != TCL_OK) return TCL_ERROR;
    if (count != 2) return refuse(interp, "invalid", "bigip.tcl.argument", "invalid inventory scope");
    *scope = (bigip_inventory_scope){
        arena_text(arena, state, parts[0]), arena_text(arena, state, parts[1]),
    };
    return TCL_OK;
}

int
cmd_inventory_refresh_set(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *set = get_handle(interp, state, objv[0], INVENTORY_SET);
    uint32_t timeout;
    if (set == NULL || busy(interp, state) || limit_in(interp, objv[2], &timeout) != TCL_OK) return TCL_ERROR;
    Tcl_Size count;
    Tcl_Obj **items;
    if (Tcl_ListObjGetElements(interp, objv[1], &count, &items) != TCL_OK) return TCL_ERROR;
    Arena arena = {0};
    bigip_inventory_scope *scopes = count == 0 ? NULL : arena_alloc(&arena, (size_t)count * sizeof *scopes);
    int status = TCL_OK;
    for (Tcl_Size i = 0; i < count && status == TCL_OK; ++i) {
        status = scope_in(interp, state, &arena, items[i], &scopes[i]);
    }
    if (status == TCL_OK) {
        const InventoryRefreshInput input = {scopes, (size_t)count};
        Wait wait = {.op = OP_INVENTORY_SET_REFRESH, .subject = set->pointer, .argument = &input};
        status = wait_for(interp, state, &wait, timeout);
        if (status == TCL_OK) Tcl_ResetResult(interp);
    }
    arena_free(&arena);
    return status;
}

int
cmd_inventory_snapshot_set(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *set = get_handle(interp, state, objv[0], INVENTORY_SET);
    uint32_t timeout;
    if (set == NULL || busy(interp, state) || limit_in(interp, objv[1], &timeout) != TCL_OK) return TCL_ERROR;
    Wait wait = {.op = OP_INVENTORY_SET_SNAPSHOT, .subject = set->pointer};
    int status = wait_for(interp, state, &wait, timeout);
    if (status == TCL_OK) Tcl_SetObjResult(interp, add_handle(state, INVENTORY_SNAPSHOT, wait.out, NULL));
    return status;
}

int
cmd_inventory_projection_set(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *set = get_handle(interp, state, objv[0], INVENTORY_SET);
    if (set == NULL) return TCL_ERROR;
    Arena arena = {0};
    bigip_inventory_scope scope;
    int status = scope_in(interp, state, &arena, objv[1], &scope);
    bigip_rest_inventory *capture = NULL;
    bigip_error *error = NULL;
    if (status == TCL_OK &&
        bigip_inventory_set_projection(set->pointer, &scope, &capture, &error) != BIGIP_SUCCEEDED) {
        status = fail(interp, state, error);
    }
    arena_free(&arena);
    if (status != TCL_OK) return status;
    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "authority", new_text(state, bigip_rest_inventory_authority(capture)));
    put(result, "member", new_text(state, bigip_rest_inventory_member(capture)));
    put(result, "version", new_text(state, bigip_rest_inventory_version(capture)));
    put(result, "build", new_text(state, bigip_rest_inventory_build(capture)));
    put(result, "read_at_ms", new_revision(bigip_rest_inventory_read_at_ms(capture)));
    Tcl_Obj *rows = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < bigip_rest_inventory_count(capture); ++i) {
        Tcl_ListObjAppendElement(NULL, rows, observation_out(state, bigip_rest_inventory_at(capture, i), NULL));
    }
    put(result, "observations", rows);
    bigip_rest_inventory_free(capture);
    Tcl_SetObjResult(interp, result);
    return TCL_OK;
}

int
cmd_inventory_identity(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *handle = get_handle(interp, state, objv[0], INVENTORY_SNAPSHOT);
    if (handle == NULL) return TCL_ERROR;
    const bigip_inventory_snapshot *snapshot = handle->pointer;
    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "authority", new_text(state, bigip_view_authority(bigip_inventory_snapshot_view(snapshot))));
    put(result, "member", new_text(state, bigip_inventory_snapshot_member(snapshot)));
    put(result, "version", new_text(state, bigip_inventory_snapshot_version(snapshot)));
    put(result, "build", new_text(state, bigip_inventory_snapshot_build(snapshot)));
    put(result, "read_at_ms", new_revision(bigip_inventory_snapshot_read_at_ms(snapshot)));
    Tcl_SetObjResult(interp, result);
    return TCL_OK;
}

int
cmd_inventory_observation(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *handle = get_handle(interp, state, objv[0], INVENTORY_SNAPSHOT);
    bigip_key *key = NULL;
    if (handle == NULL || key_in(interp, state, NULL, objv[1], &key) != TCL_OK) return TCL_ERROR;
    const bigip_view *view = bigip_inventory_snapshot_view(handle->pointer);
    const bigip_observation *row = bigip_view_get(view, key);
    Tcl_SetObjResult(interp, row == NULL ? Tcl_NewObj() : observation_out(state, row, view));
    bigip_key_free(key);
    return TCL_OK;
}

int
cmd_inventory_link(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *handle = get_handle(interp, state, objv[0], INVENTORY_SNAPSHOT);
    bigip_key *key = NULL;
    if (handle == NULL || key_in(interp, state, NULL, objv[1], &key) != TCL_OK) return TCL_ERROR;
    Arena arena = {0};
    const char *field = arena_text(&arena, state, objv[2]);
    const bigip_observation *row = NULL;
    bigip_inventory_link link;
    bigip_error *error = NULL;
    bigip_result result = bigip_inventory_snapshot_link(handle->pointer, key, field, &row, &link, &error);
    arena_free(&arena);
    bigip_key_free(key);
    if (result != BIGIP_SUCCEEDED) return fail(interp, state, error);
    static const char *const names[] = {"resolved", "not-configured", "not-found", "not-loaded"};
    Tcl_Obj *link_result = Tcl_NewDictObj();
    put(link_result, "state", Tcl_NewStringObj(names[link], -1));
    put(link_result, "target", row == NULL ? Tcl_NewObj() :
        observation_out(state, row, bigip_inventory_snapshot_view(handle->pointer)));
    Tcl_SetObjResult(interp, link_result);
    return TCL_OK;
}

int
cmd_inventory_scan(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *snapshot = get_handle(interp, state, objv[0], INVENTORY_SNAPSHOT);
    uint32_t timeout;
    int projected;
    if (snapshot == NULL || busy(interp, state) ||
        Tcl_GetBooleanFromObj(interp, objv[3], &projected) != TCL_OK ||
        limit_in(interp, objv[5], &timeout) != TCL_OK) return TCL_ERROR;
    Arena arena = {0};
    const char *partition = arena_text(&arena, state, objv[2]);
    bigip_inventory_query query = {
        .kind = arena_text(&arena, state, objv[1]),
        .partition = *partition == 0 ? NULL : partition,
        .project_fields = projected != 0,
    };
    int status = texts_in(interp, state, &arena, objv[4], &query.fields, &query.field_count);
    if (status == TCL_OK) {
        Wait wait = {.op = OP_INVENTORY_SCAN, .subject = snapshot->pointer, .argument = &query};
        status = wait_for(interp, state, &wait, timeout);
        if (status == TCL_OK) Tcl_SetObjResult(interp, add_handle(state, INVENTORY_SCAN, wait.out, NULL));
    }
    arena_free(&arena);
    return status;
}

static int
search_value_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *item, bigip_data *out, unsigned depth)
{
    static const char *const types[] = {"text", "integer", "flag", "address", "endpoint", "list", NULL};
    Tcl_Size length;
    Tcl_Obj **parts;
    int type;
    if (depth > 128)
        return refuse(interp, "invalid", "bigip.tcl.argument", "inventory values are limited to 128 levels");
    if (Tcl_ListObjGetElements(interp, item, &length, &parts) != TCL_OK) return TCL_ERROR;
    if (length != 2)
        return refuse(interp, "invalid", "bigip.tcl.argument", "expected a typed inventory value");
    if (Tcl_GetIndexFromObj(interp, parts[0], types, "inventory value type", TCL_EXACT, &type) != TCL_OK)
        return TCL_ERROR;
    *out = (bigip_data){.type = (uint32_t)type + BIGIP_DATA_TEXT};
    switch (out->type) {
    case BIGIP_DATA_INTEGER: {
        const char *text = Tcl_GetString(parts[1]);
        char *end;
        errno = 0;
        const intmax_t integer = strtoimax(text, &end, 10);
        if (errno == ERANGE || end == text || *end != 0 || integer < INT64_MIN || integer > INT64_MAX)
            return refuse(interp, "invalid", "bigip.tcl.argument", "expected a signed 64-bit inventory integer");
        out->integer = (int64_t)integer;
        break;
    }
    case BIGIP_DATA_FLAG: {
        int flag;
        if (Tcl_GetBooleanFromObj(interp, parts[1], &flag) != TCL_OK) return TCL_ERROR;
        out->flag = flag != 0;
        break;
    }
    case BIGIP_DATA_LIST: {
        Tcl_Obj **items;
        if (Tcl_ListObjGetElements(interp, parts[1], &length, &items) != TCL_OK) return TCL_ERROR;
        bigip_data *values = arena_alloc(arena, (size_t)length * sizeof(*values));
        for (Tcl_Size i = 0; i < length; ++i) {
            if (search_value_in(interp, state, arena, items[i], &values[i], depth + 1) != TCL_OK)
                return TCL_ERROR;
        }
        out->items = values;
        out->count = (size_t)length;
        break;
    }
    default:
        out->text = arena_text(arena, state, parts[1]);
        break;
    }
    return TCL_OK;
}

static int
criterion_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *item, bigip_inventory_criterion *out)
{
    static const char *const types[] = {"name", "equals", "text-contains", "opaque-contains", "null", "unset", "address", NULL};
    static const Tcl_Size lengths[] = {3, 3, 3, 3, 2, 2, 4};
    Tcl_Size length;
    Tcl_Obj **parts;
    int type;
    if (Tcl_ListObjGetElements(interp, item, &length, &parts) != TCL_OK) return TCL_ERROR;
    if (length == 0)
        return refuse(interp, "invalid", "bigip.tcl.argument", "expected an inventory criterion");
    if (Tcl_GetIndexFromObj(interp, parts[0], types, "inventory criterion type", TCL_EXACT, &type) != TCL_OK)
        return TCL_ERROR;
    if (length != lengths[type])
        return refuse(interp, "invalid", "bigip.tcl.argument", "invalid inventory criterion arguments");
    *out = (bigip_inventory_criterion){.type = (bigip_inventory_criterion_type)type};
    switch (out->type) {
    case BIGIP_INVENTORY_NAME: {
        uint64_t edits;
        if (unsigned_in(interp, parts[2], &edits, "maximum name edits must be between 0 and 255") != TCL_OK)
            return TCL_ERROR;
        if (edits > UINT8_MAX)
            return refuse(interp, "invalid", "bigip.tcl.argument", "maximum name edits must be between 0 and 255");
        out->text = arena_text(arena, state, parts[1]);
        out->max_edits = (uint8_t)edits;
        break;
    }
    case BIGIP_INVENTORY_ADDRESS: {
        const char *field = arena_text(arena, state, parts[2]);
        const char *domain = Tcl_GetString(parts[3]);
        out->text = arena_text(arena, state, parts[1]);
        out->field = *field ? field : NULL;
        if (strcmp(domain, "any") == 0) {
            out->domain = BIGIP_INVENTORY_ANY_DOMAIN;
        } else if (strcmp(domain, "unqualified") == 0) {
            out->domain = BIGIP_INVENTORY_UNQUALIFIED_DOMAIN;
        } else {
            uint64_t id;
            if (unsigned_in(interp, parts[3], &id, "expected any, unqualified or a numeric route domain") != TCL_OK)
                return TCL_ERROR;
            if (id > UINT32_MAX)
                return refuse(interp, "invalid", "bigip.tcl.argument", "inventory route domain exceeds 32 bits");
            out->domain = BIGIP_INVENTORY_EXACT_DOMAIN;
            out->route_domain = (uint32_t)id;
        }
        break;
    }
    default:
        out->field = arena_text(arena, state, parts[1]);
        if (out->type == BIGIP_INVENTORY_FIELD_EQUALS) {
            bigip_data *value = arena_alloc(arena, sizeof(*value));
            if (search_value_in(interp, state, arena, parts[2], value, 0) != TCL_OK) return TCL_ERROR;
            out->value = value;
        } else if (length == 3) {
            out->text = arena_text(arena, state, parts[2]);
        }
        break;
    }
    return TCL_OK;
}

int
cmd_inventory_search(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *snapshot = get_handle(interp, state, objv[0], INVENTORY_SNAPSHOT);
    uint32_t timeout;
    int projected;
    Tcl_Size length;
    Tcl_Obj **rows;
    if (snapshot == NULL || busy(interp, state) ||
        Tcl_ListObjGetElements(interp, objv[1], &length, &rows) != TCL_OK ||
        Tcl_GetBooleanFromObj(interp, objv[4], &projected) != TCL_OK ||
        limit_in(interp, objv[6], &timeout) != TCL_OK) return TCL_ERROR;

    Arena arena = {0};
    const char *kind = arena_text(&arena, state, objv[2]);
    const char *partition = arena_text(&arena, state, objv[3]);
    bigip_inventory_criterion *criteria = arena_alloc(&arena, (size_t)length * sizeof(*criteria));
    bigip_inventory_search_query query = {
        .kind = *kind ? kind : NULL,
        .partition = *partition ? partition : NULL,
        .criteria = criteria,
        .criterion_count = (size_t)length,
        .project_fields = projected != 0,
    };
    int status = texts_in(interp, state, &arena, objv[5], &query.fields, &query.field_count);
    for (Tcl_Size i = 0; status == TCL_OK && i < length; ++i)
        status = criterion_in(interp, state, &arena, rows[i], &criteria[i]);
    if (status == TCL_OK) {
        Wait wait = {.op = OP_INVENTORY_SEARCH, .subject = snapshot->pointer, .argument = &query};
        status = wait_for(interp, state, &wait, timeout);
        if (status == TCL_OK) Tcl_SetObjResult(interp, add_handle(state, INVENTORY_SCAN, wait.out, NULL));
    }
    arena_free(&arena);
    return status;
}

int
cmd_inventory_coverage(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *scan = get_handle(interp, state, objv[0], INVENTORY_SCAN);
    if (scan == NULL) return TCL_ERROR;
    Tcl_SetObjResult(interp, Tcl_NewBooleanObj(bigip_inventory_scan_has_coverage(scan->pointer)));
    return TCL_OK;
}

int
cmd_inventory_revision(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *first = get_handle(interp, state, objv[0], INVENTORY_SCAN);
    if (first == NULL) return TCL_ERROR;
    Handle *second = get_handle(interp, state, objv[1], INVENTORY_SCAN);
    if (second == NULL) return TCL_ERROR;
    Tcl_SetObjResult(interp, Tcl_NewBooleanObj(bigip_inventory_scans_share_revision(first->pointer, second->pointer)));
    return TCL_OK;
}

int
cmd_inventory_page(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *scan = get_handle(interp, state, objv[0], INVENTORY_SCAN);
    uint32_t timeout;
    InventoryPageInput input = {0};
    if (scan == NULL || busy(interp, state) || size_in(interp, objv[1], &input.limit) != TCL_OK ||
        limit_in(interp, objv[3], &timeout) != TCL_OK) return TCL_ERROR;
    if (*Tcl_GetString(objv[2]) != 0) {
        Handle *cursor = get_handle(interp, state, objv[2], INVENTORY_CURSOR);
        if (cursor == NULL) return TCL_ERROR;
        input.after = cursor->pointer;
    }
    Wait wait = {.op = OP_INVENTORY_PAGE, .subject = scan->pointer, .argument = &input};
    int status = wait_for(interp, state, &wait, timeout);
    if (status != TCL_OK) return status;
    const bigip_inventory_page *page = wait.out;
    Tcl_Obj *rows = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < bigip_inventory_page_count(page); ++i) {
        Tcl_ListObjAppendElement(NULL, rows, observation_out(state, bigip_inventory_page_at(page, i), NULL));
    }
    bigip_inventory_cursor *next = bigip_inventory_cursor_copy(bigip_inventory_page_next(page));
    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "rows", rows);
    put(result, "next", next == NULL ? Tcl_NewObj() : add_handle(state, INVENTORY_CURSOR, next, NULL));
    bigip_inventory_page_free(page);
    Tcl_SetObjResult(interp, result);
    return TCL_OK;
}

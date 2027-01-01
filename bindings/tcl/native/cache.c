/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The name of a driver, the names of objects, the caches of a device and the age of a view. */

#include "internal.h"

/* driver_name driver name */
int
cmd_driver_name(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *driver = get_handle(interp, state, objv[0], DRIVER);
    if (driver == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_error *error = NULL;
    bigip_result result = bigip_driver_set_name(driver->pointer, arena_text(&arena, state, objv[1]), &error);
    arena_free(&arena);
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

void
present_copy_free(PresentCopy *copy)
{
    bigip_key_free(copy->key);
    bigip_text_free(copy->version);
    ckfree((char *) copy);
}

/* present_copy device key timeout: a dictionary of the key and the version, which is empty for no copy. */
int
cmd_present_copy(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    bigip_key *original = NULL;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK ||
        key_in(interp, state, device->pointer, objv[1], &original) != TCL_OK) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_PRESENT_COPY, .subject = device->pointer, .argument = original};
    int status = wait_for(interp, state, &wait, limit);
    bigip_key_free(original);
    if (status != TCL_OK) {
        return status;
    }
    PresentCopy *copy = wait.out;
    Tcl_Obj *fields = Tcl_NewDictObj();
    if (copy->key != NULL) {
        Tcl_DictObjPut(NULL, fields, Tcl_NewStringObj("key", -1), key_out(state, copy->key));
        Tcl_DictObjPut(NULL, fields, Tcl_NewStringObj("version", -1), new_text(state, copy->version));
    }
    present_copy_free(copy);
    Tcl_SetObjResult(interp, fields);
    return TCL_OK;
}

/* names device kind timeout max_age_ms: the list of the refs. */
int
cmd_names(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    Names request = {0};
    uint32_t limit;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK ||
        unsigned_in(interp, objv[3], &request.max_age_ms,
                    "the maximum age takes a non-negative number of milliseconds") != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    request.kind = arena_text(&arena, state, objv[1]);
    Wait wait = {.op = OP_NAMES, .subject = device->pointer, .argument = &request};
    int status = wait_for(interp, state, &wait, limit);
    arena_free(&arena);
    if (status != TCL_OK) {
        return status;
    }
    bigip_keys *keys = wait.out;
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const size_t count = bigip_keys_count(keys);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, list, key_out(state, bigip_keys_at(keys, i)));
    }
    bigip_keys_free(keys);
    Tcl_SetObjResult(interp, list);
    return TCL_OK;
}

/* caches device: a list with a dictionary for each cache. */
int
cmd_caches(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    bigip_caches *caches = NULL;
    bigip_error *error = NULL;
    if (bigip_device_caches(device->pointer, &caches, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const size_t count = bigip_caches_count(caches);
    for (size_t i = 0; i < count; ++i) {
        const bigip_cache_status *cache = bigip_caches_at(caches, i);
        Tcl_Obj *value = Tcl_NewDictObj();
        put(value, "entries", Tcl_NewWideIntObj((Tcl_WideInt) cache->entries));
        put(value, "bytes", Tcl_NewWideIntObj((Tcl_WideInt) cache->bytes));
        put(value, "hits", Tcl_NewWideIntObj((Tcl_WideInt) cache->hits));
        put(value, "misses", Tcl_NewWideIntObj((Tcl_WideInt) cache->misses));
        put(value, "writes", Tcl_NewWideIntObj((Tcl_WideInt) cache->writes));
        Tcl_ListObjAppendElement(NULL, list, value);
    }
    bigip_caches_free(caches);
    Tcl_SetObjResult(interp, list);
    return TCL_OK;
}

/* clear_caches device */
int
cmd_clear_caches(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    return bigip_device_clear_caches(device->pointer, &error) == BIGIP_SUCCEEDED ? TCL_OK
                                                                                 : fail(interp, state, error);
}

/* view_read_at view: the ms since 1970, or an empty value. */
int
cmd_view_read_at(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) {
        return TCL_ERROR;
    }
    int64_t ms;
    if (bigip_view_read_at(view->pointer, &ms)) {
        Tcl_SetObjResult(interp, Tcl_NewWideIntObj((Tcl_WideInt) ms));
    }
    return TCL_OK;
}

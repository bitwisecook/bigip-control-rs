/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* Caches and lists of drivers, and what a device gives from them. */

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

/* An age in ms, or an empty value for each age that the caches permit. */
int
age_in(Tcl_Interp *interp, Tcl_Obj *value, uint64_t *age)
{
    Tcl_WideInt ms;
    if (Tcl_GetCharLength(value) == 0) {
        *age = BIGIP_ANY_AGE;
        return TCL_OK;
    }
    if (Tcl_GetWideIntFromObj(interp, value, &ms) != TCL_OK) {
        return TCL_ERROR;
    }
    if (ms < 0) {
        return invalid(interp, "an age is not negative");
    }
    *age = (uint64_t) ms;
    return TCL_OK;
}

/* driver_cached driver age bytes */
int
cmd_driver_cached(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *inner = get_handle(interp, state, objv[0], DRIVER);
    bigip_cache_options options = {0};
    Tcl_WideInt bytes;
    if (inner == NULL || age_in(interp, objv[1], &options.max_age_ms) != TCL_OK ||
        Tcl_GetWideIntFromObj(interp, objv[2], &bytes) != TCL_OK) {
        return TCL_ERROR;
    }
    if (bytes <= 0 || (uint64_t) bytes > SIZE_MAX) {
        return invalid(interp, "-max_bytes takes a number of bytes from 1");
    }
    options.max_bytes = (size_t) bytes;
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    if (bigip_driver_cached(inner->pointer, &options, &driver, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, DRIVER, driver, NULL));
    return TCL_OK;
}

/* driver_list drivers */
int
cmd_driver_list(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Tcl_Obj **items;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, objv[0], &count, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const bigip_driver **drivers = arena_alloc(&arena, (size_t) count * sizeof(bigip_driver *));
    for (Tcl_Size i = 0; i < count; ++i) {
        Handle *driver = get_handle(interp, state, items[i], DRIVER);
        if (driver == NULL) {
            arena_free(&arena);
            return TCL_ERROR;
        }
        drivers[i] = driver->pointer;
    }
    bigip_driver *list = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_driver_list(drivers, (size_t) count, &list, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, DRIVER, list, NULL));
    return TCL_OK;
}

/* names device kind timeout: the list of the refs. */
int
cmd_names(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Wait wait = {.op = OP_NAMES, .subject = device->pointer, .argument = arena_text(&arena, state, objv[1])};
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

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The table of handles of an interpreter, and the free of a handle. */

#include "internal.h"

#include "../../c/bigip/document.h"

/* Handles. */

static const char *const TYPE_NAMES[] = {"adaptor", "device", "transaction", "run", "prepared",
                                         "outcome", "fixture", "connection", "driver", "view", "bash-driver",
                                         "log-reader", "inventory-snapshot", "inventory-scan", "inventory-cursor", "inventory-set", "estate",
                                         "fast-application", "document"};

void
release_handle(Handle *handle)
{
    if (handle == NULL || --handle->refs > 0) {
        return;
    }
    switch (handle->type) {
    case ADAPTOR: bigip_adaptor_free(handle->pointer); break;
    case DEVICE: bigip_device_free(handle->pointer); break;
    case TRANSACTION: bigip_transaction_free(handle->pointer); break;
    case RUN: bigip_run_free(handle->pointer); break;
    case PREPARED: bigip_prepared_free(handle->pointer); break;
    case OUTCOME: bigip_outcome_free(handle->pointer); break;
    case FIXTURE: bigip_fixture_device_free(handle->pointer); break;
    case CONNECTION: bigip_connection_free(handle->pointer); break;
    case DRIVER: bigip_driver_free(handle->pointer); break;
    case BASH_DRIVER: bigip_bash_driver_free(handle->pointer); break;
    case VIEW: bigip_view_free(handle->pointer); break;
    case FAST_APPLICATION: bigip_fast_application_free(handle->pointer); break;
    case DOCUMENT: bigip_document_free(handle->pointer); break;
    case LOG_READER: bigip_log_reader_free(handle->pointer); break;
    case INVENTORY_SET: bigip_inventory_set_free(handle->pointer); break;
    case INVENTORY_SNAPSHOT: bigip_inventory_snapshot_free(handle->pointer); break;
    case INVENTORY_SCAN: bigip_inventory_scan_free(handle->pointer); break;
    case INVENTORY_CURSOR: bigip_inventory_cursor_free(handle->pointer); break;
    case ESTATE: bigip_estate_free(handle->pointer); break;
    }
    release_handle(handle->parent);
    Tcl_Free((char *) handle);
}

Tcl_Obj *
add_handle(State *state, Type type, void *pointer, Handle *parent)
{
    Handle *handle = (Handle *) Tcl_Alloc(sizeof(Handle));
    handle->type = type;
    handle->pointer = pointer;
    handle->refs = 1;
    handle->parent = parent;
    if (parent != NULL) {
        ++parent->refs;
    }
    Tcl_Obj *name = Tcl_ObjPrintf("bigip-%s-%lu", TYPE_NAMES[type], ++state->next);
    int created;
    Tcl_HashEntry *entry = Tcl_CreateHashEntry(&state->handles, Tcl_GetString(name), &created);
    Tcl_SetHashValue(entry, handle);
    return name;
}

Handle *
get_handle(Tcl_Interp *interp, State *state, Tcl_Obj *name, Type type)
{
    Tcl_HashEntry *entry = Tcl_FindHashEntry(&state->handles, Tcl_GetString(name));
    Handle *handle = entry != NULL ? (Handle *) Tcl_GetHashValue(entry) : NULL;
    if (handle == NULL || handle->type != type) {
        Tcl_Obj *message = Tcl_ObjPrintf("no %s handle %s", TYPE_NAMES[type], Tcl_GetString(name));
        Tcl_IncrRefCount(message);
        refuse(interp, "invalid", "bigip.tcl.handle", Tcl_GetString(message));
        Tcl_DecrRefCount(message);
        return NULL;
    }
    return handle;
}

void
delete_state(ClientData data, Tcl_Interp *interp)
{
    (void) interp;
    State *state = data;
    /* The callbacks of the handles cannot run now. */
    state->depth = 1;
    Tcl_HashSearch search;
    for (Tcl_HashEntry *entry = Tcl_FirstHashEntry(&state->handles, &search); entry != NULL;
         entry = Tcl_NextHashEntry(&search)) {
        release_handle((Handle *) Tcl_GetHashValue(entry));
    }
    Tcl_DeleteHashTable(&state->handles);
    Tcl_FreeEncoding(state->utf8);
    Tcl_Free((char *) state);
}

int
cmd_free(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    (void) interp;
    Tcl_HashEntry *entry = Tcl_FindHashEntry(&state->handles, Tcl_GetString(objv[0]));
    if (entry != NULL) {
        Handle *handle = Tcl_GetHashValue(entry);
        Tcl_DeleteHashEntry(entry);
        release_handle(handle);
    }
    return TCL_OK;
}

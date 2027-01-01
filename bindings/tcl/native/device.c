/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The subcommands of a device: keys, loads, statistics, transactions and ownership claims. */

#include "internal.h"

static Tcl_Obj *
claim_out(State *state, const bigip_claim *claim)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "authority", new_text(state, bigip_claim_authority(claim)));
    put(value, "key", key_out(state, bigip_claim_key(claim)));
    put(value, "owner", new_text(state, bigip_claim_owner(claim)));
    Tcl_Obj *managed = Tcl_NewListObj(0, NULL);
    size_t count = bigip_claim_managed_count(claim);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, managed, new_text(state, bigip_claim_managed_at(claim, i)));
    }
    put(value, "managed", managed);
    uint64_t revision;
    if (bigip_claim_revision(claim, &revision)) {
        put(value, "revision", new_revision(revision));
    }
    put(value, "digest", new_text(state, bigip_claim_digest(claim)));
    put(value, "actor", new_text(state, bigip_claim_actor(claim)));
    put(value, "approval", new_text(state, bigip_claim_approval(claim)));
    put(value, "at", Tcl_NewWideIntObj((Tcl_WideInt) bigip_claim_at(claim)));
    return value;
}

/* A list of the claims. With `each_key`, an empty value stands for a key without a claim. */
static Tcl_Obj *
claims_out(State *state, const bigip_claims *claims, bool each_key)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    size_t count = bigip_claims_count(claims);
    for (size_t i = 0; i < count; ++i) {
        const bigip_claim *claim = bigip_claims_at(claims, i);
        if (claim != NULL) {
            Tcl_ListObjAppendElement(NULL, list, claim_out(state, claim));
        } else if (each_key) {
            Tcl_ListObjAppendElement(NULL, list, Tcl_NewObj());
        }
    }
    return list;
}

int
cmd_authority(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_device_authority(device->pointer)));
    return TCL_OK;
}

int
cmd_key(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *parts[] = {objv[1], objv[2]};
    bigip_key *key = NULL;
    if (key_in(interp, state, device->pointer, Tcl_NewListObj(2, parts), &key) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, key_out(state, key));
    bigip_key_free(key);
    return TCL_OK;
}

/* The selection and wait of load and load_kept. */
static int
load(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], uint64_t max_age_ms)
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Load request = {.max_age_ms = max_age_ms};
    int whole, partial;
    uint32_t limit;
    if (Tcl_GetBooleanFromObj(interp, objv[4], &whole) != TCL_OK ||
        Tcl_GetBooleanFromObj(interp, objv[5], &partial) != TCL_OK || limit_in(interp, objv[6], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    request.options.whole = whole != 0;
    request.options.partial = partial != 0;
    Arena arena = {0};
    Tcl_Obj **items;
    Tcl_Size count = 0;
    int status = Tcl_ListObjGetElements(interp, objv[2], &count, &items);
    bigip_key **keys = arena_alloc(&arena, (size_t) count * sizeof(bigip_key *));
    for (Tcl_Size i = 0; status == TCL_OK && i < count; ++i) {
        status = key_in(interp, state, device->pointer, items[i], &keys[i]);
    }
    if (status == TCL_OK) {
        request.options.keys = (const bigip_key *const *) keys;
        request.options.key_count = (size_t) count;
        status = texts_in(interp, state, &arena, objv[1], &request.options.kinds, &request.options.kind_count);
    }
    if (status == TCL_OK) {
        status = texts_in(interp, state, &arena, objv[3], &request.options.follow, &request.options.follow_count);
    }
    if (status == TCL_OK) {
        Wait wait = {.op = OP_LOAD, .subject = device->pointer, .argument = &request};
        status = wait_for(interp, state, &wait, limit);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, add_handle(state, VIEW, wait.out, NULL));
        }
    }
    for (Tcl_Size i = 0; i < count; ++i) {
        bigip_key_free(keys[i]);
    }
    arena_free(&arena);
    return status;
}

/* load device kinds keys follow whole partial timeout */
int
cmd_load(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return load(interp, state, objv, 0);
}

/* load_kept device kinds keys follow whole partial timeout max_age_ms */
int
cmd_load_kept(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    uint64_t age;
    if (unsigned_in(interp, objv[7], &age, "the maximum observation age takes a non-negative number of milliseconds")
        != TCL_OK) {
        return TCL_ERROR;
    }
    return load(interp, state, objv, age);
}

int
cmd_statistics(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[3], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Handle *view = get_handle(interp, state, objv[1], VIEW);
    if (view == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const Statistics statistics = {view->pointer, arena_text(&arena, state, objv[2])};
    Wait wait = {.op = OP_STATISTICS, .subject = device->pointer, .argument = &statistics};
    int status = wait_for(interp, state, &wait, limit);
    if (status == TCL_OK) {
        Tcl_SetObjResult(interp, new_text(state, wait.out));
        bigip_text_free(wait.out);
    }
    arena_free(&arena);
    return status;
}

int
cmd_persistence_count(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    if (device == NULL || busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const char *query = arena_text(&arena, state, objv[1]);
    Wait wait = {.op = OP_PERSISTENCE_COUNT, .subject = device->pointer, .argument = query};
    int status = wait_for(interp, state, &wait, limit);
    if (status == TCL_OK) {
        Tcl_SetObjResult(interp, new_text(state, wait.out));
        bigip_text_free(wait.out);
    }
    arena_free(&arena);
    return status;
}

int
cmd_transaction(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    const char *id = Tcl_GetCharLength(objv[1]) > 0 ? arena_text(&arena, state, objv[1]) : NULL;
    bigip_result result = bigip_device_transaction(device->pointer, id, &tx, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

int
cmd_declared_workload(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const char *document = arena_text(&arena, state, objv[1]);
    const char *owner = arena_text(&arena, state, objv[2]);
    const char *id = Tcl_GetCharLength(objv[3]) > 0 ? arena_text(&arena, state, objv[3]) : NULL;
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_declared_workload(device->pointer, document, owner, id, &tx, &error);
    arena_free(&arena);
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
    const char *document = arena_text(&arena, state, objv[1]);
    const char *tenant = arena_text(&arena, state, objv[2]);
    const char *owner = arena_text(&arena, state, objv[3]);
    const char *id = Tcl_GetCharLength(objv[4]) > 0 ? arena_text(&arena, state, objv[4]) : NULL;
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_as3_workload(device->pointer, document, tenant, owner, id, &tx, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

int
cmd_restore(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_transaction *tx = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_device_restore(device->pointer, arena_text(&arena, state, objv[1]), &tx, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, TRANSACTION, tx, device));
    return TCL_OK;
}

/* The keys of a list, made by the device. The caller frees each one. */
static int
keys_in(Tcl_Interp *interp, State *state, Arena *arena, const bigip_device *device, Tcl_Obj *list,
        bigip_key ***keys, Tcl_Size *count)
{
    Tcl_Obj **items;
    *count = 0;
    if (Tcl_ListObjGetElements(interp, list, count, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    *keys = arena_alloc(arena, (size_t) *count * sizeof(bigip_key *));
    for (Tcl_Size i = 0; i < *count; ++i) {
        if (key_in(interp, state, device, items[i], &(*keys)[i]) != TCL_OK) {
            return TCL_ERROR;
        }
    }
    return TCL_OK;
}

static void
keys_free(bigip_key **keys, Tcl_Size count)
{
    for (Tcl_Size i = 0; keys != NULL && i < count; ++i) {
        bigip_key_free(keys[i]);
    }
}

/* adopt device keys owner managed actor approval expected timeout, and
 * relinquish device keys owner actor approval timeout */
static int
ownership(Tcl_Interp *interp, State *state, Handle *device, Operation op, Tcl_Obj *const objv[])
{
    uint32_t limit;
    Tcl_Obj *timeout = op == OP_ADOPT ? objv[7] : objv[5];
    if (limit_in(interp, timeout, &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Ownership ownership = {0};
    bigip_key **keys = NULL;
    Tcl_Size count = 0;
    int status = keys_in(interp, state, &arena, device->pointer, objv[1], &keys, &count);
    ownership.keys = (const bigip_key *const *) keys;
    ownership.count = (size_t) count;
    ownership.adoption.owner = arena_text(&arena, state, objv[2]);
    if (op == OP_ADOPT) {
        ownership.adoption.actor = arena_text(&arena, state, objv[4]);
        ownership.adoption.approval = arena_text(&arena, state, objv[5]);
        if (status == TCL_OK) {
            status = texts_in(interp, state, &arena, objv[3], &ownership.adoption.managed,
                              &ownership.adoption.managed_count);
        }
        if (status == TCL_OK) {
            /* An empty value has no view. */
            Handle *expected = Tcl_GetCharLength(objv[6]) > 0 ? get_handle(interp, state, objv[6], VIEW) : NULL;
            status = expected == NULL && Tcl_GetCharLength(objv[6]) > 0 ? TCL_ERROR : TCL_OK;
            ownership.adoption.expected = expected != NULL ? expected->pointer : NULL;
        }
    } else {
        ownership.adoption.actor = arena_text(&arena, state, objv[3]);
        ownership.adoption.approval = arena_text(&arena, state, objv[4]);
    }
    if (status == TCL_OK) {
        Wait wait = {.op = op, .subject = device->pointer, .argument = &ownership};
        status = wait_for(interp, state, &wait, limit);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, claims_out(state, wait.out, false));
            bigip_claims_free(wait.out);
        }
    }
    keys_free(keys, count);
    arena_free(&arena);
    return status;
}

int
cmd_adopt(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    return ownership(interp, state, device, OP_ADOPT, objv);
}

int
cmd_relinquish(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    return ownership(interp, state, device, OP_RELINQUISH, objv);
}

/* The claim of each key, or an empty value. It reads the journal only. */
int
cmd_claims(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    if (device == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_key **keys = NULL;
    Tcl_Size count = 0;
    int status = keys_in(interp, state, &arena, device->pointer, objv[1], &keys, &count);
    if (status == TCL_OK) {
        bigip_claims *claims = NULL;
        bigip_error *error = NULL;
        if (bigip_device_claims(device->pointer, (const bigip_key *const *) keys, (size_t) count, &claims, &error)
            != BIGIP_SUCCEEDED) {
            status = fail(interp, state, error);
        } else {
            Tcl_SetObjResult(interp, claims_out(state, claims, true));
            bigip_claims_free(claims);
        }
    }
    keys_free(keys, count);
    arena_free(&arena);
    return status;
}

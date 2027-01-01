/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"
#include "../../c/bigip/profile.h"
#include <limits.h>

static const char *const DATASETS[] = {"cpu", "memory", "throughput", "connections", NULL};
static const char *const CONSISTENCY[] = {"unverified", "immutable-snapshot", "coordinated-read", NULL};

typedef struct {
    Tcl_Interp *interp;
    State *state;
    Tcl_Obj *prefix;
} Provider;

static Tcl_Obj *
field(Tcl_Interp *interp, Tcl_Obj *dict, const char *name)
{
    Tcl_Obj *key = Tcl_NewStringObj(name, -1), *value = NULL;
    Tcl_IncrRefCount(key);
    int status = Tcl_DictObjGet(interp, dict, key, &value);
    Tcl_DecrRefCount(key);
    return status == TCL_OK ? value : NULL;
}

static bigip_bytes
text_in(State *state, Arena *memory, Tcl_Obj *value)
{
    Tcl_Size length;
    const char *text = Tcl_GetStringFromObj(value, &length);
    Tcl_DString converted;
    Tcl_UtfToExternalDString(state->utf8, text, length, &converted);
    size_t size = (size_t) Tcl_DStringLength(&converted);
    uint8_t *copy = arena_alloc(memory, size);
    memcpy(copy, Tcl_DStringValue(&converted), size);
    Tcl_DStringFree(&converted);
    return (bigip_bytes){copy, size};
}

static Tcl_Obj *
text_out(State *state, bigip_bytes text)
{
    Tcl_DString converted;
    Tcl_ExternalToUtfDString(state->utf8, (const char *) text.data, (Tcl_Size) text.length, &converted);
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&converted), Tcl_DStringLength(&converted));
    Tcl_DStringFree(&converted);
    return value;
}

static bool
origin_in(Provider *provider, Arena *memory, Tcl_Obj *value, bigip_rrd_origin *origin)
{
    const char *names[] = {"authority", "member", "version", "build", "boot_id"};
    bigip_bytes *fields[] = {&origin->authority, &origin->device.member, &origin->device.version,
                            &origin->device.build, &origin->boot_id};
    for (size_t i = 0; i < sizeof fields / sizeof *fields; ++i) {
        Tcl_Obj *part = field(provider->interp, value, names[i]);
        if (part == NULL) return false;
        *fields[i] = text_in(provider->state, memory, part);
        if (memchr(fields[i]->data, '\0', fields[i]->length)) return false;
    }
    return true;
}

static Tcl_Obj *
origin_out(State *state, const bigip_rrd_origin *origin)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "authority", text_out(state, origin->authority));
    put(value, "member", text_out(state, origin->device.member));
    put(value, "version", text_out(state, origin->device.version));
    put(value, "build", text_out(state, origin->device.build));
    put(value, "boot_id", text_out(state, origin->boot_id));
    return value;
}

/* Evaluate a command prefix with structured arguments, with no script interpolation. */
static bool
invoke(Provider *provider, Tcl_Obj *prefix, const char *method, Tcl_Size argc, Tcl_Obj *const args[])
{
    Tcl_Interp *interp = provider->interp;
    Tcl_Obj *command = Tcl_DuplicateObj(prefix);
    Tcl_IncrRefCount(command);
    Tcl_ListObjAppendElement(NULL, command, Tcl_NewStringObj(method, -1));
    for (Tcl_Size i = 0; i < argc; ++i) {
        Tcl_ListObjAppendElement(NULL, command, args[i]);
    }
    Tcl_Obj **elements;
    Tcl_Size count;
    bool ok = Tcl_ListObjGetElements(interp, command, &count, &elements) == TCL_OK
        && Tcl_EvalObjv(interp, count, elements, TCL_EVAL_GLOBAL) == TCL_OK;
    Tcl_DecrRefCount(command);
    return ok;
}

static bool
prefix_ok(Tcl_Interp *interp, Tcl_Obj *prefix)
{
    Tcl_Size count;
    return Tcl_ListObjLength(interp, prefix, &count) == TCL_OK && count > 0;
}

static bool
read_origin(void *context, bigip_rrd_origin_answer *answer)
{
    Provider *provider = context;
    Arena memory = {0};
    bigip_rrd_origin origin;
    bool ok = bigip_rrd_origin_active(answer)
        && invoke(provider, provider->prefix, "origin", 0, NULL)
        && origin_in(provider, &memory, Tcl_GetObjResult(provider->interp), &origin)
        && bigip_rrd_origin_set(answer, &origin);
    arena_free(&memory);
    return ok;
}

static bool
finish_copy(Provider *provider, Tcl_Obj *snapshot, bigip_rrd_transfer *transfer)
{
    Tcl_Interp *interp = provider->interp;
    if (!invoke(provider, snapshot, "receipt", 0, NULL)) return false;
    Tcl_Obj *value = Tcl_GetObjResult(interp);
    Tcl_IncrRefCount(value);
    Tcl_Obj *origin = field(interp, value, "origin");
    Tcl_Obj *dataset = field(interp, value, "dataset");
    Tcl_Obj *consistency = field(interp, value, "consistency");
    Tcl_Obj *length = field(interp, value, "length");
    Tcl_Obj *digest = field(interp, value, "sha256");
    bigip_rrd_receipt receipt;
    uint64_t size;
    int data_id, consistency_id;
    Arena memory = {0};
    bool ok = origin && dataset && consistency && length && digest
        && origin_in(provider, &memory, origin, &receipt.origin)
        && Tcl_GetIndexFromObj(interp, dataset, DATASETS, "dataset", TCL_EXACT, &data_id) == TCL_OK
        && Tcl_GetIndexFromObj(interp, consistency, CONSISTENCY, "consistency", TCL_EXACT, &consistency_id) == TCL_OK
        && unsigned_in(interp, length, &size, "the RRD length must be unsigned") == TCL_OK
        && size <= INT_MAX;
    if (ok) {
        receipt.dataset = (bigip_rrd_dataset) data_id;
        receipt.consistency = (bigip_rrd_consistency) consistency_id;
        receipt.length = (size_t) size;
        receipt.sha256 = text_in(provider->state, &memory, digest);
        ok = bigip_rrd_transfer_finish(transfer, &receipt);
    }
    arena_free(&memory);
    Tcl_DecrRefCount(value);
    return ok;
}

static bool
copy_image(void *context, const bigip_rrd_origin *expected, bigip_rrd_dataset dataset,
           size_t remaining, bigip_rrd_transfer *transfer)
{
    Provider *provider = context;
    Tcl_Interp *interp = provider->interp;
    if (!bigip_rrd_transfer_active(transfer)) return false;
    Tcl_Obj *arguments[] = {origin_out(provider->state, expected), Tcl_NewStringObj(DATASETS[dataset], -1),
                            Tcl_NewWideIntObj((Tcl_WideInt) remaining)};
    if (!invoke(provider, provider->prefix, "open", 3, arguments)) return false;
    Tcl_Obj *snapshot = Tcl_GetObjResult(interp);
    Tcl_IncrRefCount(snapshot);
    if (!prefix_ok(interp, snapshot)) {
        Tcl_DecrRefCount(snapshot);
        return false;
    }
    bool finished = false;
    while (bigip_rrd_transfer_active(transfer)) {
        size_t limit = remaining >= 65536 ? 65536 : remaining + 1;
        Tcl_Obj *count = Tcl_NewWideIntObj((Tcl_WideInt) limit);
        if (!invoke(provider, snapshot, "read", 1, &count)) break;
        Tcl_Size length;
        const unsigned char *data = Tcl_GetByteArrayFromObj(Tcl_GetObjResult(interp), &length);
        if (length == 0) {
            finished = bigip_rrd_transfer_active(transfer) && finish_copy(provider, snapshot, transfer);
            break;
        }
        if ((size_t) length > limit || !bigip_rrd_transfer_write(transfer, (bigip_bytes){data, (size_t) length})) {
            break;
        }
        remaining -= (size_t) length;
    }
    bool closed = invoke(provider, snapshot, "close", 0, NULL);
    Tcl_DecrRefCount(snapshot);
    return finished && closed;
}

int
cmd_rrd_archive(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    int dataset;
    uint32_t timeout;
    uint64_t max_bytes;
    if (device == NULL || busy(interp, state)
        || Tcl_GetIndexFromObj(interp, objv[2], DATASETS, "dataset", TCL_EXACT, &dataset) != TCL_OK
        || unsigned_in(interp, objv[3], &max_bytes, "the RRD byte limit must be unsigned") != TCL_OK
        || limit_in(interp, objv[5], &timeout) != TCL_OK) return TCL_ERROR;
    if (max_bytes == 0 || max_bytes > INT_MAX || !prefix_ok(interp, objv[4])) {
        return invalid(interp, "expected a positive RRD byte limit and a provider command prefix");
    }
    Provider provider = {interp, state, objv[4]};
    Arena memory = {0};
    bigip_rrd_origin expected;
    if (!origin_in(&provider, &memory, objv[1], &expected)) {
        arena_free(&memory);
        return invalid(interp, "expected authority, member, version, build and boot_id in the RRD origin");
    }
    const bigip_rrd_provider callbacks = {&provider, read_origin, copy_image};
    bigip_call *call = bigip_call_new(timeout);
    bigip_rrd_archive *archive = NULL;
    bigip_error *error = NULL;
    if (call == NULL) {
        arena_free(&memory);
        return refuse(interp, "internal", "bigip.tcl.internal", "cannot allocate an RRD call");
    }
    Tcl_Preserve(interp);
    ++device->refs;
    ++state->depth;
    const bigip_result result = bigip_device_rrd_archive(device->pointer, &expected, (bigip_rrd_dataset) dataset,
        (size_t) max_bytes, &callbacks, call, &archive, &error);
    --state->depth;
    release_handle(device);
    bigip_call_free(call);
    arena_free(&memory);
    int status = TCL_OK;
    if (result != BIGIP_SUCCEEDED) {
        status = fail(interp, state, error);
    } else {
        bigip_rrd_receipt view;
        if (!bigip_rrd_archive_receipt(archive, &view)) {
            status = refuse(interp, "internal", "bigip.tcl.internal", "the native archive has no receipt");
        } else {
            Tcl_Obj *receipt = Tcl_NewDictObj();
            put(receipt, "origin", origin_out(state, &view.origin));
            put(receipt, "dataset", Tcl_NewStringObj(DATASETS[view.dataset], -1));
            put(receipt, "consistency", Tcl_NewStringObj(CONSISTENCY[view.consistency], -1));
            put(receipt, "length", Tcl_NewWideIntObj((Tcl_WideInt) view.length));
            put(receipt, "sha256", text_out(state, view.sha256));
            Tcl_Obj *output = Tcl_NewDictObj();
            put(output, "bytes", new_bytes(bigip_rrd_archive_bytes(archive)));
            put(output, "receipt", receipt);
            Tcl_SetObjResult(interp, output);
        }
    }
    bigip_rrd_archive_free(archive);
    Tcl_Release(interp);
    return status;
}

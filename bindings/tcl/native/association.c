/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"
#include "../../c/bigip/association.h"

typedef struct {
    Tcl_Interp *interp;
    State *state;
    Tcl_Obj *prefix;
    const bigip_call *call;
    Tcl_InterpState interruption;
} AssociationResolver;

static Tcl_Obj *
field(Tcl_Obj *dictionary, const char *name)
{
    Tcl_Obj *key = Tcl_NewStringObj(name, -1), *value = NULL;
    Tcl_IncrRefCount(key);
    int status = Tcl_DictObjGet(NULL, dictionary, key, &value);
    Tcl_DecrRefCount(key);
    return status == TCL_OK ? value : NULL;
}

/* Match an exact record. Required fields precede optional ones. */
static bool
fields(Tcl_Obj *dictionary, const char *const names[], size_t count, size_t required, Tcl_Obj *values[])
{
    Tcl_Size size;
    if (Tcl_DictObjSize(NULL, dictionary, &size) != TCL_OK) return false;
    size_t found = 0;
    for (size_t i = 0; i < count; ++i) {
        values[i] = field(dictionary, names[i]);
        if (values[i] != NULL) {
            ++found;
        } else if (i < required) {
            return false;
        }
    }
    return found == (size_t) size;
}

static bool
plain_text(Tcl_Obj *value)
{
    Tcl_Size count;
    const Tcl_UniChar *characters = Tcl_GetUnicodeFromObj(value, &count);
    for (Tcl_Size i = 0; i < count; ++i) {
        if (characters[i] == 0) return false;
    }
    return true;
}

static bool
text_in(Arena *arena, State *state, Tcl_Obj *value, const char **text)
{
    if (value != NULL && !plain_text(value)) return false;
    *text = value == NULL ? NULL : arena_text(arena, state, value);
    return true;
}

/* Check every name before the C string conversion in the common key parser. */
static bool
plain_key(Tcl_Obj *key)
{
    for (;;) {
        Tcl_Size count;
        Tcl_Obj **parts;
        if (Tcl_ListObjGetElements(NULL, key, &count, &parts) != TCL_OK ||
            (count != 2 && count != 3) || !plain_text(parts[0]) || !plain_text(parts[1])) return false;
        if (count == 2) return true;
        key = parts[2];
    }
}

static bool
workload_in(State *state, Arena *arena, Tcl_Obj *value, bigip_workload_id *workload)
{
    const char *names[] = {"provider", "name"};
    Tcl_Obj *parts[2];
    return fields(value, names, 2, 2, parts) && text_in(arena, state, parts[0], &workload->provider)
        && text_in(arena, state, parts[1], &workload->name);
}

static bool
object_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_association_object *object)
{
    const char *names[] = {"authority", "key"};
    Tcl_Obj *parts[2];
    bigip_key *key = NULL;
    if (!fields(value, names, 2, 2, parts) || !text_in(arena, state, parts[0], &object->authority) ||
        !plain_key(parts[1]) || key_in(interp, state, NULL, parts[1], &key) != TCL_OK) return false;
    object->key = key;
    return true;
}

static bool
lookup_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_association_lookup *lookup)
{
    const char *names[] = {"workload", "object"};
    Tcl_Obj *parts[2];
    if (!fields(value, names, 2, 0, parts) || (parts[0] == NULL) == (parts[1] == NULL)) return false;
    if (parts[0] != NULL) {
        lookup->by = BIGIP_ASSOCIATION_BY_WORKLOAD;
        return workload_in(state, arena, parts[0], &lookup->workload);
    }
    lookup->by = BIGIP_ASSOCIATION_BY_OBJECT;
    return object_in(interp, state, arena, parts[1], &lookup->object);
}

static Tcl_Obj *
workload_out(State *state, const bigip_workload_id *workload)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "provider", new_text(state, workload->provider));
    put(value, "name", new_text(state, workload->name));
    return value;
}

static Tcl_Obj *
object_out(State *state, const bigip_association_object *object)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "authority", new_text(state, object->authority));
    put(value, "key", key_out(state, object->key));
    return value;
}

static Tcl_Obj *
lookup_out(State *state, const bigip_association_lookup *lookup)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    if (lookup->by == BIGIP_ASSOCIATION_BY_WORKLOAD) {
        put(value, "workload", workload_out(state, &lookup->workload));
    } else {
        put(value, "object", object_out(state, &lookup->object));
    }
    return value;
}

static bool
row_in(AssociationResolver *resolver, Arena *arena, Tcl_Obj *value, bigip_workload_association *row)
{
    const char *names[] = {"workload", "object", "ambiguity"};
    Tcl_Obj *parts[3];
    State *state = resolver->state;
    return fields(value, names, 3, 2, parts) && workload_in(state, arena, parts[0], &row->workload)
        && text_in(arena, state, parts[2], &row->ambiguity)
        && object_in(resolver->interp, state, arena, parts[1], &row->object);
}

static bool
source_in(AssociationResolver *resolver, bigip_association_answer *answer, Tcl_Obj *value)
{
    const char *names[] = {"source", "associations", "revision", "partial_reason"};
    Tcl_Obj *parts[4], **items;
    Tcl_Size count;
    if (!fields(value, names, 4, 2, parts) ||
        Tcl_ListObjGetElements(NULL, parts[1], &count, &items) != TCL_OK ||
        (size_t) count > INT_MAX / sizeof(bigip_workload_association)) return false;

    Arena arena = {0};
    State *state = resolver->state;
    bigip_association_evidence evidence;
    bool ok = text_in(&arena, state, parts[0], &evidence.source)
        && text_in(&arena, state, parts[2], &evidence.revision)
        && text_in(&arena, state, parts[3], &evidence.partial_reason);
    bigip_workload_association *rows = NULL;
    Tcl_Size read = 0;
    if (ok && count != 0) {
        rows = arena_alloc(&arena, (size_t) count * sizeof(*rows));
        while (ok && read < count) {
            ok = bigip_association_answer_active(answer) && row_in(resolver, &arena, items[read], &rows[read]);
            if (ok) ++read;
        }
    }
    if (ok) ok = bigip_association_answer_add(answer, &evidence, rows, (size_t) count);
    for (Tcl_Size i = 0; i < read; ++i) bigip_key_free((bigip_key *) rows[i].object.key);
    arena_free(&arena);
    return ok;
}

static bool
is_cancel(Tcl_Interp *interp)
{
    Tcl_Obj *options = Tcl_GetReturnOptions(interp, TCL_ERROR);
    Tcl_IncrRefCount(options);
    Tcl_Obj *code = field(options, "-errorcode"), **parts;
    Tcl_Size count;
    bool cancelled = code != NULL && Tcl_ListObjGetElements(NULL, code, &count, &parts) == TCL_OK
        && count >= 2 && strcmp(Tcl_GetString(parts[0]), "TCL") == 0
        && strcmp(Tcl_GetString(parts[1]), "CANCEL") == 0;
    Tcl_DecrRefCount(options);
    return cancelled;
}

/* The association ABI calls the resolver synchronously on this interpreter's thread. */
static bool
observe(void *context, const bigip_association_lookup *lookup, bigip_association_answer *answer)
{
    if (!bigip_association_answer_active(answer)) return false;
    AssociationResolver *resolver = context;
    Tcl_Interp *interp = resolver->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    Tcl_Obj *command = Tcl_DuplicateObj(resolver->prefix), **words;
    Tcl_IncrRefCount(command);
    Tcl_ListObjAppendElement(NULL, command, lookup_out(resolver->state, lookup));
    Tcl_Size argc;
    Tcl_ListObjGetElements(NULL, command, &argc, &words);
    int status = Tcl_EvalObjv(interp, argc, words, TCL_EVAL_GLOBAL);
    Tcl_DecrRefCount(command);
    if (status == TCL_ERROR && is_cancel(interp)) {
        resolver->interruption = Tcl_SaveInterpState(interp, status);
        bigip_call_cancel(resolver->call);
    }
    bool ok = status == TCL_OK && bigip_association_answer_active(answer);
    if (ok) {
        Tcl_Obj *reply = Tcl_GetObjResult(interp), **sources;
        Tcl_IncrRefCount(reply);
        Tcl_Size count;
        ok = Tcl_ListObjGetElements(NULL, reply, &count, &sources) == TCL_OK;
        for (Tcl_Size i = 0; ok && i < count; ++i) ok = source_in(resolver, answer, sources[i]);
        Tcl_DecrRefCount(reply);
    }
    Tcl_RestoreInterpState(interp, saved);
    return ok;
}

static int
report_out(Tcl_Interp *interp, State *state, const bigip_association_report *report)
{
    bigip_association_lookup lookup;
    if (!bigip_association_report_lookup(report, &lookup)) {
        return refuse(interp, "internal", "bigip.tcl.internal", "missing native association lookup");
    }
    Tcl_Obj *value = Tcl_NewDictObj(), *sources = Tcl_NewListObj(0, NULL);
    Tcl_IncrRefCount(value);
    put(value, "lookup", lookup_out(state, &lookup));
    put(value, "sources", sources);
    bool ok = true;
    for (size_t i = 0; ok && i < bigip_association_report_count(report); ++i) {
        bigip_association_evidence evidence;
        size_t count;
        ok = bigip_association_report_source_at(report, i, &evidence, &count);
        if (!ok) break;
        Tcl_Obj *source = Tcl_NewDictObj(), *rows = Tcl_NewListObj(0, NULL);
        put(source, "source", new_text(state, evidence.source));
        if (evidence.revision != NULL) put(source, "revision", new_text(state, evidence.revision));
        if (evidence.partial_reason != NULL) put(source, "partial_reason", new_text(state, evidence.partial_reason));
        put(source, "associations", rows);
        Tcl_ListObjAppendElement(NULL, sources, source);
        for (size_t j = 0; ok && j < count; ++j) {
            bigip_workload_association association;
            ok = bigip_association_report_association_at(report, i, j, &association);
            if (!ok) break;
            Tcl_Obj *row = Tcl_NewDictObj();
            put(row, "workload", workload_out(state, &association.workload));
            put(row, "object", object_out(state, &association.object));
            if (association.ambiguity != NULL) put(row, "ambiguity", new_text(state, association.ambiguity));
            Tcl_ListObjAppendElement(NULL, rows, row);
        }
    }
    if (ok) Tcl_SetObjResult(interp, value);
    Tcl_DecrRefCount(value);
    return ok ? TCL_OK : refuse(interp, "internal", "bigip.tcl.internal", "incomplete native association report");
}

int
cmd_connected_estate(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL || busy(interp, state)) return TCL_ERROR;
    bigip_estate *estate = NULL;
    bigip_error *error = NULL;
    if (bigip_estate_open(adaptor->pointer, NULL, 0, &estate, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, ESTATE, estate, adaptor));
    return TCL_OK;
}

int
cmd_workload_associations(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *estate = get_handle(interp, state, objv[0], ESTATE);
    uint32_t timeout;
    Tcl_Size prefix_length;
    if (estate == NULL || busy(interp, state) || limit_in(interp, objv[3], &timeout) != TCL_OK) return TCL_ERROR;
    if (Tcl_ListObjLength(NULL, objv[2], &prefix_length) != TCL_OK || prefix_length == 0) {
        return invalid(interp, "expected a workload association resolver command prefix");
    }
    Arena arena = {0};
    bigip_association_lookup lookup = {0};
    if (!lookup_in(interp, state, &arena, objv[1], &lookup)) {
        arena_free(&arena);
        return invalid(interp, "expected exactly one workload or authority-qualified object");
    }
    bigip_call *call = bigip_call_new(timeout);
    if (call == NULL) {
        bigip_key_free((bigip_key *) lookup.object.key);
        arena_free(&arena);
        return refuse(interp, "internal", "bigip.tcl.internal", "cannot allocate an association call");
    }
    AssociationResolver resolver = {.interp = interp, .state = state, .prefix = objv[2], .call = call};
    const bigip_association_resolver callbacks = {&resolver, observe};
    bigip_association_report *report = NULL;
    bigip_error *error = NULL;
    Tcl_Preserve(interp);
    ++estate->refs;
    ++state->depth;
    bigip_result result = bigip_estate_workload_associations(estate->pointer, &lookup, &callbacks, call, &report, &error);
    --state->depth;
    release_handle(estate);
    bigip_call_free(call);
    bigip_key_free((bigip_key *) lookup.object.key);
    arena_free(&arena);

    int status;
    if (resolver.interruption != NULL) {
        bigip_error_free(error);
        status = Tcl_RestoreInterpState(interp, resolver.interruption);
    } else {
        status = result == BIGIP_SUCCEEDED ? report_out(interp, state, report) : fail(interp, state, error);
    }
    bigip_association_report_free(report);
    Tcl_Release(interp);
    return status;
}

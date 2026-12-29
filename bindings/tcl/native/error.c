/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The errors of the library and of the binding, as Tcl errors and values. */

#include "internal.h"

/* Errors. -errorcode is {BIGIP TYPE code fields}, as in docs/design/errors.md. */

/* The POSIX name of the class, such as ECONNREFUSED, or NULL. An error in doubt and a partial error
 * have none, because they are never a network failure or a timeout. */
static const char *
error_errno(const bigip_error *error)
{
    const char *kind = bigip_error_kind(error);
    int number = bigip_error_errno(error);
    if (number == 0 || bigip_error_is_in_doubt(error) || (kind != NULL && strcmp(kind, "partial") == 0)) {
        return NULL;
    }
    int saved = Tcl_GetErrno();
    Tcl_SetErrno(number);
    const char *name = Tcl_ErrnoId();
    Tcl_SetErrno(saved);
    return name;
}

static Tcl_Obj *
error_fields(State *state, const bigip_error *error)
{
    Tcl_Obj *fields = Tcl_NewDictObj();
    put(fields, "class", new_text(state, bigip_error_class(error)));
    put(fields, "kind", new_text(state, bigip_error_kind(error)));
    put(fields, "code", new_text(state, bigip_error_code(error)));
    put(fields, "retry", new_text(state, bigip_error_retry(error)));
    put(fields, "delivery", new_text(state, bigip_error_delivery(error)));
    put(fields, "retryable", Tcl_NewBooleanObj(bigip_error_retryable(error)));
    const char *optional[][2] = {
        {"run", bigip_error_run(error)},
        {"attempt", bigip_error_attempt(error)},
        {"winner", bigip_error_winner(error)},
        {"operation", bigip_error_operation(error)},
        {"device", bigip_error_device(error)},
        {"source", bigip_error_source(error)},
        {"step", bigip_error_step(error)},
        {"errno", error_errno(error)},
    };
    for (size_t i = 0; i < sizeof optional / sizeof optional[0]; ++i) {
        if (optional[i][1] != NULL) {
            put(fields, optional[i][0], new_text(state, optional[i][1]));
        }
    }
    if (bigip_error_native_status(error) != 0) {
        put(fields, "status", Tcl_NewIntObj(bigip_error_native_status(error)));
    }
    if (bigip_error_retry_after(error) != 0) {
        put(fields, "retry_after", Tcl_NewWideIntObj((Tcl_WideInt) bigip_error_retry_after(error)));
    }
    put(fields, "attempts", Tcl_NewWideIntObj((Tcl_WideInt) bigip_error_attempts(error)));
    put(fields, "in_doubt", Tcl_NewBooleanObj(bigip_error_is_in_doubt(error)));
    const bigip_error *cause = bigip_error_cause(error);
    if (cause != NULL) {
        put(fields, "cause", error_value(state, cause));
    }
    const size_t count = bigip_error_outcome_count(error);
    if (count != 0) {
        Tcl_Obj *outcomes = Tcl_NewListObj(0, NULL);
        for (size_t i = 0; i < count; ++i) {
            const bigip_error *failure = bigip_error_outcome_error(error, i);
            Tcl_ListObjAppendElement(NULL, outcomes,
                                     new_text(state, bigip_error_outcome_name(error, i)));
            Tcl_ListObjAppendElement(NULL, outcomes,
                                     failure == NULL ? Tcl_NewObj() : error_value(state, failure));
        }
        put(fields, "outcomes", outcomes);
    }
    return fields;
}

/* A problem as a value, such as a blocker of a preview: its fields and its message. */
Tcl_Obj *
error_value(State *state, const bigip_error *error)
{
    Tcl_Obj *value = error_fields(state, error);
    put(value, "message", new_text(state, bigip_error_message(error)));
    return value;
}

static Tcl_Obj *
upper(const char *text)
{
    Tcl_DString copy;
    Tcl_DStringInit(&copy);
    Tcl_DStringAppend(&copy, text, -1);
    Tcl_Size length = (Tcl_Size) Tcl_UtfToUpper(Tcl_DStringValue(&copy));
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&copy), length);
    Tcl_DStringFree(&copy);
    return value;
}

static Tcl_Obj *
error_type(const bigip_error *error)
{
    const char *kind = bigip_error_kind(error);
    if (kind != NULL && strcmp(kind, "in-doubt") == 0) {
        return Tcl_NewStringObj("IN-DOUBT", -1);
    }
    if (kind != NULL && strcmp(kind, "partial") == 0) {
        return Tcl_NewStringObj("PARTIAL", -1);
    }
    const char *class = bigip_error_class(error);
    return upper(class != NULL ? class : "internal");
}

/* The value of -errorcode for an error. */
Tcl_Obj *
error_code(State *state, const bigip_error *error)
{
    Tcl_Obj *parts[] = {
        Tcl_NewStringObj("BIGIP", -1), error_type(error), new_text(state, bigip_error_code(error)),
        error_fields(state, error),
    };
    return Tcl_NewListObj(4, parts);
}

/* Frees the error. The message and the detail can be NULL. */
static int
fail_with(Tcl_Interp *interp, State *state, bigip_error *error, Tcl_Obj *message, Tcl_Obj *detail)
{
    if (error == NULL) {
        Tcl_SetObjResult(interp, Tcl_NewStringObj("the library failed without an error", -1));
        Tcl_SetErrorCode(interp, "BIGIP", "INTERNAL", "bigip.tcl.internal", NULL);
        return TCL_ERROR;
    }
    Tcl_Obj *fields = error_fields(state, error);
    if (detail != NULL) {
        put(fields, "detail", detail);
    }
    Tcl_Obj *parts[] = {
        Tcl_NewStringObj("BIGIP", -1), error_type(error), new_text(state, bigip_error_code(error)), fields,
    };
    Tcl_SetObjResult(interp, message != NULL ? message : new_text(state, bigip_error_message(error)));
    Tcl_SetObjErrorCode(interp, Tcl_NewListObj(4, parts));
    bigip_error_free(error);
    return TCL_ERROR;
}

/* Frees the error. */
int
fail(Tcl_Interp *interp, State *state, bigip_error *error)
{
    return fail_with(interp, state, error, NULL, NULL);
}

/* The error of an operation of the binding protocol: its record, its message and its detail, or NULL. */
int
fail_record(Tcl_Interp *interp, State *state, Tcl_Obj *record, Tcl_Obj *message, Tcl_Obj *detail)
{
    Arena arena = {0};
    bigip_error *error = bigip_error_from_record(arena_text(&arena, state, record));
    arena_free(&arena);
    return fail_with(interp, state, error, message, detail);
}

/* An error of the binding, with the same form as an error of the library. */
int
refuse(Tcl_Interp *interp, const char *class, const char *code, const char *message)
{
    Tcl_Obj *fields = Tcl_NewDictObj();
    put(fields, "class", Tcl_NewStringObj(class, -1));
    put(fields, "kind", Tcl_NewStringObj("error", -1));
    put(fields, "code", Tcl_NewStringObj(code, -1));
    put(fields, "retry", Tcl_NewStringObj("never", -1));
    put(fields, "delivery", Tcl_NewStringObj("not-sent", -1));
    put(fields, "retryable", Tcl_NewBooleanObj(0));
    Tcl_Obj *parts[] = {Tcl_NewStringObj("BIGIP", -1), upper(class), Tcl_NewStringObj(code, -1), fields};
    Tcl_SetObjResult(interp, Tcl_NewStringObj(message, -1));
    Tcl_SetObjErrorCode(interp, Tcl_NewListObj(4, parts));
    return TCL_ERROR;
}

int
invalid(Tcl_Interp *interp, const char *message)
{
    return refuse(interp, "invalid", "bigip.tcl.argument", message);
}

/* The error of a record from another process: the command fails with it. */
int
cmd_raise(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    bigip_error *error = bigip_error_from_record(arena_text(&arena, state, objv[0]));
    arena_free(&arena);
    if (error == NULL) {
        return invalid(interp, "the text is not the record of an error");
    }
    return fail(interp, state, error);
}

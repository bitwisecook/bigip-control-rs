/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* An exchange, a resolver and a credentials command of the program, which run on the thread of
 * their interpreter. */

#include "internal.h"

/* The state of the interpreter of a callback, if the callback can run now: on its thread, in an
 * interpreter that exists. */
static State *
callback_state(const Callback *callback)
{
    if (Tcl_GetCurrentThread() != callback->thread || Tcl_InterpDeleted(callback->interp)) {
        return NULL;
    }
    return Tcl_GetAssocData(callback->interp, STATE_KEY, NULL);
}

/* Runs a command prefix with more arguments, at the global level. */
static int
call_back(Tcl_Interp *interp, State *state, Tcl_Obj *prefix, Tcl_Size count, Tcl_Obj *const arguments[])
{
    Tcl_Obj *command = Tcl_DuplicateObj(prefix);
    Tcl_IncrRefCount(command);
    int status = TCL_OK;
    for (Tcl_Size i = 0; i < count && status == TCL_OK; ++i) {
        status = Tcl_ListObjAppendElement(interp, command, arguments[i]);
    }
    if (status == TCL_OK) {
        ++state->depth;
        status = Tcl_EvalObjEx(interp, command, TCL_EVAL_GLOBAL | TCL_EVAL_DIRECT);
        --state->depth;
    }
    Tcl_DecrRefCount(command);
    return status;
}

/* A cancel of the interpreter (interp cancel) also cancels the callback that runs. Tcl resets the
 * cancel when the callback sees it, so this marks it again: the wait then sees it and ends. */
static void
keep_cancel(Tcl_Interp *interp, int status)
{
    if (status != TCL_ERROR) {
        return;
    }
    Tcl_Obj *options = Tcl_GetReturnOptions(interp, status);
    Tcl_IncrRefCount(options);
    Tcl_Obj *code = NULL;
    Tcl_Obj **parts;
    Tcl_Size count;
    Tcl_DictObjGet(NULL, options, Tcl_NewStringObj("-errorcode", -1), &code);
    if (code != NULL && Tcl_ListObjGetElements(NULL, code, &count, &parts) == TCL_OK && count >= 2 &&
        strcmp(Tcl_GetString(parts[0]), "TCL") == 0 && strcmp(Tcl_GetString(parts[1]), "CANCEL") == 0) {
        /* Tcl_CancelEval releases the value that it gets. */
        Tcl_CancelEval(interp, Tcl_DuplicateObj(Tcl_GetObjResult(interp)), NULL, 0);
    }
    Tcl_DecrRefCount(options);
}

/* Bytes of a Tcl value, or NULL if it has a character above U+00FF. */
const unsigned char *
bytes_of(Tcl_Obj *value, Tcl_Size *length)
{
#if TCL_MAJOR_VERSION >= 9
    return Tcl_GetBytesFromObj(NULL, value, length);
#else
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    for (const char *p = text; p < text + size;) {
        Tcl_UniChar c = 0;
        p += Tcl_UtfToUniChar(p, &c);
        if (c > 0xFF) {
            return NULL;
        }
    }
    return Tcl_GetByteArrayFromObj(value, length);
#endif
}

/* The value of a header in ISO 8859-1, which the library reads, or NULL if it has another character or a zero. */
static const char *
latin1_text(Arena *arena, Tcl_Obj *value)
{
    Tcl_Size length;
    /* A copy, because the conversion to bytes changes the type of the value. */
    Tcl_Obj *copy = Tcl_DuplicateObj(value);
    Tcl_IncrRefCount(copy);
    const unsigned char *data = bytes_of(copy, &length);
    char *text = NULL;
    if (data != NULL && memchr(data, 0, (size_t) length) == NULL) {
        text = arena_alloc(arena, (size_t) length + 1);
        memcpy(text, data, (size_t) length);
        text[length] = '\0';
    }
    Tcl_DecrRefCount(copy);
    return text;
}

static Tcl_Obj *
request_value(State *state, const bigip_rest_message *request)
{
    Tcl_Obj *message = Tcl_NewDictObj();
    put(message, "method", new_text(state, request->method));
    put(message, "target", new_text(state, request->target));
    Tcl_Obj *headers = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < request->header_count; ++i) {
        Tcl_DString text;
        Tcl_ExternalToUtfDString(state->utf8, (const char *) request->headers[i].name.data,
                                 (Tcl_Size) request->headers[i].name.length, &text);
        Tcl_ListObjAppendElement(NULL, headers, Tcl_NewStringObj(Tcl_DStringValue(&text), Tcl_DStringLength(&text)));
        Tcl_DStringFree(&text);
        Tcl_ExternalToUtfDString(state->utf8, (const char *) request->headers[i].value.data,
                                 (Tcl_Size) request->headers[i].value.length, &text);
        Tcl_ListObjAppendElement(NULL, headers, Tcl_NewStringObj(Tcl_DStringValue(&text), Tcl_DStringLength(&text)));
        Tcl_DStringFree(&text);
    }
    put(message, "headers", headers);
    put(message, "body", new_bytes(request->body));
    return message;
}

static bool
answer_from(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_rest_answer *answer)
{
    Tcl_Obj *status, *headers = NULL, *body = NULL;
    int code;
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("status", -1), &status) != TCL_OK || status == NULL ||
        Tcl_GetIntFromObj(interp, status, &code) != TCL_OK || code < 100 || code > 999 ||
        !bigip_rest_answer_set_status(answer, (uint16_t) code)) {
        return false;
    }
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("headers", -1), &headers) != TCL_OK) {
        return false;
    }
    if (headers != NULL) {
        Tcl_Obj **items;
        Tcl_Size count;
        if (Tcl_ListObjGetElements(interp, headers, &count, &items) != TCL_OK || count % 2) {
            return false;
        }
        for (Tcl_Size i = 0; i < count; i += 2) {
            Arena arena = {0};
            const char *text = latin1_text(&arena, items[i + 1]);
            bool added = text != NULL && bigip_rest_answer_add_header(answer, arena_text(&arena, state, items[i]), text);
            arena_free(&arena);
            if (!added) {
                return false;
            }
        }
    }
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("body", -1), &body) != TCL_OK) {
        return false;
    }
    if (body != NULL) {
        Tcl_Size length;
        const unsigned char *data = bytes_of(body, &length);
        if (data == NULL || (length > 0 && !bigip_rest_answer_add_body(answer, data, (size_t) length))) {
            return false;
        }
    }
    return true;
}

/* Gives a request to the command of a driver. The error of the command can contain the request, so
 * the interpreter gets its earlier state again, and the library reports a result that is not
 * known. */
static bool
drive_here(Callback *callback, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    State *state = callback_state(callback);
    if (state == NULL) {
        return false;
    }
    Tcl_Interp *interp = callback->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    Pending previous = state->pending;
    state->pending = (Pending) {answer, false, false};
    Tcl_Obj *argument = request_value(state, request);
    int status = call_back(interp, state, callback->command, 1, &argument);
    bool answered;
    if (state->pending.used) {
        answered = status == TCL_OK && state->pending.ok;
    } else {
        answered = status == TCL_OK && answer_from(interp, state, Tcl_GetObjResult(interp), answer);
    }
    keep_cancel(interp, status);
    state->pending = previous;
    Tcl_RestoreInterpState(interp, saved);
    return answered;
}

/* Gives the result of the interpreter to the answer of a secret, and clears the copy. */
static bool
answer_secret(Tcl_Interp *interp, State *state, bigip_secret_answer *answer)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(Tcl_GetObjResult(interp), &size);
    Tcl_DString value;
    Tcl_UtfToExternalDString(state->utf8, text, size, &value);
    bool result = bigip_secret_answer_set(answer, Tcl_DStringValue(&value), (size_t) Tcl_DStringLength(&value));
    memset(Tcl_DStringValue(&value), 0, (size_t) Tcl_DStringLength(&value));
    Tcl_DStringFree(&value);
    return result;
}

/* Gives a lookup to the command of a resolver, as ::bigip::_resolve does. */
static bool
resolve_here(Callback *callback, const bigip_secret_lookup *lookup, bigip_secret_answer *answer)
{
    State *state = callback_state(callback);
    if (state == NULL) {
        return false;
    }
    Tcl_Interp *interp = callback->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    Tcl_Obj *request = Tcl_NewDictObj();
    put(request, "location", new_text(state, lookup->location));
    put(request, "source", new_text(state, lookup->source));
    put(request, "version", new_text(state, lookup->version));
    put(request, "kind", new_text(state, lookup->kind));
    Tcl_Obj *settings = Tcl_NewDictObj();
    for (size_t i = 0; i < lookup->setting_count; ++i) {
        put(settings, lookup->settings[i].name, new_text(state, lookup->settings[i].value));
    }
    put(request, "settings", settings);
    put(request, "application", new_text(state, lookup->application));
    int status = call_back(interp, state, callback->command, 1, &request);
    bool result = false;
    if (status == TCL_OK) {
        result = answer_secret(interp, state, answer);
    } else if (status == TCL_ERROR) {
        /* {BIGIP SECRET not_found}: the store does not have the secret. */
        Tcl_Obj *code = NULL;
        Tcl_Obj *options = Tcl_GetReturnOptions(interp, status);
        Tcl_IncrRefCount(options);
        Tcl_DictObjGet(NULL, options, Tcl_NewStringObj("-errorcode", -1), &code);
        Tcl_Obj **parts;
        Tcl_Size count;
        if (code != NULL && Tcl_ListObjGetElements(NULL, code, &count, &parts) == TCL_OK && count >= 3 &&
            strcmp(Tcl_GetString(parts[0]), "BIGIP") == 0 && strcmp(Tcl_GetString(parts[1]), "SECRET") == 0 &&
            strcmp(Tcl_GetString(parts[2]), "not_found") == 0) {
            result = true;
        }
        Tcl_DecrRefCount(options);
    }
    keep_cancel(interp, status);
    Tcl_RestoreInterpState(interp, saved);
    return result;
}

/* Gives an authority and an account to the credentials command of the providers. An error of the
 * command means that it has no password. The interpreter then gets its earlier state again. */
static bool
credentials_here(Callback *callback, const char *authority, const char *account, bigip_secret_answer *answer)
{
    State *state = callback_state(callback);
    if (state == NULL) {
        return false;
    }
    Tcl_Interp *interp = callback->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    Tcl_Obj *arguments[] = {new_text(state, authority), new_text(state, account)};
    int status = call_back(interp, state, callback->command, 2, arguments);
    bool result = status == TCL_OK && answer_secret(interp, state, answer);
    keep_cancel(interp, status);
    Tcl_RestoreInterpState(interp, saved);
    return result;
}

bool
job_here(Job *job)
{
    switch (job->kind) {
    case JOB_DRIVER: return drive_here(job->callback, job->request, job->answer);
    case JOB_RESOLVER: return resolve_here(job->callback, job->lookup, job->secret);
    case JOB_CREDENTIALS: return credentials_here(job->callback, job->authority, job->account, job->secret);
    case JOB_RELEASE: break;
    }
    return false;
}

bool
send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    Job job = {.kind = JOB_DRIVER, .callback = context, .request = request, .answer = answer};
    return run_job(&job);
}

bool
resolve_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer)
{
    Job job = {.kind = JOB_RESOLVER, .callback = context, .lookup = lookup, .secret = answer};
    return run_job(&job);
}

bool
provide_credentials(void *context, const char *authority, const char *account, bigip_secret_answer *answer)
{
    Job job = {.kind = JOB_CREDENTIALS, .callback = context, .authority = authority, .account = account,
               .secret = answer};
    return run_job(&job);
}

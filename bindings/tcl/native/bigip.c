/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"

#if TCL_MAJOR_VERSION < 9
#define BIGIP_TCL_VERSION "8.6"
#else
#define BIGIP_TCL_VERSION "9.0"
#endif

/* What a call does, as in src/lib.rs: run an operation, run a JSON request, write the JSON request
 * of an operation, or read a JSON reply. */
enum Mode { RUN_VALUES, RUN_JSON, WRITE_REQUEST, READ_REPLY };
enum Kind { NIL, TEXT, NUMBER, FALSE_VALUE, TRUE_VALUE, LIST, DICT, JSON };
enum { LIMIT = 16 * 1024 * 1024, MAX_DEPTH = 128 };

typedef struct {
    uint32_t kind;
    size_t start;
    size_t len;
} Token;

typedef struct {
    const Token *tokens;
    size_t count;
    const char *bytes;
    size_t size;
} View;

typedef struct {
    View view;
    bool failed;
} Response;

typedef struct Reply Reply;
extern Reply *bigip_tcl_call(const char *, size_t, View, uint32_t);
extern Response bigip_tcl_response(const Reply *);
extern void bigip_tcl_free(Reply *);

/* The adaptor layer, in adaptor.c. */
extern int Bigipadaptor_Init(Tcl_Interp *);

static int
pack(Tcl_Interp *interp, Tcl_Encoding encoding, Tcl_Obj *list,
    Token **result, size_t *count, Tcl_DString *storage)
{
    Tcl_Obj **elements;
    Tcl_Size length;
    if (Tcl_ListObjGetElements(interp, list, &length, &elements) != TCL_OK) {
        return TCL_ERROR;
    }
    if ((size_t) length > LIMIT / sizeof(Token)) {
        return invalid(interp, "too many native values");
    }
    *count = (size_t) length;
    *result = (Token *) Tcl_Alloc((size_t) length * sizeof(Token));
    for (Tcl_Size i = 0; i < length; ++i) {
        Tcl_Obj **parts;
        Tcl_Size part_count;
        int kind;
        if (Tcl_ListObjGetElements(interp, elements[i], &part_count, &parts) != TCL_OK) {
            return TCL_ERROR;
        }
        if (part_count != 2 || Tcl_GetIntFromObj(interp, parts[0], &kind) != TCL_OK ||
            kind < NIL || kind > JSON) {
            return invalid(interp, "invalid native value descriptor");
        }
        Token token = {(uint32_t) kind, 0, 0};
        if (kind == LIST || kind == DICT) {
            Tcl_WideInt n;
            if (Tcl_GetWideIntFromObj(interp, parts[1], &n) != TCL_OK ||
                n < 0 || (uint64_t) n > *count) {
                return invalid(interp, "invalid native collection size");
            }
            token.len = (size_t) n;
        } else if (kind == TEXT || kind == NUMBER || kind == JSON) {
            Tcl_Size size;
            const char *text = Tcl_GetStringFromObj(parts[1], &size);
            if (size > LIMIT) {
                return invalid(interp, "native value exceeds 16 MiB");
            }
            Tcl_DString converted;
            Tcl_UtfToExternalDString(encoding, text, size, &converted);
            token.start = (size_t) Tcl_DStringLength(storage);
            token.len = (size_t) Tcl_DStringLength(&converted);
            if (token.start + token.len > LIMIT) {
                Tcl_DStringFree(&converted);
                return invalid(interp, "native input exceeds 16 MiB");
            }
            Tcl_DStringAppend(storage, Tcl_DStringValue(&converted), (Tcl_Size) token.len);
            Tcl_DStringFree(&converted);
        }
        (*result)[i] = token;
    }
    return TCL_OK;
}

/* Return a held object. Its caller owns one reference. */
static Tcl_Obj *
read_value(Tcl_Interp *interp, Tcl_Encoding encoding, View view, size_t *cursor, int depth)
{
    if (*cursor >= view.count || depth > MAX_DEPTH) {
        refuse(interp, "internal", "bigip.tcl.reply", "invalid native response nesting");
        return NULL;
    }
    Token token = view.tokens[(*cursor)++];
    Tcl_Obj *value;
    switch (token.kind) {
    case NIL:
        value = Tcl_NewStringObj("null", 4);
        break;
    case TRUE_VALUE:
    case FALSE_VALUE:
        value = Tcl_NewBooleanObj(token.kind == TRUE_VALUE);
        break;
    case TEXT:
    case NUMBER: {
        if (token.len > INT_MAX || token.start > view.size ||
            token.len > view.size - token.start) {
            refuse(interp, "internal", "bigip.tcl.reply", "invalid native response string");
            return NULL;
        }
        Tcl_DString converted;
        Tcl_ExternalToUtfDString(encoding, view.bytes + token.start,
                                 (Tcl_Size) token.len, &converted);
        value = Tcl_NewStringObj(Tcl_DStringValue(&converted), Tcl_DStringLength(&converted));
        Tcl_DStringFree(&converted);
        if (token.kind == NUMBER) {
            Tcl_Obj *number;
            Tcl_IncrRefCount(value);
            int status = Tcl_ExprObj(interp, value, &number);
            Tcl_DecrRefCount(value);
            return status == TCL_OK ? number : NULL;
        }
        break;
    }
    case LIST:
    case DICT: {
        value = token.kind == LIST ? Tcl_NewListObj(0, NULL) : Tcl_NewDictObj();
        Tcl_IncrRefCount(value);
        for (size_t i = 0; i < token.len; ++i) {
            Tcl_Obj *item = read_value(interp, encoding, view, cursor, depth + 1);
            if (item == NULL) {
                Tcl_DecrRefCount(value);
                return NULL;
            }
            int status;
            if (token.kind == LIST) {
                status = Tcl_ListObjAppendElement(interp, value, item);
            } else {
                Tcl_Obj *field = read_value(interp, encoding, view, cursor, depth + 1);
                status = TCL_ERROR;
                if (field != NULL) {
                    status = Tcl_DictObjPut(interp, value, item, field);
                    Tcl_DecrRefCount(field);
                }
            }
            Tcl_DecrRefCount(item);
            if (status != TCL_OK) {
                Tcl_DecrRefCount(value);
                return NULL;
            }
        }
        return value;
    }
    default:
        refuse(interp, "internal", "bigip.tcl.reply", "unknown native response value");
        return NULL;
    }
    Tcl_IncrRefCount(value);
    return value;
}

/* _native_call operation values, _native_json request, _native_request operation values and
 * _native_reply reply. The client data is the mode. */
static int
call(ClientData data, Tcl_Interp *interp, Tcl_Size objc, Tcl_Obj *const objv[])
{
    const uint32_t mode = (uint32_t) (uintptr_t) data;
    const bool values = mode == RUN_VALUES || mode == WRITE_REQUEST;
    if (objc != (values ? 3 : 2)) {
        Tcl_WrongNumArgs(interp, 1, objv, values ? "operation values" : "json");
        return TCL_ERROR;
    }
    State *state = Tcl_GetAssocData(interp, STATE_KEY, NULL);
    if (state == NULL) {
        return TCL_ERROR;
    }
    Tcl_DString text, storage;
    Tcl_DStringInit(&text);
    Tcl_DStringInit(&storage);
    Token *tokens = NULL;
    size_t count = 0;
    int status = values ? pack(interp, state->utf8, objv[2], &tokens, &count, &storage) : TCL_OK;
    Tcl_Size length;
    const char *source = Tcl_GetStringFromObj(objv[1], &length);
    if (status == TCL_OK && length > LIMIT && mode != READ_REPLY) {
        status = invalid(interp, "request exceeds 16 MiB");
    }
    if (status == TCL_OK) {
        Tcl_UtfToExternalDString(state->utf8, source, length, &text);
        View input = {tokens, count, Tcl_DStringValue(&storage), (size_t) Tcl_DStringLength(&storage)};
        Reply *reply = bigip_tcl_call(Tcl_DStringValue(&text), (size_t) Tcl_DStringLength(&text), input, mode);
        Response response = bigip_tcl_response(reply);
        size_t cursor = 0;
        Tcl_Obj *value = read_value(interp, state->utf8, response.view, &cursor, 0);
        bigip_tcl_free(reply);
        if (value == NULL) {
            status = TCL_ERROR;
        } else {
            if (response.failed) {
                Tcl_Obj *record, *message, *detail;
                Tcl_ListObjIndex(interp, value, 0, &record);
                Tcl_ListObjIndex(interp, value, 1, &message);
                Tcl_ListObjIndex(interp, value, 2, &detail);
                status = fail_record(interp, state, record, message, detail);
            } else {
                Tcl_SetObjResult(interp, value);
            }
            Tcl_DecrRefCount(value);
        }
    }
    if (tokens != NULL) {
        Tcl_Free((char *) tokens);
    }
    Tcl_DStringFree(&text);
    Tcl_DStringFree(&storage);
    return status;
}

/* The version of the ABI, or 0 if the module and its library do not agree. */
static int
abi_version(ClientData data, Tcl_Interp *interp, int count, Tcl_Obj *const arguments[])
{
    (void) data;
    if (count != 1) {
        Tcl_WrongNumArgs(interp, 1, arguments, NULL);
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, Tcl_NewIntObj(bigip_abi_version() == BIGIP_ABI_VERSION ? BIGIP_ABI_VERSION : 0));
    return TCL_OK;
}

DLLEXPORT int
Bigipnative_Init(Tcl_Interp *interp)
{
    if (Tcl_InitStubs(interp, BIGIP_TCL_VERSION, 0) == NULL) {
        return TCL_ERROR;
    }
    if (Tcl_FindNamespace(interp, "::bigip", NULL, 0) == NULL &&
        Tcl_CreateNamespace(interp, "::bigip", NULL, NULL) == NULL) {
        return TCL_ERROR;
    }
    static const char *const COMMANDS[] = {
        "::bigip::_native_call", "::bigip::_native_json", "::bigip::_native_request", "::bigip::_native_reply",
    };
    for (uintptr_t mode = RUN_VALUES; mode <= READ_REPLY; ++mode) {
#if TCL_MAJOR_VERSION >= 9
        Tcl_CreateObjCommand2(interp, COMMANDS[mode], call, (ClientData) mode, NULL);
#else
        Tcl_CreateObjCommand(interp, COMMANDS[mode], call, (ClientData) mode, NULL);
#endif
    }
    Tcl_CreateObjCommand(interp, "::bigip::_abi_version", abi_version, NULL, NULL);
    if (Bigipadaptor_Init(interp) != TCL_OK) {
        return TCL_ERROR;
    }
    return Tcl_PkgProvide(interp, "bigip::native", "1.0");
}

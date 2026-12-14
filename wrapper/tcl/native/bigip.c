/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#define USE_TCL_STUBS
#include <tcl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>

#if TCL_MAJOR_VERSION < 9
typedef int Tcl_Size;
#define BIGIP_TCL_VERSION "8.6"
#else
#define BIGIP_TCL_VERSION "9.0"
#endif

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
extern Reply *bigip_tcl_call(const char *, size_t, View, bool);
extern Response bigip_tcl_response(const Reply *);
extern void bigip_tcl_free(Reply *);

static int
error(Tcl_Interp *interp, const char *code, const char *message)
{
    Tcl_SetObjResult(interp, Tcl_NewStringObj(message, -1));
    Tcl_SetErrorCode(interp, "BIGIP", code, NULL);
    return TCL_ERROR;
}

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
        return error(interp, "request_too_large", "too many native values");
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
            return error(interp, "invalid_request", "invalid native value descriptor");
        }
        Token token = {(uint32_t) kind, 0, 0};
        if (kind == LIST || kind == DICT) {
            Tcl_WideInt n;
            if (Tcl_GetWideIntFromObj(interp, parts[1], &n) != TCL_OK ||
                n < 0 || (uint64_t) n > *count) {
                return error(interp, "invalid_request", "invalid native collection size");
            }
            token.len = (size_t) n;
        } else if (kind == TEXT || kind == NUMBER || kind == JSON) {
            Tcl_Size size;
            const char *text = Tcl_GetStringFromObj(parts[1], &size);
            if (size > LIMIT) {
                return error(interp, "request_too_large", "native value exceeds 16 MiB");
            }
            Tcl_DString converted;
            Tcl_UtfToExternalDString(encoding, text, size, &converted);
            token.start = (size_t) Tcl_DStringLength(storage);
            token.len = (size_t) Tcl_DStringLength(&converted);
            if (token.start + token.len > LIMIT) {
                Tcl_DStringFree(&converted);
                return error(interp, "request_too_large", "native input exceeds 16 MiB");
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
        error(interp, "invalid_response", "invalid native response nesting");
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
            error(interp, "invalid_response", "invalid native response string");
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
        error(interp, "invalid_response", "unknown native response value");
        return NULL;
    }
    Tcl_IncrRefCount(value);
    return value;
}

static int
call(ClientData data, Tcl_Interp *interp, Tcl_Size objc, Tcl_Obj *const objv[])
{
    bool raw = data != NULL;
    if (objc != (raw ? 2 : 3)) {
        Tcl_WrongNumArgs(interp, 1, objv, raw ? "request" : "operation values");
        return TCL_ERROR;
    }
    Tcl_Encoding encoding = Tcl_GetEncoding(interp, "utf-8");
    if (encoding == NULL) {
        return TCL_ERROR;
    }
    Tcl_DString operation, storage;
    Tcl_DStringInit(&operation);
    Tcl_DStringInit(&storage);
    Token *tokens = NULL;
    size_t count = 0;
    int status = raw ? TCL_OK : pack(interp, encoding, objv[2], &tokens, &count, &storage);
    Tcl_Size length;
    const char *name = Tcl_GetStringFromObj(objv[1], &length);
    if (status == TCL_OK && length > LIMIT) {
        status = error(interp, "request_too_large", "request exceeds 16 MiB");
    }
    if (status == TCL_OK) {
        Tcl_UtfToExternalDString(encoding, name, length, &operation);
        View input = {tokens, count, Tcl_DStringValue(&storage), (size_t) Tcl_DStringLength(&storage)};
        Reply *reply = bigip_tcl_call(Tcl_DStringValue(&operation),
            (size_t) Tcl_DStringLength(&operation), input, raw);
        Response response = bigip_tcl_response(reply);
        size_t cursor = 0;
        Tcl_Obj *value = read_value(interp, encoding, response.view, &cursor, 0);
        bigip_tcl_free(reply);
        if (value == NULL) {
            status = TCL_ERROR;
        } else {
            if (response.failed) {
                Tcl_Obj *code, *message;
                Tcl_ListObjIndex(interp, value, 0, &code);
                Tcl_ListObjIndex(interp, value, 1, &message);
                Tcl_Obj *parts[] = {Tcl_NewStringObj("BIGIP", 5), code};
                Tcl_SetObjErrorCode(interp, Tcl_NewListObj(2, parts));
                Tcl_SetObjResult(interp, message);
                status = TCL_ERROR;
            } else {
                Tcl_SetObjResult(interp, value);
            }
            Tcl_DecrRefCount(value);
        }
    }
    if (tokens != NULL) {
        Tcl_Free((char *) tokens);
    }
    Tcl_DStringFree(&operation);
    Tcl_DStringFree(&storage);
    Tcl_FreeEncoding(encoding);
    return status;
}

DLLEXPORT int
Bigipnative_Init(Tcl_Interp *interp)
{
    static int raw;
    if (Tcl_InitStubs(interp, BIGIP_TCL_VERSION, 0) == NULL) {
        return TCL_ERROR;
    }
    if (Tcl_FindNamespace(interp, "::bigip", NULL, 0) == NULL &&
        Tcl_CreateNamespace(interp, "::bigip", NULL, NULL) == NULL) {
        return TCL_ERROR;
    }
#if TCL_MAJOR_VERSION >= 9
    Tcl_CreateObjCommand2(interp, "::bigip::_native_call", call, NULL, NULL);
    Tcl_CreateObjCommand2(interp, "::bigip::_native_json", call, &raw, NULL);
#else
    Tcl_CreateObjCommand(interp, "::bigip::_native_call", call, NULL, NULL);
    Tcl_CreateObjCommand(interp, "::bigip::_native_json", call, &raw, NULL);
#endif
    return Tcl_PkgProvide(interp, "bigip::native", "1.0");
}

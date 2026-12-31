/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* Texts, values and keys, from Tcl to the C ABI and back. */

#include "internal.h"

#include <inttypes.h>
#include <stdio.h>

void *
arena_alloc(Arena *arena, size_t size)
{
    if (arena->count == arena->capacity) {
        arena->capacity = arena->capacity ? arena->capacity * 2 : 16;
        arena->items = (void **) Tcl_Realloc((char *) arena->items, arena->capacity * sizeof(void *));
    }
    void *item = Tcl_Alloc(size ? size : 1);
    memset(item, 0, size ? size : 1);
    arena->items[arena->count++] = item;
    return item;
}

void
arena_free(Arena *arena)
{
    for (size_t i = 0; i < arena->count; ++i) {
        Tcl_Free((char *) arena->items[i]);
    }
    Tcl_Free((char *) arena->items);
    arena->items = NULL;
    arena->count = arena->capacity = 0;
}

const char *
arena_text_count(Arena *arena, State *state, Tcl_Obj *value, size_t *count)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    Tcl_DString converted;
    Tcl_UtfToExternalDString(state->utf8, text, size, &converted);
    size_t length = (size_t) Tcl_DStringLength(&converted);
    char *copy = arena_alloc(arena, length + 1);
    memcpy(copy, Tcl_DStringValue(&converted), length);
    Tcl_DStringFree(&converted);
    if (count != NULL) {
        *count = length;
    }
    return copy;
}

const char *
arena_text(Arena *arena, State *state, Tcl_Obj *value)
{
    return arena_text_count(arena, state, value, NULL);
}

/* A wide integer has a sign, and a revision can be larger. */
Tcl_Obj *
new_revision(uint64_t revision)
{
    char text[24];
    return Tcl_NewStringObj(text, snprintf(text, sizeof text, "%" PRIu64, revision));
}

Tcl_Obj *
new_text(State *state, const char *text)
{
    if (text == NULL) {
        return Tcl_NewObj();
    }
    Tcl_DString converted;
    Tcl_ExternalToUtfDString(state->utf8, text, -1, &converted);
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&converted), Tcl_DStringLength(&converted));
    Tcl_DStringFree(&converted);
    return value;
}

Tcl_Obj *
new_bytes(bigip_bytes bytes)
{
    return Tcl_NewByteArrayObj(bytes.data, (Tcl_Size) bytes.length);
}

void
put(Tcl_Obj *dict, const char *key, Tcl_Obj *value)
{
    Tcl_DictObjPut(NULL, dict, Tcl_NewStringObj(key, -1), value);
}

/* Values. Untagged text that is a canonical decimal integer is an integer; other text is text. A
 * value from ::bigip::value keeps its type, and one from ::bigip::pending is pending. */

static bool
is_integer(Tcl_Obj *value, Tcl_WideInt *number)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    const char *p = text;
    if (size == 0) {
        return false;
    }
    if (*p == '-') {
        ++p;
    }
    if (*p == '\0' || (*p == '0' && p[1] != '\0')) {
        return false;
    }
    for (const char *q = p; *q != '\0'; ++q) {
        if (*q < '0' || *q > '9') {
            return false;
        }
    }
    if (p - text + 19 < size) {
        return false;
    }
    return Tcl_GetWideIntFromObj(NULL, value, number) == TCL_OK;
}

static bool
tagged(Tcl_Obj *value, const char *tag, Tcl_Obj **payload)
{
    Tcl_Size size;
    const char *text = Tcl_GetStringFromObj(value, &size);
    size_t length = strlen(tag);
    if ((size_t) size <= length || strncmp(text, tag, length) != 0 || text[length] != ' ') {
        return false;
    }
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(NULL, value, &count, &parts) != TCL_OK || count != 2) {
        return false;
    }
    *payload = parts[1];
    return true;
}

static int node_in(Tcl_Interp *, State *, Arena *, Tcl_Obj *, bigip_data *, int);

static int
scalar_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_data *out, int depth)
{
    Tcl_Obj *node;
    if (tagged(value, "@bigip/value", &node)) {
        return node_in(interp, state, arena, node, out, depth);
    }
    Tcl_WideInt number;
    if (is_integer(value, &number)) {
        out->type = BIGIP_DATA_INTEGER;
        out->integer = number;
    } else {
        out->type = BIGIP_DATA_TEXT;
        out->text = arena_text(arena, state, value);
    }
    return TCL_OK;
}

/* A node of ::bigip::value: {kind value}, with the kinds of ::bigip::_typed. */
static int
node_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *node, bigip_data *out, int depth)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    int kind;
    if (depth > 64 || Tcl_ListObjGetElements(NULL, node, &count, &parts) != TCL_OK || count != 2 ||
        Tcl_GetIntFromObj(NULL, parts[0], &kind) != TCL_OK) {
        return invalid(interp, "invalid typed value");
    }
    switch (kind) {
    case 0:
        out->type = BIGIP_DATA_NONE;
        return TCL_OK;
    case 1:
        out->type = BIGIP_DATA_TEXT;
        out->text = arena_text(arena, state, parts[1]);
        return TCL_OK;
    case 2: {
        Tcl_WideInt number;
        if (!is_integer(parts[1], &number)) {
            return invalid(interp, "a field takes an integer, not a decimal number");
        }
        out->type = BIGIP_DATA_INTEGER;
        out->integer = number;
        return TCL_OK;
    }
    case 3:
    case 4:
        out->type = BIGIP_DATA_FLAG;
        out->flag = kind == 4;
        return TCL_OK;
    case 5: {
        Tcl_Obj **items;
        Tcl_Size length;
        if (Tcl_ListObjGetElements(interp, parts[1], &length, &items) != TCL_OK) {
            return TCL_ERROR;
        }
        bigip_data *data = arena_alloc(arena, (size_t) length * sizeof(bigip_data));
        for (Tcl_Size i = 0; i < length; ++i) {
            if (node_in(interp, state, arena, items[i], &data[i], depth + 1) != TCL_OK) {
                return TCL_ERROR;
            }
            if (data[i].type == BIGIP_DATA_NONE) {
                return invalid(interp, "a list has no null");
            }
        }
        out->type = BIGIP_DATA_LIST;
        out->items = data;
        out->count = (size_t) length;
        return TCL_OK;
    }
    case 7:
        /* A plain item of ::bigip::value list. */
        if (strcmp(Tcl_GetString(parts[1]), "true") == 0 || strcmp(Tcl_GetString(parts[1]), "false") == 0) {
            out->type = BIGIP_DATA_FLAG;
            out->flag = Tcl_GetString(parts[1])[0] == 't';
            return TCL_OK;
        }
        return scalar_in(interp, state, arena, parts[1], out, depth + 1);
    default:
        return invalid(interp, "a field takes a null, text, an integer, a Boolean or a list");
    }
}

/* A value of an edit. `pending` gets the source of a value from ::bigip::pending, or NULL. */
int
value_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *value, bigip_data *out, const char **pending)
{
    Tcl_Obj *source;
    memset(out, 0, sizeof *out);
    if (pending != NULL) {
        *pending = NULL;
        if (tagged(value, "@bigip/pending", &source)) {
            *pending = arena_text(arena, state, source);
            return TCL_OK;
        }
    }
    return scalar_in(interp, state, arena, value, out, 0);
}

int
texts_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *list, const char *const **texts, size_t *count)
{
    Tcl_Obj **items;
    Tcl_Size length;
    if (Tcl_ListObjGetElements(interp, list, &length, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    const char **result = arena_alloc(arena, (size_t) length * sizeof(char *));
    for (Tcl_Size i = 0; i < length; ++i) {
        result[i] = arena_text(arena, state, items[i]);
    }
    *texts = result;
    *count = (size_t) length;
    return TCL_OK;
}

Tcl_Obj *
data_out(State *state, const bigip_data *data)
{
    switch (data->type) {
    case BIGIP_DATA_INTEGER: return Tcl_NewWideIntObj((Tcl_WideInt) data->integer);
    case BIGIP_DATA_FLAG: return Tcl_NewBooleanObj(data->flag);
    case BIGIP_DATA_LIST: {
        Tcl_Obj *list = Tcl_NewListObj(0, NULL);
        for (size_t i = 0; i < data->count; ++i) {
            Tcl_ListObjAppendElement(NULL, list, data_out(state, &data->items[i]));
        }
        return list;
    }
    case BIGIP_DATA_NONE: return Tcl_NewObj();
    default: return new_text(state, data->text);
    }
}

const char *
data_type(const bigip_data *data)
{
    static const char *const names[] = {"null", "text", "integer", "flag", "address", "endpoint", "list"};
    return data->type <= BIGIP_DATA_LIST ? names[data->type] : "text";
}

/* The key of an object as a value: {kind name}, and for a part {kind name key-of-its-object}. */
Tcl_Obj *
key_out(State *state, const bigip_key *key)
{
    Tcl_Obj *parts[] = {new_text(state, bigip_key_kind(key)), new_text(state, bigip_key_name(key)),
                        NULL};
    const bigip_key *parent = bigip_key_parent(key);
    if (parent != NULL) {
        parts[2] = key_out(state, parent);
    }
    return Tcl_NewListObj(parent != NULL ? 3 : 2, parts);
}

/* Makes the key of a value from key_out. A device, if there is one, checks the kind. The caller
 * frees the key. */
int
key_in(Tcl_Interp *interp, State *state, const bigip_device *device, Tcl_Obj *value, bigip_key **key)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(NULL, value, &count, &parts) != TCL_OK ||
        (count != 2 && count != 3)) {
        return invalid(
            interp, "a key is a list of a kind and a name, as $object ref and $device ref give");
    }
    bigip_key *owner = NULL;
    if (count == 3 && key_in(interp, state, device, parts[2], &owner) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_error *error = NULL;
    const char *kind = arena_text(&arena, state, parts[0]);
    const char *name = arena_text(&arena, state, parts[1]);
    bigip_result result = owner != NULL ? bigip_key_part(owner, kind, name, key, &error)
               : device != NULL        ? bigip_device_key(device, kind, name, key, &error)
                                       : bigip_key_new(kind, name, key, &error);
    bigip_key_free(owner);
    arena_free(&arena);
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

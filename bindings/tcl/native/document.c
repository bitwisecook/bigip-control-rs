/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The documents of the engines: their blocks and their values. document/documents.tcl makes the
 * objects from them. */

#include "internal.h"

#include "../../c/bigip/document.h"

static Tcl_Obj *
texts_out(State *state, const char *const *texts, size_t count)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, list, new_text(state, texts[i]));
    }
    return list;
}

static Tcl_Obj *
optional_text(State *state, const char *text)
{
    return text != NULL ? new_text(state, text) : Tcl_NewObj();
}

/* A value as the list {form data}, or NULL after an error. The library lends the error. */
static Tcl_Obj *
value_out(Tcl_Interp *interp, State *state, const bigip_document_value *value)
{
    const char *form = "text";
    Tcl_Obj *data = NULL;
    switch (value->type) {
    case BIGIP_DOCUMENT_ERROR:
        Tcl_SetObjErrorCode(interp, error_code(state, value->error));
        Tcl_SetObjResult(interp, new_text(state, bigip_error_message(value->error)));
        return NULL;
    case BIGIP_DOCUMENT_NOTHING: data = Tcl_NewObj(); break;
    case BIGIP_DOCUMENT_FLAG: data = Tcl_NewBooleanObj(value->flag); break;
    case BIGIP_DOCUMENT_ADDRESS: form = "network"; break;
    case BIGIP_DOCUMENT_BLOCK: form = "block"; break;
    case BIGIP_DOCUMENT_TIME:
        data = Tcl_NewWideIntObj(value->integer * 1000 + value->nanoseconds / 1000000);
        break;
    case BIGIP_DOCUMENT_DEVICE: {
        Tcl_Obj *parts[] = {new_text(state, value->text), texts_out(state, value->names, value->count),
                            optional_text(state, value->address)};
        form = "device";
        data = Tcl_NewListObj(3, parts);
        break;
    }
    case BIGIP_DOCUMENT_LIST:
    case BIGIP_DOCUMENT_MAP: {
        const bool map = value->type == BIGIP_DOCUMENT_MAP;
        form = map ? "map" : "list";
        data = Tcl_NewListObj(0, NULL);
        for (size_t i = 0; i < value->count; ++i) {
            Tcl_Obj *item = value_out(interp, state, &value->items[i]);
            if (item == NULL) {
                Tcl_DecrRefCount(data);
                return NULL;
            }
            if (map) {
                Tcl_ListObjAppendElement(NULL, data, new_text(state, value->names[i]));
            }
            Tcl_ListObjAppendElement(NULL, data, item);
        }
        break;
    }
    default: break;
    }
    Tcl_Obj *pair[] = {Tcl_NewStringObj(form, -1), data != NULL ? data : new_text(state, value->text)};
    return Tcl_NewListObj(2, pair);
}

static int
give(Tcl_Interp *interp, State *state, const bigip_document_value *value)
{
    Tcl_Obj *out = value_out(interp, state, value);
    if (out == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, out);
    return TCL_OK;
}

static const bigip_block *
block_in(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *document = get_handle(interp, state, objv[0], DOCUMENT);
    if (document == NULL) {
        return NULL;
    }
    Arena arena = {0};
    const bigip_block *block = bigip_document_block(document->pointer, arena_text(&arena, state, objv[1]));
    arena_free(&arena);
    if (block == NULL) {
        invalid(interp, "the document has no block at this path");
    }
    return block;
}

/* document_parse engine class json: a document. The class is empty for a whole document. */
int
cmd_document_parse(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    bigip_document *document = NULL;
    bigip_error *error = NULL;
    const char *class_id = Tcl_GetCharLength(objv[1]) > 0 ? arena_text(&arena, state, objv[1]) : NULL;
    const bigip_result result = bigip_document_parse(arena_text(&arena, state, objv[0]), class_id,
                                                     arena_text(&arena, state, objv[2]), &document, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, DOCUMENT, document, NULL));
    return TCL_OK;
}

/* document_facts document: its version, its findings, and the path and the class of each block. */
int
cmd_document_facts(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *handle = get_handle(interp, state, objv[0], DOCUMENT);
    if (handle == NULL) {
        return TCL_ERROR;
    }
    const bigip_document *document = handle->pointer;
    Tcl_Obj *findings = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < bigip_document_finding_count(document); ++i) {
        const bigip_document_finding *finding = bigip_document_finding_at(document, i);
        Tcl_Obj *item = Tcl_NewDictObj();
        put(item, "level", Tcl_NewStringObj(finding->is_error ? "error" : "warning", -1));
        put(item, "path", new_text(state, finding->path));
        put(item, "rule", new_text(state, finding->rule));
        put(item, "text", new_text(state, finding->text));
        put(item, "property", optional_text(state, finding->property));
        put(item, "expected", texts_out(state, finding->expected, finding->expected_count));
        Tcl_ListObjAppendElement(NULL, findings, item);
    }
    Tcl_Obj *blocks = Tcl_NewDictObj();
    for (size_t i = 0; i < bigip_document_block_count(document); ++i) {
        const bigip_block *block = bigip_document_block_at(document, i);
        Tcl_DictObjPut(NULL, blocks, new_text(state, block->path), optional_text(state, block->class_id));
    }
    Tcl_Obj *facts[] = {new_text(state, bigip_document_version(document)), findings, blocks};
    Tcl_SetObjResult(interp, Tcl_NewListObj(3, facts));
    return TCL_OK;
}

int
cmd_document_root(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *document = get_handle(interp, state, objv[0], DOCUMENT);
    return document == NULL ? TCL_ERROR : give(interp, state, bigip_document_root(document->pointer));
}

/* document_block document path: the facts of a block, without its values. */
int
cmd_document_block(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    const bigip_block *block = block_in(interp, state, objv);
    if (block == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *users = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < block->user_count; ++i) {
        Tcl_Obj *user[] = {new_text(state, block->users[i].block), new_text(state, block->users[i].path)};
        Tcl_ListObjAppendElement(NULL, users, Tcl_NewListObj(2, user));
    }
    Tcl_Obj *facts = Tcl_NewDictObj();
    put(facts, "shown", new_text(state, block->shown));
    put(facts, "name", optional_text(state, block->name));
    put(facts, "native", new_text(state, block->native));
    /* The whole document has an empty path, so the parent is a list. */
    put(facts, "parent", texts_out(state, &block->parent, block->parent != NULL));
    put(facts, "given", texts_out(state, block->given, block->given_count));
    put(facts, "unknown", texts_out(state, block->unknown, block->unknown_count));
    put(facts, "users", users);
    Tcl_SetObjResult(interp, facts);
    return TCL_OK;
}

/* document_value document path property: a value, or an empty text if it is not set. */
int
cmd_document_value(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    const bigip_block *block = block_in(interp, state, objv);
    if (block == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const bigip_document_value *value = bigip_block_value(block, arena_text(&arena, state, objv[2]));
    arena_free(&arena);
    return value == NULL ? TCL_OK : give(interp, state, value);
}

/* document_others document path: the values with a name that the document gives. */
int
cmd_document_others(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    const bigip_block *block = block_in(interp, state, objv);
    return block == NULL ? TCL_ERROR : give(interp, state, &block->others);
}

/* document_json document path: the JSON text, with its secrets. */
int
cmd_document_json(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *document = get_handle(interp, state, objv[0], DOCUMENT);
    if (document == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result =
        bigip_document_json(document->pointer, arena_text(&arena, state, objv[1]), &json, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, new_text(state, json));
    bigip_text_free(json);
    return TCL_OK;
}

/* document_view document: a view with the native objects that the document sets. */
int
cmd_document_view(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *document = get_handle(interp, state, objv[0], DOCUMENT);
    if (document == NULL) {
        return TCL_ERROR;
    }
    char *json = NULL;
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_document_json(document->pointer, "", &json, &error);
    if (result == BIGIP_SUCCEEDED) {
        result = bigip_document_view(bigip_document_engine(document->pointer), NULL, json, NULL, &view, &error);
        bigip_text_free(json);
    }
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, VIEW, view, NULL));
    return TCL_OK;
}

/* view_document_object view pointer index: the ref of a native object of a block, or an empty value
 * after the last one. */
int
cmd_view_document_object(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    Tcl_WideInt index;
    if (view == NULL || Tcl_GetWideIntFromObj(interp, objv[2], &index) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const bigip_key *key = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_view_document_object(view->pointer, arena_text(&arena, state, objv[1]),
                                                           (size_t) index, &key, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    if (key != NULL) {
        Tcl_SetObjResult(interp, key_out(state, key));
    }
    return TCL_OK;
}

/* view_named view kinds path: the ref of the object with a path and one of some kinds. */
int
cmd_view_named(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    Arena arena = {0};
    const char *const *kinds = NULL;
    size_t count = 0;
    if (view == NULL || texts_in(interp, state, &arena, objv[1], &kinds, &count) != TCL_OK) {
        arena_free(&arena);
        return TCL_ERROR;
    }
    const bigip_key *key = NULL;
    bigip_error *error = NULL;
    const bigip_result result =
        bigip_view_named(view->pointer, kinds, count, arena_text(&arena, state, objv[2]), &key, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, key_out(state, key));
    return TCL_OK;
}

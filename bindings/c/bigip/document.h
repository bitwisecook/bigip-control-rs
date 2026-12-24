// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_DOCUMENT_H
#define TCL_LSP_BIGIP_BINDING_DOCUMENT_H

#include "control.h"
#include "model/kinds.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <time.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * The documents of the engines that extend BIG-IP: AS3 and Declarative Onboarding (DO) declarations,
 * FAST and iApps requests, and the documents of the Declarative API.
 *
 * bigip_document_parse() reads a document into blocks, checks it, and does no I/O. Each value of a
 * block has the form of its type, a property that is not there has its default, and a link has the
 * block that it leads to. The document lends everything until bigip_document_free().
 *
 * `bigip-control-generate c-documents` writes one header for each engine, such as
 * bigip/document/as3.h. For each class of the engine, such as `Pool`, it has:
 *
 * - `bigip_as3_pool`: a struct for a block of the class. Its member `object` goes to the functions for
 *   each class, such as bigip_document_object_path().
 * - `bigip_as3_pool_next()`: each block of the class in a document, at any depth.
 * - `bigip_as3_pool_next_in()` and `bigip_as3_pool_find_in()`: the objects in another one, such as the
 *   pools of an application, and the one with a name.
 * - `bigip_as3_pool_of()`: the struct from a bigip_document_object of any class, if it has the class.
 * - `bigip_as3_monitor_http_base()`: the struct of the class that has the common properties.
 * - `bigip_as3_pool_get_<property>()`: the value of a property, in the C type of the property.
 * - `bigip_as3_pool_next_<property>()`: each item of a list.
 *
 * A getter returns a bigip_got. BIGIP_GOT_EMPTY is a property that is not set and has no default.
 * BIGIP_GOT_FAILED has the error `bigip.document.type` for a value of a wrong type,
 * `bigip.document.missing` for a necessary property that is not there, or `bigip.document.no-object`
 * for a link that leads to nothing.
 *
 * A link to a block gives the block. Some properties can also be an object of the device, a word or a
 * list. The getter gives BIGIP_GOT_WORD for those, and `_get_<property>_value()` gives the value. Then
 * bigip_document_find() gives the object of the device in a view.
 *
 * ```c
 * // Read an AS3 declaration, and print the name of the pool of each HTTPS service.
 * bigip_document *document = NULL;
 * bigip_error *error = NULL;
 * if (bigip_as3_parse(json, &document, &error) == BIGIP_SUCCEEDED) {
 *     bigip_as3_service_https service;
 *     bigip_as3_pool pool;
 *     for (size_t at = 0; bigip_as3_service_https_next(document, &at, &service, &error) == BIGIP_GOT_VALUE;) {
 *         if (bigip_as3_service_https_get_pool(service, &pool, &error) == BIGIP_GOT_VALUE) {
 *             puts(bigip_document_object_name(pool.object));
 *         }
 *     }
 * }
 * bigip_document_free(document);
 * ```
 */

/** A document, with everything that it lends. */
typedef struct bigip_document bigip_document;

/** Form of a value in a document. */
typedef uint32_t bigip_document_type;
enum {
    BIGIP_DOCUMENT_NOTHING = 0, /**< JSON `null`, where the types permit it. */
    BIGIP_DOCUMENT_FLAG, /**< `flag`. */
    BIGIP_DOCUMENT_INTEGER, /**< `integer`, and `text` as decimal digits. */
    BIGIP_DOCUMENT_NUMBER, /**< `number`, and `text` as the document writes it. */
    BIGIP_DOCUMENT_TEXT, /**< `text`. */
    BIGIP_DOCUMENT_ADDRESS, /**< `network`, and `text`. */
    BIGIP_DOCUMENT_TIME, /**< `integer` has the seconds since 1970, and `nanoseconds` the rest. */
    BIGIP_DOCUMENT_LIST, /**< `items`, with `count` of them. */
    BIGIP_DOCUMENT_MAP, /**< `items` with their `names`, with `count` of them. */
    BIGIP_DOCUMENT_BLOCK, /**< A block. `text` has its path for bigip_document_block(). */
    BIGIP_DOCUMENT_DEVICE, /**< An object of the device: its path in `text`, and its kinds in `names`. */
    BIGIP_DOCUMENT_JSON, /**< A value for which the engine publishes no type, as JSON in `text`. */
    BIGIP_DOCUMENT_ERROR /**< The document does not give a correct value. `error` has the reason. */
};

/** A value in a document. Only the members of its type are read. */
typedef struct bigip_document_value {
    bigip_document_type type; /**< Type. */
    bool flag; /**< FLAG. */
    bool secret; /**< True for a secret. Do not show it in a preview, a log or an error. */
    int64_t integer; /**< INTEGER, and the seconds of a TIME. */
    double number; /**< INTEGER and NUMBER. */
    uint32_t nanoseconds; /**< TIME. */
    const char *text; /**< The value as text. */
    const char *link; /**< The name that the document gives, if the value is a link, or NULL. */
    const char *address; /**< DEVICE: the address in the REST service, if the document gives one, or NULL. */
    const bigip_network *network; /**< ADDRESS. */
    const struct bigip_document_value *items; /**< LIST and MAP. */
    const char *const *names; /**< The names of a MAP. The kinds of a DEVICE, such as `ltm/pool`. */
    size_t count; /**< The number of items, or of the kinds of a DEVICE. */
    const bigip_error *error; /**< ERROR. */
} bigip_document_value;

/** A link that leads to a block. */
typedef struct {
    const char *block; /**< The path of the nearest block that has the link. */
    const char *path; /**< The JSON pointer of the link. */
} bigip_document_user;

/** The facts of a block. bigip_block_value() gives its values. */
typedef struct bigip_block {
    const char *path; /**< The JSON pointer, such as `/web/app/pool`. */
    const char *shown; /**< The path for a person. It has `*` in the place of a name that is a secret. */
    const char *native; /**< The path for bigip_view_document_object(). */
    const char *name; /**< The name that the document gives to the block, such as `pool`. */
    const char *class_id; /**< The class, such as `Monitor:http`. NULL if the types do not have it. */
    const char *parent; /**< The path of the block that has this one, or NULL. */
    bigip_document_value others; /**< MAP of the values with a name that the user gives. */
    const char *const *given; /**< The properties that the document gives. The others are defaults. */
    size_t given_count; /**< The number of properties that the document gives. */
    const char *const *unknown; /**< The names in the document that the class does not have. */
    size_t unknown_count; /**< The number of those names. */
    const bigip_document_user *users; /**< Each link that leads to the block. */
    size_t user_count; /**< The number of links. */
} bigip_block;

/** What does not follow the types. It never has a value of the document. */
typedef struct {
    const char *path; /**< The JSON pointer of the value, for a person. */
    const char *rule; /**< Such as `type`, `unknown_property`, `missing` or `limit`. */
    const char *text; /**< The finding as a sentence. */
    const char *property; /**< The property, for the rules `missing` and `unknown_class`, or NULL. */
    const char *const *expected; /**< The types that the value can have, for the rule `type`. */
    size_t expected_count; /**< The number of those types. */
    bool is_error; /**< True for a wrong type. False if it can be correct for another version. */
} bigip_document_finding;

/**
 * Reads a document and checks it. No I/O. What does not follow the types is a finding, and no error.
 * @param engine Engine: `as3`, `do`, `fast`, `iapps`, `iapps-lx` or `declarative-api`.
 * @param class_id Class of a document that is only one object, such as `Pool`. NULL for a whole one.
 * @param json JSON text of the document.
 * @param document Document. Free it with bigip_document_free().
 * @param error Error if the text is not JSON. It has no value of the document.
 */
bigip_result bigip_document_parse(const char *engine, const char *class_id, const char *json,
                                  bigip_document **document, bigip_error **error);
/** Frees a document with everything that it lent. */
void bigip_document_free(bigip_document *document);
/** The engine, such as `as3`. */
const char *bigip_document_engine(const bigip_document *document);
/** The version of the engine that the types are from. */
const char *bigip_document_version(const bigip_document *document);
/** The whole document: a block, or a list of them. */
const bigip_document_value *bigip_document_root(const bigip_document *document);
size_t bigip_document_block_count(const bigip_document *document);
/** Block by index, or NULL. A block comes before the blocks in it. */
const bigip_block *bigip_document_block_at(const bigip_document *document, size_t index);
/** Block at a JSON pointer, such as `/web/app/pool`, or NULL. The whole document is an empty text. */
const bigip_block *bigip_document_block(const bigip_document *document, const char *path);
/** Value of a property, by its name in the document. NULL if it is not set and has no default. */
const bigip_document_value *bigip_block_value(const bigip_block *block, const char *name);
size_t bigip_document_finding_count(const bigip_document *document);
/** Finding by index, or NULL. */
const bigip_document_finding *bigip_document_finding_at(const bigip_document *document, size_t index);
/**
 * The native objects that a document of DO or of the Declarative API sets, lent by the document. No
 * I/O. NULL without an error for a document of another engine. bigip_document_next_native() gives the
 * objects of one block.
 */
const bigip_view *bigip_document_native_view(const bigip_document *document, bigip_error **error);
/** The JSON text of the value at a path, with its secrets. Free it with bigip_text_free(). */
bigip_result bigip_document_json(const bigip_document *document, const char *path, char **json,
                                 bigip_error **error);
/** Always fails: the error of a value that has another type than its property. */
bigip_result bigip_document_misfit(const bigip_block *block, const char *name, bigip_error **error);

/** A block of any class. */
typedef struct bigip_document_object {
    const bigip_document *document; /**< The document that has it. */
    const bigip_block *block; /**< Its facts. */
} bigip_document_object;

/** The JSON pointer of a block, such as `/web/app/pool`. */
static inline const char *bigip_document_object_path(bigip_document_object object) {
    return object.block ? object.block->path : NULL;
}

/** The name that the document gives to a block, such as `pool`. */
static inline const char *bigip_document_object_name(bigip_document_object object) {
    return object.block ? object.block->name : NULL;
}

/** The block that has a block. False for the whole document. */
static inline bool bigip_document_object_parent(bigip_document_object object,
                                                bigip_document_object *parent) {
    if (!object.block || !object.block->parent) return false;
    parent->document = object.document;
    parent->block = bigip_document_block(object.document, object.block->parent);
    return true;
}

/** The next block that has a link to a block, from a cursor that starts at 0. */
static inline bigip_got bigip_document_object_next_user(bigip_document_object object, size_t *cursor,
                                                        bigip_document_object *user) {
    if (!object.block || *cursor >= object.block->user_count) return BIGIP_GOT_EMPTY;
    user->document = object.document;
    user->block = bigip_document_block(object.document, object.block->users[(*cursor)++].block);
    return BIGIP_GOT_VALUE;
}

/** Whether the document gives a property. If not, its getter gives the default. */
static inline bool bigip_document_object_has(bigip_document_object object, const char *property) {
    for (size_t i = 0; object.block && i < object.block->given_count; i++) {
        if (strcmp(object.block->given[i], property) == 0) return true;
    }
    return false;
}

/** True, and the block, if a value is a block or a link to one. */
static inline bool bigip_document_object_of(const bigip_document *document,
                                            const bigip_document_value *value,
                                            bigip_document_object *object) {
    if (!value || value->type != BIGIP_DOCUMENT_BLOCK) return false;
    object->document = document;
    object->block = bigip_document_block(document, value->text);
    return true;
}

/** The object of the device that a value of the type BIGIP_DOCUMENT_DEVICE names, in a view. No I/O. */
static inline bigip_got bigip_document_find(const bigip_document_value *value, const bigip_view *view,
                                            bigip_object *object, bigip_error **error) {
    const bigip_key *key = NULL;
    if (error) *error = NULL;
    if (!value || value->type != BIGIP_DOCUMENT_DEVICE) return BIGIP_GOT_EMPTY;
    if (bigip_view_named(view, value->names, value->count, value->text, &key, error) != BIGIP_SUCCEEDED) {
        return BIGIP_GOT_FAILED;
    }
    object->view = view;
    object->observation = bigip_view_get(view, key);
    return BIGIP_GOT_VALUE;
}

/**
 * The next native object that a block sets, from a cursor that starts at 0, or BIGIP_GOT_EMPTY after the
 * last. The first one is the main object. An object that the document does not name completely fails,
 * and does not hide the next one.
 */
static inline bigip_got bigip_document_next_native(bigip_document_object object, size_t *cursor,
                                                   bigip_object *native, bigip_error **error) {
    bigip_error *problem = NULL;
    const bigip_key *key = NULL;
    const bigip_view *view = bigip_document_native_view(object.document, &problem);
    if (error) *error = problem;
    if (problem) {
        if (!error) bigip_error_free(problem);
        *cursor = SIZE_MAX;
        return BIGIP_GOT_FAILED;
    }
    if (!view || !object.block || *cursor == SIZE_MAX) return BIGIP_GOT_EMPTY;
    if (bigip_view_document_object(view, object.block->native, (*cursor)++, &key, error) != BIGIP_SUCCEEDED) {
        return BIGIP_GOT_FAILED;
    }
    if (!key) return BIGIP_GOT_EMPTY;
    native->view = view;
    native->observation = bigip_view_get(view, key);
    return BIGIP_GOT_VALUE;
}

// The functions below, with `bigip_document_` and `_as_` or `_model_` in their names, are for the
// generated headers.

/** Whether a block has a class, or a variant of it, such as `Monitor:http` for `Monitor`. */
static inline bool bigip_document_model_is(const bigip_block *block, const char *class_id) {
    const size_t length = strlen(class_id);
    const char *own = block ? block->class_id : NULL;
    return own && strncmp(own, class_id, length) == 0 && (own[length] == '\0' || own[length] == ':');
}

static inline bool bigip_document_model_of(bigip_document_object any, const char *class_id,
                                           bigip_document_object *object) {
    if (!bigip_document_model_is(any.block, class_id)) return false;
    *object = any;
    return true;
}

static inline bigip_got bigip_document_model_next(const bigip_document *document, const char *class_id,
                                                  size_t *cursor, bigip_document_object *object) {
    while (*cursor < bigip_document_block_count(document)) {
        const bigip_document_object any = {document, bigip_document_block_at(document, (*cursor)++)};
        if (bigip_document_model_of(any, class_id, object)) return BIGIP_GOT_VALUE;
    }
    return BIGIP_GOT_EMPTY;
}

static inline bigip_got bigip_document_model_next_in(bigip_document_object parent, const char *class_id,
                                                     size_t *cursor, bigip_document_object *object) {
    const bigip_document_value *others = parent.block ? &parent.block->others : NULL;
    while (others && *cursor < others->count) {
        const bigip_document_value *value = &others->items[(*cursor)++];
        if (value->type != BIGIP_DOCUMENT_BLOCK) continue;
        const bigip_document_object any = {parent.document,
                                           bigip_document_block(parent.document, value->text)};
        if (bigip_document_model_of(any, class_id, object)) return BIGIP_GOT_VALUE;
    }
    return BIGIP_GOT_EMPTY;
}

static inline bigip_got bigip_document_model_find_in(bigip_document_object parent, const char *class_id,
                                                     const char *name, bigip_document_object *object) {
    size_t cursor = 0;
    bigip_document_object any;
    while (bigip_document_model_next_in(parent, class_id, &cursor, &any) == BIGIP_GOT_VALUE) {
        if (strcmp(any.block->name, name) == 0) {
            *object = any;
            return BIGIP_GOT_VALUE;
        }
    }
    return BIGIP_GOT_EMPTY;
}

/** The value of a property or an item, or its error. */
static inline bigip_got bigip_document_model_got(const bigip_document_value *found,
                                                 const bigip_document_value **value,
                                                 bigip_error **error) {
    if (error) *error = NULL;
    if (!found || found->type == BIGIP_DOCUMENT_NOTHING) return BIGIP_GOT_EMPTY;
    if (found->type == BIGIP_DOCUMENT_ERROR) {
        if (error) *error = bigip_error_copy(found->error);
        return BIGIP_GOT_FAILED;
    }
    *value = found;
    return BIGIP_GOT_VALUE;
}

static inline bigip_got bigip_document_as_value(bigip_document_object object, const char *name,
                                                const bigip_document_value *found,
                                                const bigip_document_value **value, bigip_error **error) {
    (void) object;
    (void) name;
    return bigip_document_model_got(found, value, error);
}

static inline bigip_got bigip_document_model_typed(bigip_document_object object, const char *name,
                                                   const bigip_document_value *found, bool fits,
                                                   const bigip_document_value **value,
                                                   bigip_error **error) {
    const bigip_got got = bigip_document_model_got(found, value, error);
    if (got != BIGIP_GOT_VALUE || fits) return got;
    bigip_document_misfit(object.block, name, error);
    return BIGIP_GOT_FAILED;
}

static inline bigip_got bigip_document_as_text(bigip_document_object object, const char *name,
                                               const bigip_document_value *found, const char **text,
                                               bigip_error **error) {
    const bigip_document_value *value = NULL;
    const bool fits = found && found->type == BIGIP_DOCUMENT_TEXT;
    const bigip_got got = bigip_document_model_typed(object, name, found, fits, &value, error);
    if (got == BIGIP_GOT_VALUE) *text = value->text;
    return got;
}

static inline bigip_got bigip_document_as_flag(bigip_document_object object, const char *name,
                                               const bigip_document_value *found, bool *flag,
                                               bigip_error **error) {
    const bigip_document_value *value = NULL;
    const bool fits = found && found->type == BIGIP_DOCUMENT_FLAG;
    const bigip_got got = bigip_document_model_typed(object, name, found, fits, &value, error);
    if (got == BIGIP_GOT_VALUE) *flag = value->flag;
    return got;
}

static inline bigip_got bigip_document_as_integer(bigip_document_object object, const char *name,
                                                  const bigip_document_value *found, int64_t *integer,
                                                  bigip_error **error) {
    const bigip_document_value *value = NULL;
    const bool fits = found && found->type == BIGIP_DOCUMENT_INTEGER;
    const bigip_got got = bigip_document_model_typed(object, name, found, fits, &value, error);
    if (got == BIGIP_GOT_VALUE) *integer = value->integer;
    return got;
}

static inline bigip_got bigip_document_as_number(bigip_document_object object, const char *name,
                                                 const bigip_document_value *found, double *number,
                                                 bigip_error **error) {
    const bigip_document_value *value = NULL;
    const bool fits =
        found && (found->type == BIGIP_DOCUMENT_INTEGER || found->type == BIGIP_DOCUMENT_NUMBER);
    const bigip_got got = bigip_document_model_typed(object, name, found, fits, &value, error);
    if (got == BIGIP_GOT_VALUE) *number = value->number;
    return got;
}

static inline bigip_got bigip_document_as_network(bigip_document_object object, const char *name,
                                                  const bigip_document_value *found,
                                                  const bigip_network **network, bigip_error **error) {
    const bigip_document_value *value = NULL;
    const bool fits = found && found->type == BIGIP_DOCUMENT_ADDRESS && found->network;
    const bigip_got got = bigip_document_model_typed(object, name, found, fits, &value, error);
    if (got == BIGIP_GOT_VALUE) *network = value->network;
    return got;
}

static inline bigip_got bigip_document_as_time(bigip_document_object object, const char *name,
                                               const bigip_document_value *found, time_t *time,
                                               bigip_error **error) {
    const bigip_document_value *value = NULL;
    const bool fits = found && found->type == BIGIP_DOCUMENT_TIME;
    const bigip_got got = bigip_document_model_typed(object, name, found, fits, &value, error);
    if (got == BIGIP_GOT_VALUE) *time = (time_t) value->integer;
    return got;
}

/** A block, of a class or of any one for NULL. Another value gives BIGIP_GOT_WORD. */
static inline bigip_got bigip_document_as_object(bigip_document_object object, const char *name,
                                                 const bigip_document_value *found, const char *class_id,
                                                 bigip_document_object *target, bigip_error **error) {
    const bigip_document_value *value = NULL;
    (void) name;
    const bigip_got got = bigip_document_model_got(found, &value, error);
    if (got != BIGIP_GOT_VALUE) return got;
    if (value->type != BIGIP_DOCUMENT_BLOCK) return BIGIP_GOT_WORD;
    const bigip_block *block = bigip_document_block(object.document, value->text);
    if (class_id && !bigip_document_model_is(block, class_id)) return BIGIP_GOT_WORD;
    target->document = object.document;
    target->block = block;
    return BIGIP_GOT_VALUE;
}

/** The next item of a list or a map, from a cursor that starts at 0. NULL after the last. */
static inline const bigip_document_value *
bigip_document_model_item(const bigip_document_value *list, size_t *cursor, const char **name) {
    if (!list || (list->type != BIGIP_DOCUMENT_LIST && list->type != BIGIP_DOCUMENT_MAP) ||
        *cursor >= list->count) {
        return NULL;
    }
    if (name && list->type == BIGIP_DOCUMENT_MAP) *name = list->names[*cursor];
    return &list->items[(*cursor)++];
}

#ifdef __cplusplus
}
#endif
#endif

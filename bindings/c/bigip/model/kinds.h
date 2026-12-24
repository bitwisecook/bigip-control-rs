// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_MODEL_KINDS_H
#define TCL_LSP_BIGIP_BINDING_MODEL_KINDS_H

#include "../control.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * The base of the generated headers of the model. `bigip-control-generate c` writes one header
 * for each module of the catalogue, such as bigip/model/ltm.h, and catalogue.h includes them all.
 * Each function is `static inline` over the functions of control.h, so a header links nothing new.
 *
 * For each kind, such as `ltm/pool`, a header has:
 *
 * - `bigip_ltm_pool`: a struct that reads an observation of the kind. `bigip_ltm_pool_of()`
 *   makes it, and refuses an observation of another kind.
 * - `bigip_ltm_pool_get_<field>()`: the value of a field. It returns BIGIP_GOT_VALUE and sets
 *   the value, or returns BIGIP_GOT_EMPTY when the field is not set or is null, or
 *   BIGIP_GOT_NOT_LOADED when the load did not read the field. An absent value never looks empty.
 * - For a field of parts, such as the members of a pool: `bigip_ltm_pool_get_members()` gives
 *   the part of a name, and `bigip_ltm_pool_next_members()` gives each part in turn.
 * - `BIGIP_LTM_POOL_KIND` and `BIGIP_LTM_POOL_ACCESS`: the kind, and `manage`, `read` or `refer`.
 *
 * A kind that the library can manage also has:
 *
 * - `bigip_ltm_pool_edit`: the changes to one object in a transaction. `bigip_ltm_pool_edit_of()`
 *   makes it, and refuses a key of another kind.
 * - `bigip_ltm_pool_set_<field>()` and `bigip_ltm_pool_clear_<field>()`, which call
 *   bigip_transaction_set() and bigip_transaction_clear(). A field that the device sets has none.
 * - `bigip_ltm_pool_edit_members()`: the edit of one part, with the path `members`, its name, and
 *   then the field.
 *
 * ```c
 * bigip_ltm_pool pool;
 * const char *mode;
 * if (bigip_ltm_pool_of(bigip_view_get(view, key), &pool) &&
 *     bigip_ltm_pool_get_load_balancing_mode(pool, &mode) == BIGIP_GOT_VALUE) {
 *     puts(mode);
 * }
 * bigip_ltm_pool_edit edit;
 * bigip_ltm_pool_edit_of(tx, key, &edit);
 * bigip_ltm_pool_members_set_ratio(bigip_ltm_pool_edit_members(edit, "/Common/web1:80"), 5, &error);
 * ```
 *
 * A struct borrows: a text that a getter gives, and the observation, stay valid until the view is
 * freed. An edit borrows the transaction, the key and each name, until its last call.
 */

/** What a getter of a generated header found. */
typedef uint32_t bigip_got;
enum {
    BIGIP_GOT_VALUE = 0, /**< The field has a value, which the getter wrote. */
    BIGIP_GOT_EMPTY, /**< The field is not set, or is null. The getter did not write the value. */
    /**
     * The load did not read the field, or its value is opaque. It is the error
     * `bigip.view.not-loaded` of the other bindings: load the field with bigip_device_load().
     */
    BIGIP_GOT_NOT_LOADED,
    /**
     * The value does not have the type of the field, such as an integer in a text. Read it with
     * bigip_observation_field().
     */
    BIGIP_GOT_OTHER_TYPE
};

/** The names of a field of links. Each item has its text, which the view lends. */
typedef struct {
    const bigip_data *items; /**< The names. Read the text of each. */
    size_t count; /**< The number of names. */
} bigip_names;

/** The most names in the path of an edit: two for each level of parts. */
#define BIGIP_EDIT_DEPTH 8

/** Where the changes of a generated edit struct go: a transaction, a key, and a path of parts. */
typedef struct {
    bigip_transaction *transaction; /**< The transaction. NULL after a path that is too deep. */
    const bigip_key *key; /**< The key of the object. */
    const char *path[BIGIP_EDIT_DEPTH]; /**< The path to a part, such as `members` and its name. */
    size_t path_count; /**< The number of names in the path. */
} bigip_edit;

// The functions below are for the generated headers.

/** True, and the observation, if it has the kind. */
static inline bool bigip_model_of(const bigip_observation *observation, const char *kind,
                                  const bigip_observation **out) {
    if (!observation || strcmp(bigip_key_kind(bigip_observation_key(observation)), kind) != 0) {
        return false;
    }
    *out = observation;
    return true;
}

/** The value of a known field, or what the state of the field gives. */
static inline bigip_got bigip_model_field(const bigip_observation *observation, const char *name,
                                          const bigip_data **value) {
    const bigip_field *field = observation ? bigip_observation_field(observation, name) : NULL;
    if (!field) return BIGIP_GOT_NOT_LOADED;
    switch (field->state) {
    case BIGIP_FIELD_KNOWN:
        if (field->value.type == BIGIP_DATA_NONE) return BIGIP_GOT_EMPTY;
        *value = &field->value;
        return BIGIP_GOT_VALUE;
    case BIGIP_FIELD_NULL:
    case BIGIP_FIELD_UNSET:
        return BIGIP_GOT_EMPTY;
    default:
        return BIGIP_GOT_NOT_LOADED;
    }
}

static inline bigip_got bigip_model_text(const bigip_observation *observation, const char *name,
                                         const char **value) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(observation, name, &data);
    if (got != BIGIP_GOT_VALUE) return got;
    if (!data->text) return BIGIP_GOT_OTHER_TYPE;
    *value = data->text;
    return BIGIP_GOT_VALUE;
}

static inline bigip_got bigip_model_integer(const bigip_observation *observation, const char *name,
                                            int64_t *value) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(observation, name, &data);
    if (got != BIGIP_GOT_VALUE) return got;
    if (data->type == BIGIP_DATA_INTEGER) {
        *value = data->integer;
        return BIGIP_GOT_VALUE;
    }
    if (data->type == BIGIP_DATA_FLAG) {
        *value = data->flag ? 1 : 0;
        return BIGIP_GOT_VALUE;
    }
    // A decimal integer in a text, as the other bindings read it.
    const char *text = data->type == BIGIP_DATA_TEXT ? data->text : NULL;
    if (!text || !*text) return BIGIP_GOT_OTHER_TYPE;
    const bool negative = *text == '-';
    const char *digit = text + (negative || *text == '+');
    if (!*digit) return BIGIP_GOT_OTHER_TYPE;
    uint64_t number = 0;
    const uint64_t limit = negative ? (uint64_t) INT64_MAX + 1 : (uint64_t) INT64_MAX;
    for (; *digit; ++digit) {
        if (*digit < '0' || *digit > '9') return BIGIP_GOT_OTHER_TYPE;
        const uint64_t next = (uint64_t) (*digit - '0');
        if (number > (limit - next) / 10) return BIGIP_GOT_OTHER_TYPE;
        number = number * 10 + next;
    }
    *value = negative ? (number == (uint64_t) INT64_MAX + 1 ? INT64_MIN : -(int64_t) number)
                      : (int64_t) number;
    return BIGIP_GOT_VALUE;
}

/** True if a text is one of the words of a true flag, in any case. */
static inline bool bigip_model_true(const char *text) {
    static const char *const words[] = {"true", "yes", "enabled", "enable"};
    for (size_t i = 0; i < sizeof words / sizeof *words; ++i) {
        const char *a = text;
        const char *b = words[i];
        while (*a && *b && (*a == *b || *a - 'A' + 'a' == *b)) {
            ++a;
            ++b;
        }
        if (!*a && !*b) return true;
    }
    return false;
}

static inline bigip_got bigip_model_flag(const bigip_observation *observation, const char *name,
                                         bool *value) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(observation, name, &data);
    if (got != BIGIP_GOT_VALUE) return got;
    *value = data->type == BIGIP_DATA_FLAG ? data->flag : data->text && bigip_model_true(data->text);
    return BIGIP_GOT_VALUE;
}

static inline bigip_got bigip_model_links(const bigip_observation *observation, const char *name,
                                          bigip_names *value) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(observation, name, &data);
    if (got != BIGIP_GOT_VALUE) return got;
    if (data->type == BIGIP_DATA_LIST) {
        value->items = data->items;
        value->count = data->count;
    } else if (!data->text) {
        return BIGIP_GOT_OTHER_TYPE;
    } else {
        // One name, or none.
        const bool none = !*data->text || strcmp(data->text, "none") == 0;
        value->items = none ? NULL : data;
        value->count = none ? 0 : 1;
    }
    return BIGIP_GOT_VALUE;
}

/** The part of a name and a kind. */
static inline bigip_got bigip_model_part(const bigip_observation *observation, const char *kind,
                                         const char *name, const bigip_observation **part) {
    const size_t count = observation && name ? bigip_observation_part_count(observation) : 0;
    for (size_t i = 0; i < count; ++i) {
        if (strcmp(bigip_observation_part_name(observation, i), name) == 0 &&
            bigip_model_of(bigip_observation_part_at(observation, i), kind, part)) {
            return BIGIP_GOT_VALUE;
        }
    }
    return BIGIP_GOT_EMPTY;
}

/** The next part of a kind from a cursor, and its name. */
static inline bool bigip_model_next_part(const bigip_observation *observation, const char *kind,
                                         size_t *cursor, const char **name,
                                         const bigip_observation **part) {
    const size_t count = observation ? bigip_observation_part_count(observation) : 0;
    for (size_t i = *cursor; i < count; ++i) {
        if (bigip_model_of(bigip_observation_part_at(observation, i), kind, part)) {
            *cursor = i + 1;
            if (name) *name = bigip_observation_part_name(observation, i);
            return true;
        }
    }
    *cursor = count;
    return false;
}

/** True, and the edit, if the key has the kind. */
static inline bool bigip_model_edit(bigip_transaction *transaction, const bigip_key *key,
                                    const char *kind, bigip_edit *edit) {
    if (!key || strcmp(bigip_key_kind(key), kind) != 0) return false;
    memset(edit, 0, sizeof *edit);
    edit->transaction = transaction;
    edit->key = key;
    return true;
}

/** The edit of a part. A path that is too deep has no transaction, so its calls fail. */
static inline bigip_edit bigip_model_edit_part(bigip_edit edit, const char *field, const char *name) {
    if (edit.path_count + 2 > BIGIP_EDIT_DEPTH) {
        edit.transaction = NULL;
        return edit;
    }
    edit.path[edit.path_count++] = field;
    edit.path[edit.path_count++] = name;
    return edit;
}

static inline bigip_result bigip_model_set(const bigip_edit *edit, const char *field,
                                           const bigip_data *value, bigip_error **error) {
    const char *path[BIGIP_EDIT_DEPTH + 1];
    memcpy(path, edit->path, edit->path_count * sizeof *path);
    path[edit->path_count] = field;
    return bigip_transaction_set(edit->transaction, edit->key, path, edit->path_count + 1, value,
                                 error);
}

/** Sets a text. NULL is a null, which the library refuses: give the default back with a clear. */
static inline bigip_result bigip_model_set_text(const bigip_edit *edit, const char *field,
                                                const char *value, bigip_error **error) {
    bigip_data data;
    memset(&data, 0, sizeof data);
    data.type = value ? BIGIP_DATA_TEXT : BIGIP_DATA_NONE;
    data.text = value;
    return bigip_model_set(edit, field, &data, error);
}

static inline bigip_result bigip_model_set_integer(const bigip_edit *edit, const char *field,
                                                   int64_t value, bigip_error **error) {
    bigip_data data;
    memset(&data, 0, sizeof data);
    data.type = BIGIP_DATA_INTEGER;
    data.integer = value;
    return bigip_model_set(edit, field, &data, error);
}

static inline bigip_result bigip_model_set_flag(const bigip_edit *edit, const char *field,
                                                bool value, bigip_error **error) {
    bigip_data data;
    memset(&data, 0, sizeof data);
    data.type = BIGIP_DATA_FLAG;
    data.flag = value;
    return bigip_model_set(edit, field, &data, error);
}

/** Sets a list of names. It fails without an error if there is no memory for the list. */
static inline bigip_result bigip_model_set_links(const bigip_edit *edit, const char *field,
                                                 const char *const *names, size_t count,
                                                 bigip_error **error) {
    bigip_data *items = count ? (bigip_data *) calloc(count, sizeof *items) : NULL;
    if (count && !items) {
        if (error) *error = NULL;
        return BIGIP_FAILED;
    }
    for (size_t i = 0; i < count; ++i) {
        items[i].type = BIGIP_DATA_TEXT;
        items[i].text = names[i];
    }
    bigip_data data;
    memset(&data, 0, sizeof data);
    data.type = BIGIP_DATA_LIST;
    data.items = items;
    data.count = count;
    const bigip_result result = bigip_model_set(edit, field, &data, error);
    free(items);
    return result;
}

static inline bigip_result bigip_model_clear(const bigip_edit *edit, const char *field,
                                             bigip_error **error) {
    const char *path[BIGIP_EDIT_DEPTH + 1];
    memcpy(path, edit->path, edit->path_count * sizeof *path);
    path[edit->path_count] = field;
    return bigip_transaction_clear(edit->transaction, edit->key, path, edit->path_count + 1, error);
}

#ifdef __cplusplus
}
#endif
#endif

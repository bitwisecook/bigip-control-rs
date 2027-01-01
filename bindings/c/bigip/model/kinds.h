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
#include <time.h>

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
 * - `bigip_ltm_pool`: a struct for an object of the kind. Its member `object` goes to the functions
 *   for each kind, such as bigip_object_name(). types.h has the struct of each kind.
 * - `bigip_ltm_pool_find()`: the object of a name in a view. `bigip_ltm_pool_next()` gives each one.
 * - `bigip_ltm_pool_of()`: the struct from a bigip_object of any kind, if it has the kind.
 * - `bigip_ltm_pool_get_<field>()`: the value of a field, in the C type of the field.
 * - `bigip_ltm_pool_next_<field>()`: each target of a list of links, or each part, such as a member.
 *
 * A getter returns a bigip_got: BIGIP_GOT_VALUE, BIGIP_GOT_EMPTY for a field that is not set on the
 * device, or BIGIP_GOT_FAILED with an error. So a field that the load did not read never looks empty.
 *
 * The C type of a field:
 *
 * - A field of two opposite words, such as `enabled` and `disabled`, is a `bool`.
 * - A field of some words has an enum, such as `bigip_ltm_pool_load_balancing_mode`. A word that this
 *   version does not know gives its `_UNRECOGNISED` value, and `_get_<field>_text()` gives the word.
 *   `<enum>_text()` and `<enum>_from()` change a value to its word and back.
 * - A time is a `time_t`. An address and an endpoint are a bigip_endpoint, and a network is a
 *   bigip_network. The destination of a monitor is a bigip_probe_target. The view lends them, so do
 *   not free them.
 * - A number that can also be a word, such as `indefinite`, is a bigip_number_or_word.
 * - A list is a bigip_texts, bigip_numbers, bigip_addresses or bigip_networks.
 * - A link to one object gives the object itself: `bigip_ltm_virtual_get_default_pool()` gives a
 *   `bigip_ltm_pool`. A link to one of many kinds gives a bigip_object. If the view does not have the
 *   target, the getter fails with `bigip.view.not-loaded` or `bigip.view.not-found`.
 *   `_get_<field>_name()` gives the full path of the target, also without the target.
 *
 * A kind that the library can manage also has:
 *
 * - `bigip_ltm_pool_edit`: the changes to one object in a transaction. `bigip_ltm_pool_edit_of()`
 *   makes it, and refuses a key of another kind.
 * - `bigip_ltm_pool_set_<field>()` and `bigip_ltm_pool_clear_<field>()`, which call
 *   bigip_transaction_set() and bigip_transaction_clear(). A field that the device sets has none.
 * - `bigip_ltm_pool_edit_members()`: the edit of one part, by its name.
 *
 * ```c
 * // Find a virtual server in the view, and follow the link to its pool.
 * bigip_ltm_virtual server;
 * bigip_ltm_pool pool;
 * bigip_ltm_pool_member member;
 * if (bigip_ltm_virtual_find(view, "/Common/checkout", &server, &error) == BIGIP_GOT_VALUE &&
 *     bigip_ltm_virtual_get_default_pool(server, &pool, &error) == BIGIP_GOT_VALUE) {
 *     // Print the name of each member.
 *     for (size_t at = 0; bigip_ltm_pool_next_members(pool, &at, &member, &error) == BIGIP_GOT_VALUE;) {
 *         puts(bigip_object_name(member.object));
 *     }
 * }
 * // Change the ratio of one member. The device gets the change with the commit of the transaction.
 * bigip_ltm_pool_edit edit;
 * if (bigip_ltm_pool_edit_of(tx, bigip_object_ref(pool.object), &edit)) {
 *     bigip_ltm_pool_member_set_ratio(bigip_ltm_pool_edit_members(edit, "/Common/web1:80"), 5, &error);
 * }
 * ```
 *
 * A struct borrows: everything that a getter gives stays valid until the view is freed. Only an error
 * belongs to you. An edit borrows the transaction, the key and each name, until its last call. Each
 * `error` can be NULL. A call that does not fail sets it to NULL.
 */

/** What a getter of a generated header found. */
typedef uint32_t bigip_got;
enum {
    BIGIP_GOT_VALUE = 0, /**< The getter wrote the value. */
    BIGIP_GOT_EMPTY, /**< The field is not set on the device, or the list has no more items. */
    BIGIP_GOT_WORD, /**< The field has a word in place of a link, such as `automap`. Get its name. */
    BIGIP_GOT_FAILED /**< The view cannot give the value. The error has the reason. */
};

/** An object of any kind, or a part of one, in a view. */
typedef struct bigip_object {
    const bigip_view *view; /**< The view that has it. */
    const bigip_observation *observation; /**< What the load read about it. */
} bigip_object;

/** An integer, or a word in its place. */
typedef struct bigip_number_or_word {
    const char *word; /**< The word, such as `indefinite`, or NULL if it is a number. */
    int64_t number; /**< The number, if `word` is NULL. */
} bigip_number_or_word;

/** A list of texts. bigip_texts_at() gives one. */
typedef struct bigip_texts {
    const bigip_data *items; /**< The items. */
    size_t count; /**< The number of items. */
} bigip_texts;

/** A list of integers. bigip_numbers_at() gives one. */
typedef struct bigip_numbers {
    bigip_texts texts; /**< The items as texts. */
    size_t count; /**< The number of items. */
} bigip_numbers;

/** A list of addresses. bigip_addresses_at() gives one. */
typedef struct bigip_addresses {
    const bigip_view *view; /**< The view that has the list. */
    bigip_texts texts; /**< The items as texts. */
    size_t count; /**< The number of items. */
} bigip_addresses;

/** A list of networks. bigip_networks_at() gives one. */
typedef struct bigip_networks {
    const bigip_view *view; /**< The view that has the list. */
    bigip_texts texts; /**< The items as texts. */
    size_t count; /**< The number of items. */
} bigip_networks;

/** An item of a list, or NULL after the last. */
static inline const char *bigip_texts_at(bigip_texts list, size_t index) {
    return index < list.count ? list.items[index].text : NULL;
}

/** The most names in the path of an edit: two for each level of parts. */
#define BIGIP_EDIT_DEPTH 8

/** Where the changes of a generated edit struct go: a transaction, a key, and a path of parts. */
typedef struct {
    bigip_transaction *transaction; /**< The transaction. NULL after a path that is too deep. */
    const bigip_key *key; /**< The key of the object. */
    const char *path[BIGIP_EDIT_DEPTH]; /**< The path to a part, such as `members` and its name. */
    size_t path_count; /**< The number of names in the path. */
} bigip_edit;

/** The key of an object, lent by the view. NULL for an empty struct. */
static inline const bigip_key *bigip_object_ref(bigip_object object) {
    return object.observation ? bigip_observation_key(object.observation) : NULL;
}

/** The kind of an object, such as `ltm/pool`. */
static inline const char *bigip_object_kind(bigip_object object) {
    return bigip_key_kind(bigip_object_ref(object));
}

/** The full name of an object, such as `/Common/web`. Empty for the only object of its kind. */
static inline const char *bigip_object_name(bigip_object object) {
    return bigip_key_name(bigip_object_ref(object));
}

/** The object that has a part, such as the pool of a member. False for an object that is no part. */
static inline bool bigip_object_parent(bigip_object object, bigip_object *parent) {
    const bigip_key *key = bigip_key_parent(bigip_object_ref(object));
    const bigip_observation *found = key ? bigip_view_get(object.view, key) : NULL;
    if (!found) return false;
    parent->view = object.view;
    parent->observation = found;
    return true;
}

// The functions below, with `bigip_model_` in their names, are for the generated headers.

static inline bigip_got bigip_model_fail(bigip_result result, bigip_got otherwise) {
    if (result == BIGIP_SUCCEEDED) return otherwise;
    return BIGIP_GOT_FAILED;
}

/** True, and the object, if it has the kind. */
static inline bool bigip_model_of(bigip_object object, const char *kind, bigip_object *out) {
    if (!object.observation || strcmp(bigip_object_kind(object), kind) != 0) return false;
    *out = object;
    return true;
}

/** The object of a kind and a name. The name of the only object of its kind is NULL. */
static inline bigip_got bigip_model_find(const bigip_view *view, const char *kind, const char *name,
                                         bigip_object *object, bigip_error **error) {
    bigip_key *key = NULL;
    if (bigip_key_new(kind, name ? name : "", &key, error) != BIGIP_SUCCEEDED) return BIGIP_GOT_FAILED;
    const bigip_observation *found = bigip_view_get(view, key);
    bigip_key_free(key);
    if (!found) return bigip_model_fail(bigip_view_check_object(view, kind, name, error), BIGIP_GOT_EMPTY);
    if (bigip_observation_presence(found) == 0) return BIGIP_GOT_EMPTY;
    object->view = view;
    object->observation = found;
    return BIGIP_GOT_VALUE;
}

/** Ends a list that failed, so that a loop which goes on after an error stops. */
static inline bigip_got bigip_model_list_failed(size_t *cursor) {
    *cursor = SIZE_MAX;
    return BIGIP_GOT_FAILED;
}

/** The next object of a kind from a cursor. */
static inline bigip_got bigip_model_next(const bigip_view *view, const char *kind, size_t *cursor,
                                         bigip_object *object, bigip_error **error) {
    // A kind that the load did not read is an error, and not an empty list.
    if (*cursor == 0 && bigip_view_check_kind(view, kind, error) != BIGIP_SUCCEEDED) {
        return bigip_model_list_failed(cursor);
    }
    if (error) *error = NULL;
    const size_t count = bigip_view_count(view);
    while (*cursor < count) {
        const bigip_object found = {view, bigip_view_at(view, (*cursor)++)};
        if (bigip_observation_presence(found.observation) != 0 && bigip_model_of(found, kind, object)) {
            return BIGIP_GOT_VALUE;
        }
    }
    return BIGIP_GOT_EMPTY;
}

/** The value of a field. */
static inline bigip_got bigip_model_field(bigip_object object, const char *name, const bigip_data **value,
                                          bigip_error **error) {
    if (error) *error = NULL;
    const bigip_field *field =
        object.observation ? bigip_observation_field(object.observation, name) : NULL;
    if (field && field->state == BIGIP_FIELD_KNOWN && field->value.type != BIGIP_DATA_NONE) {
        *value = &field->value;
        return BIGIP_GOT_VALUE;
    }
    return bigip_model_fail(bigip_view_check_field(object.view, bigip_object_ref(object), name, error),
                            BIGIP_GOT_EMPTY);
}

/** The error of a value that does not fit its field. */
static inline bigip_got bigip_model_misfit(bigip_object object, const char *name, const char *text,
                                           bigip_error **error) {
    bigip_view_misfit(bigip_object_ref(object), name, text, error);
    return BIGIP_GOT_FAILED;
}

static inline bigip_got bigip_model_text(bigip_object object, const char *name, const char **value,
                                         bigip_error **error) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(object, name, &data, error);
    if (got == BIGIP_GOT_VALUE) *value = data->text;
    return got;
}

/** True, and the number, if a text is a decimal integer. */
static inline bool bigip_model_number(const char *text, int64_t *value) {
    const bool negative = *text == '-';
    const char *digit = text + (negative || *text == '+');
    if (!*digit) return false;
    uint64_t number = 0;
    const uint64_t limit = negative ? (uint64_t) INT64_MAX + 1 : (uint64_t) INT64_MAX;
    for (; *digit; ++digit) {
        if (*digit < '0' || *digit > '9') return false;
        const uint64_t next = (uint64_t) (*digit - '0');
        if (number > (limit - next) / 10) return false;
        number = number * 10 + next;
    }
    *value = negative ? (number == (uint64_t) INT64_MAX + 1 ? INT64_MIN : -(int64_t) number)
                      : (int64_t) number;
    return true;
}

static inline bigip_number_or_word bigip_model_number_or_word(const char *text) {
    bigip_number_or_word value = {NULL, 0};
    if (!bigip_model_number(text, &value.number)) value.word = text;
    return value;
}

static inline bigip_got bigip_model_integer(bigip_object object, const char *name, int64_t *value,
                                            bigip_error **error) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(object, name, &data, error);
    if (got != BIGIP_GOT_VALUE) return got;
    if (data->type == BIGIP_DATA_FLAG) {
        *value = data->flag ? 1 : 0;
        return got;
    }
    return bigip_model_number(data->text, value) ? got : bigip_model_misfit(object, name, data->text, error);
}

static inline bigip_got bigip_model_integer_or_word(bigip_object object, const char *name,
                                                    bigip_number_or_word *value, bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got == BIGIP_GOT_VALUE) *value = bigip_model_number_or_word(text);
    return got;
}

static inline bigip_got bigip_model_time(bigip_object object, const char *name, time_t *value,
                                         bigip_error **error) {
    int64_t seconds = 0;
    const bigip_got got = bigip_model_integer(object, name, &seconds, error);
    if (got == BIGIP_GOT_VALUE) *value = (time_t) seconds;
    return got;
}

/** True if a text is one of the words of a true flag, in any case. */
static inline bool bigip_model_true(const char *text) {
    static const char *const words[] = {"true", "yes", "enabled", "enable", "1"};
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

static inline bigip_got bigip_model_flag(bigip_object object, const char *name, bool *value,
                                         bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got == BIGIP_GOT_VALUE) *value = bigip_model_true(text);
    return got;
}

/** The place of a text in a table of words, from 1, or 0 if it is not there. */
static inline int bigip_model_word(const char *text, const char *const *words, size_t count) {
    for (size_t i = 0; text && i < count; ++i) {
        if (strcmp(text, words[i]) == 0) return (int) i + 1;
    }
    return 0;
}

static inline bigip_got bigip_model_address(bigip_object object, const char *name,
                                            const bigip_endpoint **value, bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got != BIGIP_GOT_VALUE) return got;
    const bigip_endpoint *found = bigip_view_lend_address(object.view, text);
    if (!found) return bigip_model_misfit(object, name, text, error);
    *value = found;
    return got;
}

static inline bigip_got bigip_model_endpoint(bigip_object object, const char *name,
                                             const bigip_endpoint **value, bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got != BIGIP_GOT_VALUE) return got;
    const bigip_endpoint *found = bigip_view_lend_endpoint(object.view, text);
    if (!found) return bigip_model_misfit(object, name, text, error);
    *value = found;
    return got;
}

static inline bigip_got bigip_model_network(bigip_object object, const char *name,
                                            const bigip_network **value, bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got != BIGIP_GOT_VALUE) return got;
    const bigip_network *found = bigip_view_lend_network(object.view, text);
    if (!found) return bigip_model_misfit(object, name, text, error);
    *value = found;
    return got;
}

static inline bigip_got bigip_model_probe_target(bigip_object object, const char *name,
                                                 const bigip_probe_target **value, bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got != BIGIP_GOT_VALUE) return got;
    const bigip_probe_target *found = bigip_view_lend_probe_target(object.view, text);
    if (!found) return bigip_model_misfit(object, name, text, error);
    *value = found;
    return got;
}

static inline bigip_got bigip_model_monitors(bigip_object object, const char *name,
                                             const bigip_monitor_policy **value, bigip_error **error) {
    const char *text = NULL;
    const bigip_got got = bigip_model_text(object, name, &text, error);
    if (got != BIGIP_GOT_VALUE) return got;
    const bigip_monitor_policy *found = bigip_view_lend_monitor_policy(object.view, text);
    if (!found) return bigip_model_misfit(object, name, text, error);
    *value = found;
    return got;
}

/** The address and the port of a pool member. */
static inline bigip_got bigip_model_member_endpoint(bigip_object object, const bigip_endpoint **value,
                                                    bigip_error **error) {
    const bigip_field *field = object.observation ? bigip_observation_field(object.observation, "address") : NULL;
    const char *address = field && field->state == BIGIP_FIELD_KNOWN ? field->value.text : NULL;
    if (error) *error = NULL;
    const bigip_endpoint *found = bigip_view_lend_member_endpoint(object.view, bigip_object_name(object), address);
    if (!found) return BIGIP_GOT_EMPTY;
    *value = found;
    return BIGIP_GOT_VALUE;
}

static inline bigip_got bigip_model_texts(bigip_object object, const char *name, bigip_texts *value,
                                          bigip_error **error) {
    const bigip_data *data = NULL;
    const bigip_got got = bigip_model_field(object, name, &data, error);
    if (got != BIGIP_GOT_VALUE) return got;
    if (data->type == BIGIP_DATA_LIST) {
        value->items = data->items;
        value->count = data->count;
    } else {
        // One item, or none.
        const bool none = !*data->text || strcmp(data->text, "none") == 0;
        value->items = none ? NULL : data;
        value->count = none ? 0 : 1;
    }
    return got;
}

static inline bigip_got bigip_model_numbers(bigip_object object, const char *name, bigip_numbers *value,
                                            bigip_error **error) {
    const bigip_got got = bigip_model_texts(object, name, &value->texts, error);
    if (got == BIGIP_GOT_VALUE) value->count = value->texts.count;
    return got;
}

static inline bigip_got bigip_model_addresses(bigip_object object, const char *name, bigip_addresses *value,
                                              bigip_error **error) {
    const bigip_got got = bigip_model_texts(object, name, &value->texts, error);
    if (got != BIGIP_GOT_VALUE) return got;
    value->view = object.view;
    value->count = value->texts.count;
    return got;
}

static inline bigip_got bigip_model_networks(bigip_object object, const char *name, bigip_networks *value,
                                             bigip_error **error) {
    const bigip_got got = bigip_model_texts(object, name, &value->texts, error);
    if (got != BIGIP_GOT_VALUE) return got;
    value->view = object.view;
    value->count = value->texts.count;
    return got;
}

/** The target of a link. */
static inline bigip_got bigip_model_target(const bigip_view *view, const bigip_links *links, size_t index,
                                           bigip_object *target, bigip_error **error) {
    const bigip_key *key = bigip_links_key_at(links, index);
    const bigip_observation *found = key ? bigip_view_get(view, key) : NULL;
    if (error) *error = found ? NULL : bigip_error_copy(bigip_links_error_at(links, index));
    if (!found) return BIGIP_GOT_FAILED;
    target->view = view;
    target->observation = found;
    return BIGIP_GOT_VALUE;
}

/** The next target of a field of links. A target that the view does not have does not hide the others. */
static inline bigip_got bigip_model_next_link(bigip_object object, const char *field, const char *through,
                                              const char *kind, size_t *cursor, bigip_object *target,
                                              bigip_error **error) {
    const bigip_links *links =
        bigip_view_lend_links(object.view, bigip_object_ref(object), field, through, kind, *cursor ? NULL : error);
    if (*cursor && error) *error = NULL;
    if (!links) return *cursor ? (bigip_got) BIGIP_GOT_EMPTY : bigip_model_list_failed(cursor);
    if (*cursor >= bigip_links_count(links)) return BIGIP_GOT_EMPTY;
    return bigip_model_target(object.view, links, (*cursor)++, target, error);
}

/** The links of a field that can point to the selected kind. */
static inline bigip_got bigip_model_links_of_kind(bigip_object object, const char *field, const char *through,
                                          const char *kind, const bigip_links **value,
                                                  bigip_error **error) {
    const bigip_links *links =
        bigip_view_lend_links(object.view, bigip_object_ref(object), field, through, kind, error);
    if (!links) return BIGIP_GOT_FAILED;
    *value = links;
    return BIGIP_GOT_VALUE;
}

/** The links of a field, with the name of each target. */
static inline bigip_got bigip_model_links(bigip_object object, const char *field, const char *through,
                                          const bigip_links **value, bigip_error **error) {
    return bigip_model_links_of_kind(object, field, through, NULL, value, error);
}

/** The word of a field that can have a word in place of a link. */
static inline bigip_got bigip_model_word_of_link(bigip_object object, const char *field, const char **word,
                                                 bigip_error **error) {
    const bigip_got got = bigip_model_text(object, field, word, error);
    if (got == BIGIP_GOT_VALUE && strcmp(*word, "none") == 0) return BIGIP_GOT_EMPTY;
    return got;
}

/** The target of a field with one link. */
static inline bigip_got bigip_model_link(bigip_object object, const char *field, bigip_object *target,
                                         bigip_error **error) {
    size_t cursor = 0;
    return bigip_model_next_link(object, field, NULL, NULL, &cursor, target, error);
}

/** The target of a field with one link, or BIGIP_GOT_WORD. */
static inline bigip_got bigip_model_link_or_word(bigip_object object, const char *field, bigip_object *target,
                                                 bigip_error **error) {
    const bigip_got got = bigip_model_link(object, field, target, error);
    if (got != BIGIP_GOT_EMPTY) return got;
    const char *word = NULL;
    if (bigip_model_word_of_link(object, field, &word, error) == BIGIP_GOT_VALUE) return BIGIP_GOT_WORD;
    return got;
}

/** The full path of the target of a field with one link. */
static inline bigip_got bigip_model_link_name(bigip_object object, const char *field, const char **name,
                                              bigip_error **error) {
    const bigip_links *links = NULL;
    const bigip_got got = bigip_model_links(object, field, NULL, &links, error);
    if (got != BIGIP_GOT_VALUE) return got;
    if (bigip_links_count(links) == 0) return BIGIP_GOT_EMPTY;
    *name = bigip_links_name_at(links, 0);
    return BIGIP_GOT_VALUE;
}

/** The full path of the target of a field with one link, or the word in its place. */
static inline bigip_got bigip_model_link_or_word_name(bigip_object object, const char *field, const char **name,
                                                      bigip_error **error) {
    const bigip_got got = bigip_model_link_name(object, field, name, error);
    return got == BIGIP_GOT_EMPTY ? bigip_model_word_of_link(object, field, name, error) : got;
}

/** The next part of a kind from a cursor. */
static inline bigip_got bigip_model_next_part(bigip_object object, const char *field, const char *kind,
                                              size_t *cursor, bigip_object *part, bigip_error **error) {
    if (*cursor == 0 && bigip_view_check_parts(object.view, bigip_object_ref(object), field, kind, error) !=
                            BIGIP_SUCCEEDED) {
        return bigip_model_list_failed(cursor);
    }
    if (error) *error = NULL;
    const size_t count = bigip_observation_part_count(object.observation);
    while (*cursor < count) {
        const bigip_object found = {object.view, bigip_observation_part_at(object.observation, (*cursor)++)};
        if (bigip_model_of(found, kind, part)) return BIGIP_GOT_VALUE;
    }
    return BIGIP_GOT_EMPTY;
}

/** The part of a name and a kind. */
static inline bigip_got bigip_model_part(bigip_object object, const char *field, const char *kind,
                                         const char *name, bigip_object *part, bigip_error **error) {
    bigip_object found = {NULL, NULL};
    for (size_t cursor = 0;;) {
        const bigip_got got = bigip_model_next_part(object, field, kind, &cursor, &found, error);
        if (got != BIGIP_GOT_VALUE) return got;
        if (name && strcmp(bigip_object_name(found), name) == 0) {
            *part = found;
            return got;
        }
    }
}

/** The next nested block of a field from a cursor. */
static inline bigip_got bigip_model_next_block(bigip_object object, const char *field, const char *kind,
                                               size_t *cursor, bigip_object *block, bigip_error **error) {
    if (*cursor == 0 && bigip_view_check_parts(object.view, bigip_object_ref(object), field, kind, error) !=
                            BIGIP_SUCCEEDED) {
        return bigip_model_list_failed(cursor);
    }
    if (error) *error = NULL;
    const bigip_observation *found = bigip_observation_block_at(object.observation, field, *cursor);
    if (!found) return BIGIP_GOT_EMPTY;
    block->view = object.view;
    block->observation = found;
    ++*cursor;
    return BIGIP_GOT_VALUE;
}

/** The nested block of a name, or the first block for NULL. */
static inline bigip_got bigip_model_block(bigip_object object, const char *field, const char *kind,
                                          const char *name, bigip_object *block, bigip_error **error) {
    bigip_object found = {NULL, NULL};
    for (size_t cursor = 0;;) {
        const bigip_got got = bigip_model_next_block(object, field, kind, &cursor, &found, error);
        if (got != BIGIP_GOT_VALUE) return got;
        if (!name || strcmp(bigip_object_name(found), name) == 0) {
            *block = found;
            return got;
        }
    }
}

/** An item of a list of integers. An item that is not an integer gives its word. */
static inline bigip_number_or_word bigip_numbers_at(bigip_numbers list, size_t index) {
    const char *text = bigip_texts_at(list.texts, index);
    return bigip_model_number_or_word(text ? text : "");
}

/** An item of a list of addresses. NULL for a word, which bigip_texts_at() gives from `texts`. */
static inline const bigip_endpoint *bigip_addresses_at(bigip_addresses list, size_t index) {
    return bigip_view_lend_address(list.view, bigip_texts_at(list.texts, index));
}

/** An item of a list of networks. NULL for a word, which bigip_texts_at() gives from `texts`. */
static inline const bigip_network *bigip_networks_at(bigip_networks list, size_t index) {
    return bigip_view_lend_network(list.view, bigip_texts_at(list.texts, index));
}

/**
 * The next object that links to an object, from a cursor that starts at 0. The user of a certificate can
 * be a part, such as an entry of a client SSL profile.
 * @param object Object.
 * @param cursor Place in the list.
 * @param user Object that has the link.
 * @param field Catalogue name of the field with the link, or NULL if you do not need it.
 * @param error Error if the call fails.
 */
static inline bigip_got bigip_object_next_user(bigip_object object, size_t *cursor, bigip_object *user,
                                               const char **field, bigip_error **error) {
    const bigip_links *users = bigip_view_lend_users(object.view, bigip_object_ref(object), *cursor ? NULL : error);
    if (*cursor && error) *error = NULL;
    if (!users) return *cursor ? (bigip_got) BIGIP_GOT_EMPTY : bigip_model_list_failed(cursor);
    if (*cursor >= bigip_links_count(users)) return BIGIP_GOT_EMPTY;
    if (field) *field = bigip_links_field_at(users, *cursor);
    return bigip_model_target(object.view, users, (*cursor)++, user, error);
}

/** True if the load read every kind that can use an object, so bigip_object_next_user() gives each user. */
static inline bool bigip_object_knows_users(bigip_object object) {
    return bigip_links_complete(bigip_view_lend_users(object.view, bigip_object_ref(object), NULL));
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

/** Sets a list of texts. It fails without an error if there is no memory for the list. */
static inline bigip_result bigip_model_set_texts(const bigip_edit *edit, const char *field,
                                                 const char *const *values, size_t count,
                                                 bigip_error **error) {
    bigip_data *items = count ? (bigip_data *) calloc(count, sizeof *items) : NULL;
    if (count && !items) {
        if (error) *error = NULL;
        return BIGIP_FAILED;
    }
    for (size_t i = 0; i < count; ++i) {
        items[i].type = BIGIP_DATA_TEXT;
        items[i].text = values[i];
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

/** Sets a word of an enum. The value of an unknown word has no text, so it is an error. */
static inline bigip_result bigip_model_set_word(const bigip_edit *edit, const char *field, const char *word,
                                                bigip_error **error) {
    if (!word) return bigip_view_misfit(edit->key, field, "the value of the enum", error);
    return bigip_model_set_text(edit, field, word, error);
}

/** Sets a secret from a token. Only the driver gets the secret. */
static inline bigip_result bigip_model_set_secret(const bigip_edit *edit, const char *field,
                                                  const bigip_secret_token *token, bigip_error **error) {
    const char *path[BIGIP_EDIT_DEPTH + 1];
    memcpy(path, edit->path, edit->path_count * sizeof *path);
    path[edit->path_count] = field;
    return bigip_transaction_secret(edit->transaction, edit->key, path, edit->path_count + 1, token, error);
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

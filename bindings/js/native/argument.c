/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The arguments of a call from JavaScript: texts, arrays and values of fields.
 */

/* Texts and arrays for one call. They are freed together. */
typedef struct {
    void **items;
    size_t count, capacity;
} arena;

static void *keep(arena *self, void *item) {
    if (item == NULL) return NULL;
    if (self->count == self->capacity) {
        size_t capacity = self->capacity ? self->capacity * 2 : 16;
        void **items = realloc(self->items, capacity * sizeof *items);
        if (items == NULL) {
            free(item);
            return NULL;
        }
        self->items = items;
        self->capacity = capacity;
    }
    self->items[self->count++] = item;
    return item;
}

static void arena_free(arena *self) {
    for (size_t i = 0; i < self->count; ++i) free(self->items[i]);
    free(self->items);
    self->items = NULL;
    self->count = self->capacity = 0;
}

static bool is_nullish(napi_env env, napi_value value) {
    napi_valuetype kind;
    return napi_typeof(env, value, &kind) == napi_ok && (kind == napi_null || kind == napi_undefined);
}

/* A string argument, or NULL with a pending exception. */
static char *text_arg(napi_env env, napi_value value, arena *texts) {
    napi_valuetype kind;
    if (napi_typeof(env, value, &kind) != napi_ok || kind != napi_string) {
        napi_throw_type_error(env, NULL, "expected a string");
        return NULL;
    }
    char *text = keep(texts, utf8(env, value));
    if (text == NULL) napi_throw_error(env, NULL, "there is not sufficient memory");
    return text;
}

/* A string or null. *ok is false with a pending exception. */
static char *optional_text(napi_env env, napi_value value, arena *texts, bool *ok) {
    *ok = true;
    if (is_nullish(env, value)) return NULL;
    char *text = text_arg(env, value, texts);
    *ok = text != NULL;
    return text;
}

/* An array of strings. */
static bool texts_arg(napi_env env, napi_value value, arena *texts, const char ***items, size_t *count) {
    bool array = false;
    uint32_t length = 0;
    *items = NULL;
    *count = 0;
    if (napi_is_array(env, value, &array) != napi_ok || !array ||
        napi_get_array_length(env, value, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected an array of strings");
        return false;
    }
    const char **list = keep(texts, calloc(length ? length : 1, sizeof *list));
    if (list == NULL) return false;
    for (uint32_t i = 0; i < length; ++i) {
        napi_value item;
        if (napi_get_element(env, value, i, &item) != napi_ok || (list[i] = text_arg(env, item, texts)) == NULL) {
            return false;
        }
    }
    *items = list;
    *count = length;
    return true;
}

/* A count from 0: a safe integer or a bigint. False with a pending RangeError. */
static bool count_arg(napi_env env, napi_value value, uint64_t *out, const char *refusal) {
    napi_valuetype kind;
    bool lossless = false;
    double number;
    if (napi_typeof(env, value, &kind) != napi_ok) return false;
    if (kind == napi_bigint && napi_get_value_bigint_uint64(env, value, out, &lossless) == napi_ok && lossless) return true;
    if (kind == napi_number && napi_get_value_double(env, value, &number) == napi_ok && number >= 0 &&
        number <= 9007199254740991.0 && number == (double)(uint64_t)number) {
        *out = (uint64_t)number;
        return true;
    }
    napi_throw_range_error(env, NULL, refusal);
    return false;
}

/* A value of a field: null, a Boolean, a safe integer, a bigint, a string, or an array of these. */
static bool data_arg(napi_env env, napi_value value, arena *texts, bigip_data *out, bool nested) {
    napi_valuetype kind;
    memset(out, 0, sizeof *out);
    if (napi_typeof(env, value, &kind) != napi_ok) return false;
    switch (kind) {
    case napi_null:
    case napi_undefined:
        out->type = BIGIP_DATA_NONE;
        return true;
    case napi_boolean:
        out->type = BIGIP_DATA_FLAG;
        return napi_get_value_bool(env, value, &out->flag) == napi_ok;
    case napi_number: {
        double number;
        if (napi_get_value_double(env, value, &number) != napi_ok || !(number <= 9007199254740991.0) ||
            !(number >= -9007199254740991.0) || number != (double)(int64_t)number) {
            napi_throw_range_error(env, NULL, "a number must be a safe integer; give a bigint for a larger one");
            return false;
        }
        out->type = BIGIP_DATA_INTEGER;
        out->integer = (int64_t)number;
        return true;
    }
    case napi_bigint: {
        bool lossless = false;
        if (napi_get_value_bigint_int64(env, value, &out->integer, &lossless) != napi_ok || !lossless) {
            napi_throw_range_error(env, NULL, "the integer is out of the range of 64 bits");
            return false;
        }
        out->type = BIGIP_DATA_INTEGER;
        return true;
    }
    case napi_string:
        out->type = BIGIP_DATA_TEXT;
        return (out->text = text_arg(env, value, texts)) != NULL;
    case napi_object: {
        bool array = false;
        uint32_t length = 0;
        if (!nested && napi_is_array(env, value, &array) == napi_ok && array &&
            napi_get_array_length(env, value, &length) == napi_ok) {
            bigip_data *items = keep(texts, calloc(length ? length : 1, sizeof *items));
            if (items == NULL) return false;
            for (uint32_t i = 0; i < length; ++i) {
                napi_value item;
                if (napi_get_element(env, value, i, &item) != napi_ok ||
                    !data_arg(env, item, texts, &items[i], true)) {
                    return false;
                }
            }
            out->type = BIGIP_DATA_LIST;
            out->items = items;
            out->count = length;
            return true;
        }
        break;
    }
    default:
        break;
    }
    napi_throw_type_error(env, NULL, "a value is a string, a Boolean, an integer, null, or an array of these");
    return false;
}

/* The arguments of a sync call with no I/O. */

#define ARGS(n)                                                                                \
    size_t count = (n);                                                                        \
    napi_value args[(n)];                                                                      \
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < (n)) {      \
        napi_throw_type_error(env, NULL, "too few arguments");                                 \
        return NULL;                                                                           \
    }

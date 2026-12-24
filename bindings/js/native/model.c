/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The model: the interface of the generated classes, and the links between the objects of a view.
 */

/* The observation at a path of indexes in a view: an object, then a part of it, and so on. NULL with a pending
 * exception. */
static const bigip_observation *observed_arg(napi_env env, const bigip_view *view, napi_value path) {
    const bigip_observation *found = NULL;
    uint32_t length = 0;
    if (napi_get_array_length(env, path, &length) == napi_ok) {
        for (uint32_t i = 0; i < length; ++i) {
            napi_value item;
            uint32_t index = 0;
            if (napi_get_element(env, path, i, &item) != napi_ok ||
                napi_get_value_uint32(env, item, &index) != napi_ok) {
                found = NULL;
                break;
            }
            found = i == 0 ? bigip_view_at(view, index) : bigip_observation_part_at(found, index);
        }
    }
    if (found == NULL) napi_throw_error(env, NULL, "the view has no object at this path");
    return found;
}

/* The links as {complete, entries}, where each entry is [name, key, field, error]. It frees them. */
static napi_value links_value(napi_env env, bigip_links *links) {
    napi_value object, entries;
    const size_t count = bigip_links_count(links);
    napi_create_object(env, &object);
    napi_create_array_with_length(env, count, &entries);
    for (size_t i = 0; i < count; ++i) {
        napi_value entry;
        napi_create_array_with_length(env, 4, &entry);
        napi_set_element(env, entry, 0, string_or_null(env, bigip_links_name_at(links, i)));
        napi_set_element(env, entry, 1, key_value(env, bigip_links_key_at(links, i)));
        napi_set_element(env, entry, 2, string_or_null(env, bigip_links_field_at(links, i)));
        napi_set_element(env, entry, 3, error_value(env, bigip_links_error_at(links, i)));
        napi_set_element(env, entries, (uint32_t)i, entry);
    }
    set_bool(env, object, "complete", bigip_links_complete(links));
    napi_set_named_property(env, object, "entries", entries);
    bigip_links_free(links);
    return object;
}

/* viewLinks(view, path, field, through|null, kind|null) */
static napi_value view_links(napi_env env, napi_callback_info info) {
    ARGS(5)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    const bigip_observation *observed = observed_arg(env, view->ptr, args[1]);
    if (observed == NULL) return NULL;
    arena texts = {0};
    bool through_ok = false, kind_ok = false;
    const char *field = text_arg(env, args[2], &texts);
    const char *through = field != NULL ? optional_text(env, args[3], &texts, &through_ok) : NULL;
    const char *kind = through_ok ? optional_text(env, args[4], &texts, &kind_ok) : NULL;
    if (!kind_ok) {
        arena_free(&texts);
        return NULL;
    }
    bigip_links *links = NULL;
    bigip_error *error = NULL;
    const bigip_result result =
        bigip_view_links(view->ptr, bigip_observation_key(observed), field, through, kind, &links, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, links_value(env, links)) : failed(env, error);
}

/* viewUsers(view, path) */
static napi_value view_users(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    const bigip_observation *observed = observed_arg(env, view->ptr, args[1]);
    if (observed == NULL) return NULL;
    bigip_links *links = NULL;
    bigip_error *error = NULL;
    if (bigip_view_users(view->ptr, bigip_observation_key(observed), &links, &error) != BIGIP_SUCCEEDED) {
        return failed(env, error);
    }
    return pair(env, NULL, links_value(env, links));
}

/* viewCheckField(view, path, field) gives the error of a field that has no value to read. */
static napi_value view_check_field(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    const bigip_observation *observed = observed_arg(env, view->ptr, args[1]);
    if (observed == NULL) return NULL;
    arena texts = {0};
    const char *field = text_arg(env, args[2], &texts);
    if (field == NULL) return NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_view_check_field(view->ptr, bigip_observation_key(observed), field, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, NULL) : failed(env, error);
}

/* viewCheckParts(view, path, field, kind) gives the error of a list of parts that is not complete. */
static napi_value view_check_parts(napi_env env, napi_callback_info info) {
    ARGS(4)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    const bigip_observation *observed = observed_arg(env, view->ptr, args[1]);
    if (observed == NULL) return NULL;
    arena texts = {0};
    const char *field = text_arg(env, args[2], &texts);
    const char *kind = field != NULL ? text_arg(env, args[3], &texts) : NULL;
    if (kind == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_error *error = NULL;
    const bigip_result result =
        bigip_view_check_parts(view->ptr, bigip_observation_key(observed), field, kind, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, NULL) : failed(env, error);
}

/* viewCheckKind(view, kind) gives the error of a kind whose objects the view cannot list. */
static napi_value view_check_kind(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    arena texts = {0};
    const char *kind = text_arg(env, args[1], &texts);
    if (kind == NULL) return NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_view_check_kind(view->ptr, kind, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, NULL) : failed(env, error);
}

/* declaredView(document) gives the view of a document of the Declarative API. No I/O. */
static napi_value declared_view(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    const char *document = text_arg(env, args[0], &texts);
    if (document == NULL) return NULL;
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_declared_view(NULL, document, &view, &error);
    arena_free(&texts);
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = view_value(env, view);
    napi_value kept = wrap(env, H_VIEW, view);
    if (kept == NULL) return NULL;
    napi_set_named_property(env, value, "handle", kept);
    return pair(env, NULL, value);
}

/* viewDeclared(view, index) gives the key of the object of a resource. */
static napi_value view_declared(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *view = handle_of(env, args[0], H_VIEW);
    uint32_t index = 0;
    if (view == NULL || napi_get_value_uint32(env, args[1], &index) != napi_ok) return NULL;
    const bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (bigip_view_declared(view->ptr, index, &key, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    return pair(env, NULL, key_value(env, key));
}

/* viewIsPair(certificateView, certificatePath, keyView, keyPath) */
static napi_value view_is_pair(napi_env env, napi_callback_info info) {
    ARGS(4)
    handle *certificates = handle_of(env, args[0], H_VIEW);
    if (certificates == NULL) return NULL;
    handle *keys = handle_of(env, args[2], H_VIEW);
    if (keys == NULL) return NULL;
    const bigip_observation *certificate = observed_arg(env, certificates->ptr, args[1]);
    if (certificate == NULL) return NULL;
    const bigip_observation *key = observed_arg(env, keys->ptr, args[3]);
    if (key == NULL) return NULL;
    bool is_pair = false;
    bigip_error *error = NULL;
    if (bigip_view_is_pair(certificates->ptr, bigip_observation_key(certificate), keys->ptr,
                           bigip_observation_key(key), &is_pair, &error) != BIGIP_SUCCEEDED) {
        return failed(env, error);
    }
    napi_value value;
    napi_get_boolean(env, is_pair, &value);
    return pair(env, NULL, value);
}

/* interfaceModule(module) gives the JSON text of the interface of one module of the catalogue, with the names of
 * JavaScript. model/_kinds.mjs builds the generated classes from it. */
static napi_value interface_module(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    const char *module = text_arg(env, args[0], &texts);
    if (module == NULL) return NULL;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_interface_module("js", module, &json, &error);
    arena_free(&texts);
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = string_or_null(env, json);
    bigip_text_free(json);
    return pair(env, NULL, value);
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The model: the interface of the generated classes, and the links between the objects of a view.
 */

/* The nested block of a field, from the name and the index at a place of a path, or NULL. */
static const bigip_observation *block_arg(napi_env env, const bigip_observation *owner, napi_value field,
                                          napi_value path, uint32_t place) {
    arena texts = {0};
    napi_value item;
    uint32_t index = 0;
    const bigip_observation *found = NULL;
    const char *name = text_arg(env, field, &texts);
    if (name != NULL && napi_get_element(env, path, place, &item) == napi_ok &&
        napi_get_value_uint32(env, item, &index) == napi_ok) {
        found = bigip_observation_block_at(owner, name, index);
    }
    arena_free(&texts);
    return found;
}

/* The observation at a path in a view: the index of an object, then the index of a part of it, or the name of a
 * field and the index of its block, and so on. NULL with a pending exception. */
static const bigip_observation *observed_arg(napi_env env, const bigip_view *view, napi_value path) {
    const bigip_observation *found = NULL;
    uint32_t length = 0;
    if (napi_get_array_length(env, path, &length) == napi_ok) {
        for (uint32_t i = 0; i < length; ++i) {
            napi_value item;
            uint32_t index = 0;
            napi_valuetype type = napi_undefined;
            if (napi_get_element(env, path, i, &item) == napi_ok) napi_typeof(env, item, &type);
            if (type == napi_string && found != NULL) {
                found = block_arg(env, found, item, path, ++i);
                if (found == NULL) break;
                continue;
            }
            if (type != napi_number || napi_get_value_uint32(env, item, &index) != napi_ok) {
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

/* viewCheckObject(view, kind, name) gives the error of an object that the view cannot tell about. */
static napi_value view_check_object(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    arena texts = {0};
    const char *kind = text_arg(env, args[1], &texts);
    bool ok = kind != NULL;
    const char *name = ok ? optional_text(env, args[2], &texts, &ok) : NULL;
    if (!ok) {
        arena_free(&texts);
        return NULL;
    }
    bigip_error *error = NULL;
    const bigip_result result = bigip_view_check_object(view->ptr, kind, name, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, NULL) : failed(env, error);
}

/* Copy Unix components separately so expiry never goes through a JavaScript number. */
static napi_value certificate_timestamp(napi_env env, bigip_certificate_timestamp timestamp) {
    napi_value parts, seconds, nanoseconds;
    napi_create_array_with_length(env, 2, &parts);
    napi_create_bigint_int64(env, timestamp.seconds, &seconds);
    napi_create_uint32(env, timestamp.nanoseconds, &nanoseconds);
    napi_set_element(env, parts, 0, seconds);
    napi_set_element(env, parts, 1, nanoseconds);
    return parts;
}

/* viewCertificateExpiry(view) projects certificate file metadata without I/O. */
static napi_value view_certificate_expiry(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    bigip_certificate_expiry *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_certificate_expiry(view->ptr, &report, &error) != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value object, complete, none, rows;
    napi_create_object(env, &object);
    napi_get_null(env, &none);
    set_text(env, object, "authority", bigip_certificate_expiry_authority(report));
    napi_get_boolean(env, bigip_certificate_expiry_complete(report), &complete);
    napi_set_named_property(env, object, "complete", complete);
    bigip_certificate_timestamp read_at;
    napi_set_named_property(env, object, "readAt", bigip_certificate_expiry_read_at(report, &read_at)
        ? certificate_timestamp(env, read_at) : none);
    bigip_certificate_expiry_refusal_record refusal;
    napi_value refused = none;
    if (bigip_certificate_expiry_refusal(report, &refusal)) {
        napi_create_object(env, &refused);
        set_text(env, refused, "class", refusal.class_name);
        set_text(env, refused, "code", refusal.code);
        set_text(env, refused, "message", refusal.message);
    }
    napi_set_named_property(env, object, "refusal", refused);
    const size_t file_count = bigip_certificate_expiry_count(report);
    napi_create_array_with_length(env, file_count, &rows);
    for (size_t i = 0; i < file_count; ++i) {
        bigip_certificate_expiry_row row;
        if (!bigip_certificate_expiry_at(report, i, &row) || row.key == NULL) {
            bigip_certificate_expiry_free(report);
            napi_throw_error(env, NULL, "Invalid native certificate expiry row");
            return NULL;
        }
        napi_value file, state, reason;
        napi_create_object(env, &file);
        napi_set_named_property(env, file, "key", key_value(env, row.key));
        napi_create_uint32(env, row.state, &state);
        napi_set_named_property(env, file, "state", state);
        napi_create_uint32(env, row.unread_reason, &reason);
        napi_set_named_property(env, file, "reason", reason);
        set_text(env, file, "detail", row.reason_detail);
        napi_set_named_property(env, file, "expires", row.state == BIGIP_CERTIFICATE_EXPIRES
            ? certificate_timestamp(env, row.expires) : none);
        napi_set_element(env, rows, (uint32_t)i, file);
    }
    napi_set_named_property(env, object, "files", rows);
    bigip_certificate_expiry_free(report);
    return pair(env, NULL, object);
}

static napi_value view_certificate_findings(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    bigip_certificate_findings *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_certificate_findings(view->ptr, &report, &error) != BIGIP_SUCCEEDED) return failed(env, error);

    const size_t row_count = bigip_certificate_findings_count(report);
    napi_value certificates;
    napi_create_array_with_length(env, row_count, &certificates);
    for (size_t i = 0; i < row_count; ++i) {
        bigip_certificate_finding row;
        if (!bigip_certificate_findings_at(report, i, &row)) goto invalid_row;

        napi_value certificate, position, key, bits;
        napi_create_object(env, &certificate);
        set_text(env, certificate, "path", row.path);
        napi_create_double(env, (double)row.position, &position);
        napi_set_named_property(env, certificate, "position", position);
        set_text(env, certificate, "subject", row.subject);
        set_text(env, certificate, "issuer", row.issuer);
        napi_set_named_property(env, certificate, "expires", certificate_timestamp(env, row.expires));
        napi_create_object(env, &key);
        set_text(env, key, "algorithm", row.key_algorithm);
        napi_create_uint32(env, row.key_bits, &bits);
        napi_set_named_property(env, key, "bits", bits);
        set_text(env, key, "curve", row.key_curve);
        napi_set_named_property(env, certificate, "key", key);
        napi_set_element(env, certificates, (uint32_t)i, certificate);
    }

    const size_t unread_count = bigip_certificate_findings_unread_count(report);
    napi_value unread;
    napi_create_array_with_length(env, unread_count, &unread);
    for (size_t i = 0; i < unread_count; ++i) {
        bigip_certificate_unread row;
        if (!bigip_certificate_findings_unread_at(report, i, &row)) goto invalid_row;

        napi_value file;
        napi_create_object(env, &file);
        set_text(env, file, "path", row.path);
        set_text(env, file, "reason", row.reason);
        napi_set_element(env, unread, (uint32_t)i, file);
    }

    napi_value result;
    napi_create_object(env, &result);
    napi_set_named_property(env, result, "certificates", certificates);
    napi_set_named_property(env, result, "unread", unread);
    bigip_certificate_findings_free(report);
    return pair(env, NULL, result);

invalid_row:
    bigip_certificate_findings_free(report);
    napi_throw_error(env, NULL, "Invalid native certificate finding");
    return NULL;
}

static napi_value view_ssl_profile_findings(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    bigip_ssl_profile_findings *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_ssl_profile_findings(view->ptr, &report, &error) != BIGIP_SUCCEEDED) return failed(env, error);

    const size_t row_count = bigip_ssl_profile_findings_count(report);
    napi_value profiles;
    napi_create_array_with_length(env, row_count, &profiles);
    for (size_t i = 0; i < row_count; ++i) {
        bigip_ssl_profile_finding row;
        if (!bigip_ssl_profile_findings_at(report, i, &row)) goto invalid_row;

        napi_value profile, groups, ciphers;
        napi_create_object(env, &profile);
        set_text(env, profile, "path", row.path);
        set_text(env, profile, "side", row.side == BIGIP_SSL_SERVERSIDE ? "serverside" : "clientside");
        napi_get_null(env, &ciphers);
        if (row.cipher_kind != BIGIP_SSL_CIPHERS_UNKNOWN) {
            napi_create_object(env, &ciphers);
            set_text(env, ciphers, "kind", row.cipher_kind == BIGIP_SSL_CIPHER_GROUP ? "group" : "suites");
            set_text(env, ciphers, "value", row.ciphers);
        }
        napi_set_named_property(env, profile, "ciphers", ciphers);
        napi_get_null(env, &groups);
        if (row.post_quantum_known) {
            napi_create_array_with_length(env, row.post_quantum_count, &groups);
            for (size_t group = 0; group < row.post_quantum_count; ++group) {
                const char *name = bigip_ssl_profile_findings_group(report, i, group);
                if (name == NULL) goto invalid_row;
                napi_set_element(env, groups, (uint32_t)group, string_or_null(env, name));
            }
        }
        napi_set_named_property(env, profile, "postQuantumGroups", groups);
        napi_set_element(env, profiles, (uint32_t)i, profile);
    }
    bigip_ssl_profile_findings_free(report);
    return pair(env, NULL, profiles);

invalid_row:
    bigip_ssl_profile_findings_free(report);
    napi_throw_error(env, NULL, "Invalid native SSL profile finding");
    return NULL;
}

/* The answer with a view that the module keeps. */
static napi_value kept_view(napi_env env, bigip_view *view) {
    napi_value value = view_value(env, view);
    napi_value kept = wrap(env, H_VIEW, view);
    if (kept == NULL) return NULL;
    napi_set_named_property(env, value, "handle", kept);
    return pair(env, NULL, value);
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
    return kept_view(env, view);
}

/* documentView(engine, document) gives the view of the native objects that a document sets. No I/O. */
static napi_value document_view(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    const char *engine = text_arg(env, args[0], &texts);
    const char *document = engine != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (document == NULL) {
        arena_free(&texts);
        return NULL;
    }
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_document_view(engine, NULL, document, NULL, &view, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? kept_view(env, view) : failed(env, error);
}

/* viewDocumentObject(view, pointer, index) gives the key of an object of a block, or null after the last one. */
static napi_value view_document_object(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *view = handle_of(env, args[0], H_VIEW);
    uint32_t index = 0;
    if (view == NULL || napi_get_value_uint32(env, args[2], &index) != napi_ok) return NULL;
    arena texts = {0};
    const char *pointer = text_arg(env, args[1], &texts);
    if (pointer == NULL) return NULL;
    const bigip_key *key = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_view_document_object(view->ptr, pointer, index, &key, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, key_value(env, key)) : failed(env, error);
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

/* A value of a variable: a boolean, a BigInt, a text or null. */
static napi_value variable_value(napi_env env, const bigip_variable_value *value) {
    napi_value out;
    switch (value->type) {
    case BIGIP_VARIABLE_FLAG: napi_get_boolean(env, value->flag, &out); break;
    case BIGIP_VARIABLE_NUMBER: napi_create_bigint_int64(env, value->number, &out); break;
    case BIGIP_VARIABLE_LARGE_NUMBER: napi_create_bigint_uint64(env, value->large_number, &out); break;
    default: out = string_or_null(env, value->text);
    }
    return out;
}

/* viewVariable(view, path, isDefault) gives {type, value} of a database variable. */
static napi_value view_variable(napi_env env, napi_callback_info info) {
    ARGS(3)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    const bigip_observation *observed = observed_arg(env, view->ptr, args[1]);
    bool is_default = false;
    if (observed == NULL || napi_get_value_bool(env, args[2], &is_default) != napi_ok) return NULL;
    bigip_variable *variable = NULL;
    bigip_error *error = NULL;
    const bigip_result result = (is_default ? bigip_view_variable_default : bigip_view_variable)(
        view->ptr, bigip_observation_key(observed), &variable, &error);
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    const bigip_variable_value *value = bigip_variable_get(variable);
    napi_value object, type;
    napi_create_object(env, &object);
    napi_create_uint32(env, value->type, &type);
    napi_set_named_property(env, object, "type", type);
    napi_set_named_property(env, object, "value", variable_value(env, value));
    bigip_variable_free(variable);
    return pair(env, NULL, object);
}

/* viewVariableRange(view, path) gives {type, min, max, words, text}. A secret variable has a range too. */
static napi_value view_variable_range(napi_env env, napi_callback_info info) {
    ARGS(2)
    handle *view = handle_of(env, args[0], H_VIEW);
    if (view == NULL) return NULL;
    const bigip_observation *observed = observed_arg(env, view->ptr, args[1]);
    if (observed == NULL) return NULL;
    const bigip_key *key = bigip_observation_key(observed);
    bigip_variable *variable = NULL;
    bigip_error *error = NULL;
    if (bigip_view_variable_range(view->ptr, key, &variable, &error) != BIGIP_SUCCEEDED) {
        return failed(env, error);
    }
    const bigip_variable_range *range = bigip_variable_permits(variable);
    napi_value object, type, words;
    napi_create_object(env, &object);
    napi_create_uint32(env, range->type, &type);
    napi_set_named_property(env, object, "type", type);
    napi_set_named_property(env, object, "min", variable_value(env, &range->min));
    napi_set_named_property(env, object, "max", variable_value(env, &range->max));
    napi_create_array_with_length(env, range->word_count, &words);
    for (size_t i = 0; i < range->word_count; ++i) {
        napi_set_element(env, words, (uint32_t)i, string_or_null(env, range->words[i]));
    }
    napi_set_named_property(env, object, "words", words);
    set_text(env, object, "text", range->text);
    bigip_variable_free(variable);
    return pair(env, NULL, object);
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

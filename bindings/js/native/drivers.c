/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The connections and the drivers of an adaptor, from the values of JavaScript. Each function gives false after a
 * failure: with *error set for a refusal of the library, or with a pending exception for a wrong argument.
 */

static bool element(napi_env env, napi_value list, uint32_t index, napi_value *value) {
    if (napi_get_element(env, list, index, value) == napi_ok) return true;
    napi_throw_type_error(env, NULL, "expected a list");
    return false;
}

/* A connection from [kind, ...]: https, ssh, shell (over REST), asm (shell), account, file, bytes, fixture or
 * exchange. */
static bool connection_arg(napi_env env, napi_value spec, bool sync, arena *texts, bigip_connection **connection,
                           bigip_error **error) {
    napi_value kind_value, a = NULL, b = NULL, c = NULL;
    if (!element(env, spec, 0, &kind_value)) return false;
    char *kind = text_arg(env, kind_value, texts);
    if (kind == NULL || !element(env, spec, 1, &a)) return false;
    napi_get_element(env, spec, 2, &b);
    napi_get_element(env, spec, 3, &c);
    bigip_result result = BIGIP_FAILED;
    if (strcmp(kind, "https") == 0 || strcmp(kind, "ssh") == 0) {
        char *authority = text_arg(env, a, texts), *account = authority != NULL ? text_arg(env, b, texts) : NULL;
        if (account == NULL) return false;
        if (kind[0] == 'h') {
            bool verify = true;
            napi_get_value_bool(env, c, &verify);
            bigip_tls_options tls = {.insecure_skip_verify = !verify};
            napi_value ca_file, ca_pem;
            bool ok = element(env, spec, 4, &ca_file) && element(env, spec, 5, &ca_pem);
            if (ok) tls.ca_file = optional_text(env, ca_file, texts, &ok);
            if (ok) tls.ca_pem = optional_text(env, ca_pem, texts, &ok);
            if (!ok) return false;
            result = bigip_connection_https(authority, account, &tls, connection, error);
        } else {
            char *known_hosts = text_arg(env, c, texts);
            if (known_hosts == NULL) return false;
            result = bigip_connection_ssh(authority, account, known_hosts, connection, error);
        }
    } else if (strcmp(kind, "shell") == 0 || strcmp(kind, "asm") == 0 || strcmp(kind, "account") == 0) {
        bigip_connection *inner = NULL;
        if (!connection_arg(env, a, sync, texts, &inner, error)) return false;
        if (kind[0] == 's') {
            result = bigip_connection_shell_over_rest(inner, connection, error);
        } else if (strcmp(kind, "asm") == 0) {
            result = bigip_connection_asm_shell(inner, connection, error);
        } else {
            char *account = text_arg(env, b, texts);
            if (account == NULL) {
                bigip_connection_free(inner);
                return false;
            }
            result = bigip_connection_with_account(inner, account, connection, error);
        }
        bigip_connection_free(inner);
    } else if (strcmp(kind, "file") == 0) {
        char *path = text_arg(env, a, texts);
        if (path == NULL) return false;
        result = bigip_connection_file(path, connection, error);
    } else if (strcmp(kind, "bytes") == 0) {
        char *name = text_arg(env, a, texts);
        void *data = NULL;
        size_t length = 0;
        if (name == NULL) return false;
        if (napi_get_typedarray_info(env, b, NULL, &length, &data, NULL, NULL) != napi_ok) {
            napi_throw_type_error(env, NULL, "the content of a connection is a Uint8Array");
            return false;
        }
        result = bigip_connection_bytes(name, (bigip_bytes){.data = data, .length = length}, connection, error);
    } else if (strcmp(kind, "fixture") == 0) {
        handle *fixture = handle_of(env, a, H_FIXTURE);
        if (fixture == NULL) return false;
        result = bigip_connection_fixture(fixture->ptr, connection, error);
    } else if (strcmp(kind, "exchange") == 0) {
        bool verifies = false;
        napi_get_value_bool(env, b, &verifies);
        callback *target = new_callback(env, a, DRIVER, sync);
        if (target == NULL) return false;
        const bigip_exchange *exchange = bigip_exchange_new(program_send, target, library_release, NULL);
        if (exchange == NULL) {
            library_release(target);
            napi_throw_error(env, NULL, "the library refused the exchange");
            return false;
        }
        bigip_exchange_set_verifies_tls(exchange, verifies);
        result = bigip_connection_exchange(exchange, connection, error);
        bigip_exchange_free(exchange);
    } else {
        napi_throw_type_error(env, NULL, "a connection is https, ssh, shell, asm, file, bytes, fixture or exchange");
        return false;
    }
    return result == BIGIP_SUCCEEDED;
}

/* Gives a driver its option of index 2 (tmui), 3 (asm) or 4 (shell): a connection, or null. */
static bool driver_option(napi_env env, napi_value spec, uint32_t index, bool sync, arena *texts, bigip_driver *driver,
                          bigip_error **error) {
    napi_value value;
    if (!element(env, spec, index, &value)) return false;
    if (is_nullish(env, value)) return true;
    bigip_connection *connection = NULL;
    if (!connection_arg(env, value, sync, texts, &connection, error)) return false;
    bigip_result result = BIGIP_FAILED;
    if (index == 2) {
        bigip_driver *tmui = NULL;
        result = bigip_driver_tmui(connection, &tmui, error);
        if (result == BIGIP_SUCCEEDED) result = bigip_driver_set_tmui(driver, tmui, error);
        bigip_driver_free(tmui);
    } else if (index == 3) {
        result = bigip_driver_set_asm(driver, connection, error);
    } else {
        result = bigip_driver_set_shell(driver, connection, error);
    }
    bigip_connection_free(connection);
    return result == BIGIP_SUCCEEDED;
}

/* The archive driver with the format, the secret, the source and the version of index 5 to 8, each of them or null. */
static bool archive_driver(napi_env env, napi_value spec, const bigip_connection *connection, arena *texts,
                           bigip_driver **driver, bigip_error **error) {
    char *text[4];
    for (uint32_t index = 0; index < 4; ++index) {
        napi_value value;
        bool ok = false;
        if (!element(env, spec, index + 5, &value)) return false;
        text[index] = optional_text(env, value, texts, &ok);
        if (!ok) return false;
    }
    const bigip_secret_token token = {text[1], text[2], text[3]};
    return bigip_driver_archive_with_options(connection, text[0], text[1] == NULL ? NULL : &token, driver, error) ==
           BIGIP_SUCCEEDED;
}

static bool driver_arg(napi_env env, napi_value spec, bool sync, bool compose, arena *texts, bigip_driver **driver,
                       bigip_error **error);

/* A list from ["list", "ordered", children]. The library keeps each child on success. */
static bool list_driver(napi_env env, napi_value rule_value, napi_value child_values, bool sync, arena *texts,
                        bigip_driver **driver, bigip_error **error) {
    char *rule = text_arg(env, rule_value, texts);
    if (rule == NULL) return false;
    uint32_t count;
    if (strcmp(rule, "ordered") != 0 || napi_get_array_length(env, child_values, &count) != napi_ok || count == 0) {
        napi_throw_type_error(env, NULL, "an ordered driver list needs one or more children");
        return false;
    }
    bigip_driver **children = calloc(count, sizeof *children);
    if (children == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return false;
    }
    bool ok = true;
    for (uint32_t i = 0; i < count; ++i) {
        napi_value child;
        if (!element(env, child_values, i, &child) || !driver_arg(env, child, sync, true, texts, &children[i], error)) {
            ok = false;
            break;
        }
    }
    if (ok) {
        ok = bigip_driver_list((const bigip_driver *const *)children, count, BIGIP_LIST_ORDERED, driver, error) ==
             BIGIP_SUCCEEDED;
    }
    for (uint32_t i = 0; i < count; ++i) bigip_driver_free(children[i]);
    free(children);
    return ok;
}

/* A cache from ["cached", child, age in milliseconds, size in bytes]. */
static bool cached_driver(napi_env env, napi_value spec, napi_value child_value, bool sync, arena *texts,
                          bigip_driver **driver, bigip_error **error) {
    napi_value age, size;
    bigip_cache_options options = {0};
    uint64_t bytes;
    if (!element(env, spec, 2, &age) || !element(env, spec, 3, &size) ||
        !count_arg(env, age, &options.max_age_ms, "expected a non-negative cache age") ||
        !count_arg(env, size, &bytes, "expected a non-negative cache size")) {
        return false;
    }
    if ((uint64_t)(size_t)bytes != bytes) {
        napi_throw_range_error(env, NULL, "the cache size exceeds the platform limit");
        return false;
    }
    options.max_bytes = (size_t)bytes;
    bigip_driver *child = NULL;
    if (!driver_arg(env, child_value, sync, true, texts, &child, error)) return false;
    const bool ok = bigip_driver_cached(child, &options, driver, error) == BIGIP_SUCCEEDED;
    bigip_driver_free(child);
    return ok;
}

/* A leaf from [kind, connection, tmui, asm, shell, format, secret, source, version, name], or an adaptor
 * composition. */
static bool driver_arg(napi_env env, napi_value spec, bool sync, bool compose, arena *texts, bigip_driver **driver,
                       bigip_error **error) {
    napi_value kind_value, connection_value;
    if (!element(env, spec, 0, &kind_value) || !element(env, spec, 1, &connection_value)) return false;
    char *kind = text_arg(env, kind_value, texts);
    if (kind == NULL) return false;
    if (compose && strcmp(kind, "list") == 0) {
        napi_value children;
        return element(env, spec, 2, &children) && list_driver(env, connection_value, children, sync, texts, driver, error);
    }
    if (compose && strcmp(kind, "cached") == 0)
        return cached_driver(env, spec, connection_value, sync, texts, driver, error);
    bigip_result (*make)(const bigip_connection *, bigip_driver **, bigip_error **) = NULL;
    if (strcmp(kind, "rest") == 0) make = bigip_driver_rest;
    else if (strcmp(kind, "tmsh") == 0) make = bigip_driver_tmsh;
    else if (strcmp(kind, "tmctl") == 0) make = bigip_driver_tmctl;
    else if (strcmp(kind, "archive") != 0) {
        napi_throw_type_error(env, NULL, "a driver is rest, tmsh, tmctl or archive");
        return false;
    }
    bigip_connection *connection = NULL;
    if (!connection_arg(env, connection_value, sync, texts, &connection, error)) return false;
    const bool done = make == NULL ? archive_driver(env, spec, connection, texts, driver, error)
                                   : make(connection, driver, error) == BIGIP_SUCCEEDED;
    bigip_connection_free(connection);
    if (!done) return false;
    napi_value name_value;
    bool ok = element(env, spec, 9, &name_value);
    char *name = ok ? optional_text(env, name_value, texts, &ok) : NULL;
    if (ok && name != NULL) ok = bigip_driver_set_name(*driver, name, error) == BIGIP_SUCCEEDED;
    for (uint32_t index = 2; ok && index <= 4; ++index) {
        ok = driver_option(env, spec, index, sync, texts, *driver, error);
    }
    if (ok) return true;
    bigip_driver_free(*driver);
    *driver = NULL;
    return false;
}

/* Registers an authority and its driver. */
static bool add_driver(napi_env env, bigip_drivers *drivers, napi_value entry, bool sync, bool compose, arena *texts,
                       bigip_error **error) {
    napi_value authority_value, spec;
    if (!element(env, entry, 0, &authority_value) || !element(env, entry, 1, &spec)) return false;
    char *authority = text_arg(env, authority_value, texts);
    if (authority == NULL) return false;
    bigip_driver *driver = NULL;
    if (!driver_arg(env, spec, sync, compose, texts, &driver, error)) return false;
    const bigip_result result = bigip_drivers_add(drivers, authority, driver, error);
    bigip_driver_free(driver);
    return result == BIGIP_SUCCEEDED;
}

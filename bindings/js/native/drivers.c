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

static bool driver_arg(napi_env env, napi_value spec, bool sync, arena *texts, bigip_driver **driver,
                       bigip_error **error);

/* A driver from ["cached", driver, maxAge, maxBytes]. */
static bool cached_arg(napi_env env, napi_value spec, bool sync, arena *texts, bigip_driver **driver,
                       bigip_error **error) {
    napi_value inner_value, age, size;
    uint64_t bytes;
    bigip_cache_options options = {0};
    if (!element(env, spec, 1, &inner_value) || !element(env, spec, 2, &age) || !element(env, spec, 3, &size) ||
        !count_arg(env, age, &options.max_age_ms, "the age is a whole number of milliseconds from 0") ||
        !count_arg(env, size, &bytes, "the size is a whole number of bytes from 0")) {
        return false;
    }
    options.max_bytes = bytes > SIZE_MAX ? SIZE_MAX : (size_t)bytes;
    bigip_driver *inner = NULL;
    if (!driver_arg(env, inner_value, sync, texts, &inner, error)) return false;
    const bigip_result result = bigip_driver_cached(inner, &options, driver, error);
    bigip_driver_free(inner);
    return result == BIGIP_SUCCEEDED;
}

/* A driver from ["list", drivers]. */
static bool list_arg(napi_env env, napi_value spec, bool sync, arena *texts, bigip_driver **driver,
                     bigip_error **error) {
    napi_value list, entry;
    uint32_t length = 0, count = 0;
    if (!element(env, spec, 1, &list)) return false;
    if (napi_get_array_length(env, list, &length) != napi_ok) {
        napi_throw_type_error(env, NULL, "expected a list of drivers");
        return false;
    }
    bigip_driver **drivers = keep(texts, calloc(length ? length : 1, sizeof *drivers));
    bool ok = drivers != NULL;
    while (ok && count < length) {
        ok = element(env, list, count, &entry) && driver_arg(env, entry, sync, texts, &drivers[count], error);
        if (ok) ++count;
    }
    if (ok) ok = bigip_driver_list((const bigip_driver *const *)drivers, count, driver, error) == BIGIP_SUCCEEDED;
    while (count > 0) bigip_driver_free(drivers[--count]);
    return ok;
}

/* A driver from [kind, connection, tmui, asm, shell, format, secret, source, version, name], or a cache or a list. */
static bool driver_arg(napi_env env, napi_value spec, bool sync, arena *texts, bigip_driver **driver,
                       bigip_error **error) {
    napi_value kind_value, connection_value;
    if (!element(env, spec, 0, &kind_value) || !element(env, spec, 1, &connection_value)) return false;
    char *kind = text_arg(env, kind_value, texts);
    if (kind == NULL) return false;
    if (strcmp(kind, "cached") == 0) return cached_arg(env, spec, sync, texts, driver, error);
    if (strcmp(kind, "list") == 0) return list_arg(env, spec, sync, texts, driver, error);
    bigip_result (*make)(const bigip_connection *, bigip_driver **, bigip_error **) = NULL;
    if (strcmp(kind, "rest") == 0) make = bigip_driver_rest;
    else if (strcmp(kind, "tmsh") == 0) make = bigip_driver_tmsh;
    else if (strcmp(kind, "tmctl") == 0) make = bigip_driver_tmctl;
    else if (strcmp(kind, "archive") != 0) {
        napi_throw_type_error(env, NULL, "a driver is rest, tmsh, tmctl, archive, cached or list");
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
    for (uint32_t index = 2; ok && index <= 4; ++index) ok = driver_option(env, spec, index, sync, texts, *driver, error);
    if (ok) return true;
    bigip_driver_free(*driver);
    *driver = NULL;
    return false;
}

/* Adds [authority, driver] at the end of the drivers of the authority. */
static bool add_driver(napi_env env, bigip_drivers *drivers, napi_value entry, bool sync, arena *texts,
                       bigip_error **error) {
    napi_value authority_value, spec;
    if (!element(env, entry, 0, &authority_value) || !element(env, entry, 1, &spec)) return false;
    char *authority = text_arg(env, authority_value, texts);
    if (authority == NULL) return false;
    bigip_driver *driver = NULL;
    if (!driver_arg(env, spec, sync, texts, &driver, error)) return false;
    const bigip_result result = bigip_drivers_add(drivers, authority, driver, error);
    bigip_driver_free(driver);
    return result == BIGIP_SUCCEEDED;
}

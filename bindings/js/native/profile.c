/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The profiles of an adaptor, from the values of JavaScript.
 */

/* Throws the error of the library for a profile that it refused. */
static void throw_refused(napi_env env, bigip_error *error) {
    napi_value value = error_value(env, error), thrown, message;
    bigip_error_free(error);
    napi_create_string_utf8(env, "the library refused a profile", NAPI_AUTO_LENGTH, &message);
    napi_create_error(env, NULL, message, &thrown);
    napi_set_named_property(env, thrown, "bigip", value);
    napi_throw(env, thrown);
}

/* A profile value from [kind, a, b]: `fixture` (REST of a fixture), `tmsh` (tmsh of a fixture), `driver` (a function
 * and its verifiesTls) or `ordered` (a list of [kind, a, b]). It throws when it gives false. */
static bool profile_arg(napi_env env, napi_value kind_value, napi_value a, napi_value b, bool sync, arena *texts,
                        bigip_profile **profile) {
    bigip_error *error = NULL;
    char *kind = text_arg(env, kind_value, texts);
    if (kind == NULL) return false;
    bigip_result result = BIGIP_FAILED;
    if (strcmp(kind, "fixture") == 0 || strcmp(kind, "tmsh") == 0) {
        handle *fixture = handle_of(env, a, H_FIXTURE);
        if (fixture == NULL) return false;
        result = kind[0] == 'f' ? bigip_profile_fixture(fixture->ptr, profile, &error)
                                : bigip_profile_fixture_tmsh(fixture->ptr, profile, &error);
    } else if (strcmp(kind, "driver") == 0) {
        bool verifies = false;
        napi_get_value_bool(env, b, &verifies);
        callback *target = new_callback(env, a, DRIVER, sync);
        if (target == NULL) return false;
        const bigip_rest_driver *driver = bigip_rest_driver_new(program_send, target, library_release, NULL);
        if (driver == NULL) {
            library_release(target);
            napi_throw_error(env, NULL, "the library refused the driver");
            return false;
        }
        bigip_rest_driver_set_verifies_tls(driver, verifies);
        result = bigip_profile_driver(driver, profile, &error);
        bigip_rest_driver_free(driver);
    } else if (strcmp(kind, "ordered") == 0) {
        uint32_t count = 0;
        if (napi_get_array_length(env, a, &count) != napi_ok) {
            napi_throw_type_error(env, NULL, "an ordered profile is a list of profiles");
            return false;
        }
        bigip_profile **parts = calloc(count > 0 ? count : 1, sizeof *parts);
        if (parts == NULL) {
            napi_throw_error(env, NULL, "out of memory");
            return false;
        }
        bool ok = true;
        for (uint32_t i = 0; ok && i < count; ++i) {
            napi_value part, part_kind, part_a, part_b;
            ok = napi_get_element(env, a, i, &part) == napi_ok &&
                 napi_get_element(env, part, 0, &part_kind) == napi_ok &&
                 napi_get_element(env, part, 1, &part_a) == napi_ok &&
                 napi_get_element(env, part, 2, &part_b) == napi_ok &&
                 profile_arg(env, part_kind, part_a, part_b, sync, texts, &parts[i]);
        }
        if (ok) result = bigip_profile_ordered((const bigip_profile *const *)parts, count, profile, &error);
        for (uint32_t i = 0; i < count; ++i) bigip_profile_free(parts[i]);
        free(parts);
        if (!ok) return false;
    } else {
        napi_throw_type_error(env, NULL, "a profile is a fixture, tmsh of a fixture, a driver or an ordered list");
        return false;
    }
    if (result != BIGIP_SUCCEEDED) {
        throw_refused(env, error);
        return false;
    }
    return true;
}

static bool add_profile(napi_env env, bigip_profiles *profiles, napi_value entry, bool sync, arena *texts) {
    napi_value authority_value, kind_value, a, b;
    bigip_error *error = NULL;
    char *authority, *kind;
    if (napi_get_element(env, entry, 0, &authority_value) != napi_ok ||
        napi_get_element(env, entry, 1, &kind_value) != napi_ok || napi_get_element(env, entry, 2, &a) != napi_ok ||
        napi_get_element(env, entry, 3, &b) != napi_ok || (authority = text_arg(env, authority_value, texts)) == NULL ||
        (kind = text_arg(env, kind_value, texts)) == NULL) {
        return false;
    }
    bigip_result result = BIGIP_FAILED;
    if (strcmp(kind, "archive") == 0) {
        void *data = NULL;
        size_t length = 0;
        char *name = text_arg(env, a, texts);
        if (name == NULL) return false;
        if (napi_get_typedarray_info(env, b, NULL, &length, &data, NULL, NULL) != napi_ok) {
            napi_throw_type_error(env, NULL, "an archive is a Uint8Array");
            return false;
        }
        result = bigip_profiles_add_archive(profiles, authority, name,
                                            (bigip_bytes){.data = data, .length = length}, &error);
    } else {
        bigip_profile *profile = NULL;
        if (!profile_arg(env, kind_value, a, b, sync, texts, &profile)) return false;
        result = bigip_profiles_add(profiles, authority, profile, &error);
        bigip_profile_free(profile);
    }
    if (result != BIGIP_SUCCEEDED) {
        throw_refused(env, error);
        return false;
    }
    return true;
}

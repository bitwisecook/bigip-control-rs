/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The fixture device, for tests.
 */

/* fixturePool(pool, [[name, ratio], ...]) */
static napi_value fixture_pool(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    uint32_t length = 0;
    char *pool = text_arg(env, args[0], &texts);
    bigip_fixture_member *members = NULL;
    if (pool == NULL || napi_get_array_length(env, args[1], &length) != napi_ok ||
        (members = keep(&texts, calloc(length ? length : 1, sizeof *members))) == NULL) {
        arena_free(&texts);
        if (pool != NULL) napi_throw_type_error(env, NULL, "expected the members");
        return NULL;
    }
    for (uint32_t i = 0; i < length; ++i) {
        napi_value entry, name, ratio;
        bigip_data number;
        if (napi_get_element(env, args[1], i, &entry) != napi_ok || napi_get_element(env, entry, 0, &name) != napi_ok ||
            napi_get_element(env, entry, 1, &ratio) != napi_ok ||
            (members[i].name = text_arg(env, name, &texts)) == NULL || !data_arg(env, ratio, &texts, &number, true) ||
            number.type != BIGIP_DATA_INTEGER) {
            arena_free(&texts);
            return NULL;
        }
        members[i].ratio = number.integer;
    }
    bigip_fixture_device *device = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_fixture_device_pool(pool, members, length, &device, &error);
    arena_free(&texts);
    return result == BIGIP_SUCCEEDED ? pair(env, NULL, wrap(env, H_FIXTURE, device)) : failed(env, error);
}

static napi_value fixture_verified(napi_env env, napi_callback_info info) {
    ARGS(1)
    handle *device = handle_of(env, args[0], H_FIXTURE);
    return device != NULL ? wrap(env, H_FIXTURE, bigip_fixture_device_verified(device->ptr)) : NULL;
}

/* fixtureAddMonitor(device, name, interval) */
static napi_value fixture_add_monitor(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    bigip_data interval;
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (name == NULL || !data_arg(env, args[2], &texts, &interval, true)) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_add_monitor(device->ptr, name, interval.integer), &result);
    arena_free(&texts);
    return result;
}

/* fixtureRatio(device, pool, member) gives a bigint, or null. */
static napi_value fixture_ratio(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *pool = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    char *member = pool != NULL ? text_arg(env, args[2], &texts) : NULL;
    if (member == NULL) {
        arena_free(&texts);
        return NULL;
    }
    int64_t ratio = 0;
    if (bigip_fixture_device_ratio(device->ptr, pool, member, &ratio)) napi_create_bigint_int64(env, ratio, &result);
    else napi_get_null(env, &result);
    arena_free(&texts);
    return result;
}

/* fixtureHasPassword(device, monitor) */
static napi_value fixture_has_password(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *monitor = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (monitor == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_has_password(device->ptr, monitor), &result);
    arena_free(&texts);
    return result;
}

/* fixtureAddPortal(device, profile): an access profile with a policy of two items. */
static napi_value fixture_add_portal(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *profile = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (profile == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_add_portal(device->ptr, profile), &result);
    arena_free(&texts);
    return result;
}

/* fixtureServe(device, virtual, profile): adds a virtual server that uses the profile. */
static napi_value fixture_serve(napi_env env, napi_callback_info info) {
    ARGS(3)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    char *profile = name != NULL ? text_arg(env, args[2], &texts) : NULL;
    if (profile == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_get_boolean(env, bigip_fixture_device_serve(device->ptr, name, profile), &result);
    arena_free(&texts);
    return result;
}

/* fixtureVirtualProfiles(device, virtual) gives the number of profiles of a virtual server. */
static napi_value fixture_virtual_profiles(napi_env env, napi_callback_info info) {
    ARGS(2)
    arena texts = {0};
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    char *name = device != NULL ? text_arg(env, args[1], &texts) : NULL;
    if (name == NULL) {
        arena_free(&texts);
        return NULL;
    }
    napi_create_double(env, (double)bigip_fixture_device_virtual_profiles(device->ptr, name), &result);
    arena_free(&texts);
    return result;
}

/* fixtureLocks(device) gives the number of lock and token data groups. */
static napi_value fixture_locks(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    if (device == NULL) return NULL;
    napi_create_double(env, (double)bigip_fixture_device_locks(device->ptr), &result);
    return result;
}

/* fixtureCounts(device) gives [commits, writes]. */
static napi_value fixture_counts(napi_env env, napi_callback_info info) {
    ARGS(1)
    napi_value result, commits, writes;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    if (device == NULL) return NULL;
    napi_create_uint32(env, bigip_fixture_device_commits(device->ptr), &commits);
    napi_create_double(env, (double)bigip_fixture_device_writes(device->ptr), &writes);
    napi_create_array_with_length(env, 2, &result);
    napi_set_element(env, result, 0, commits);
    napi_set_element(env, result, 1, writes);
    return result;
}

/* fixtureAnswer(device, slot): the fixture answers a request that the library gave to a driver. The
 * program can return that reply, or another one in its place. */
static napi_value fixture_answer(napi_env env, napi_callback_info info) {
    ARGS(2)
    napi_value result;
    handle *device = handle_of(env, args[0], H_FIXTURE);
    slot *self = device != NULL ? slot_of(env, args[1]) : NULL;
    if (self == NULL) return NULL;
    bool answered = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->message != NULL && self->answer != NULL) {
        bigip_rest_response_free(self->fixture);
        self->fixture = NULL;
        answered = bigip_fixture_device_exchange(device->ptr, self->message, &self->fixture, NULL) == BIGIP_SUCCEEDED;
    }
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, answered, &result);
    return result;
}

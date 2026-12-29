// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <c/bigip.h>

#include <assert.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>

typedef struct {
    unsigned char value[1024];
    size_t size;
    atomic_uint calls;
    atomic_bool deny;
} fixture;

static bool resolve(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    fixture *store = context;
    atomic_fetch_add(&store->calls, 1);
    assert(strcmp(lookup->location, "archive-passphrase") == 0);
    return !atomic_load(&store->deny) && bigip_secret_answer_set(answer, store->value, store->size);
}

static void add_archive(bigip_drivers *drivers, const char *authority, const char *path,
                        const char *format, const bigip_secret_token *token) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    assert(bigip_connection_file(path, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_archive_with_options(connection, format, token, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
    assert(bigip_drivers_add(drivers, authority, driver, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(driver);
}

static void check_read(bigip_adaptor *adaptor, const char *authority, const char *failure) {
    bigip_device *device = NULL;
    bigip_key *key = NULL;
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    assert(bigip_adaptor_device(adaptor, authority, &device, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_device_key(device, "ltm/pool", "/Common/web_pool", &key, NULL) == BIGIP_SUCCEEDED);
    const bigip_key *keys[] = {key};
    bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_result result = bigip_device_load(device, &options, &view, &error);
    if (failure != NULL) {
        assert(result == BIGIP_FAILED && view == NULL && error != NULL);
        assert(strcmp(bigip_error_code(error), failure) == 0);
    } else {
        assert(result == BIGIP_SUCCEEDED && error == NULL);
        const bigip_observation *pool = bigip_view_get(view, key);
        assert(pool != NULL && bigip_observation_presence(pool) == 1);
    }
    bigip_error_free(error);
    bigip_view_free(view);
    bigip_key_free(key);
    bigip_device_free(device);
}

int main(int argc, char **argv) {
    assert(argc == 4);
    fixture store = {0};
    FILE *value = fopen(argv[3], "rb");
    assert(value != NULL);
    store.size = fread(store.value, 1, sizeof(store.value), value);
    assert(store.size > 0 && store.size < sizeof(store.value) && feof(value) && !ferror(value));
    assert(fclose(value) == 0);

    const bigip_secret_token token = {.secret = "archive-passphrase"};
    const bigip_secret_resolver *resolver = bigip_secret_resolver_new(resolve, &store, NULL, NULL);
    assert(resolver != NULL);
    bigip_providers *providers = bigip_providers_in_memory();
    assert(bigip_providers_set_secrets(providers, resolver));
    bigip_secret_resolver_free(resolver);
    bigip_drivers *drivers = bigip_drivers_new();
    add_archive(drivers, "plain", argv[1], "ucs", &token);
    add_archive(drivers, "encrypted", argv[2], "ucs", &token);
    add_archive(drivers, "later", argv[2], "ucs", &token);
    add_archive(drivers, "wrong", argv[2], "qkview", &token);

    bigip_adaptor *adaptor = NULL;
    assert(bigip_adaptor_open(drivers, providers, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    bigip_providers_free(providers);
    bigip_drivers_free(drivers);
    check_read(adaptor, "plain", NULL);
    check_read(adaptor, "wrong", "bigip.archive.format");
    assert(atomic_load(&store.calls) == 0);
    check_read(adaptor, "encrypted", NULL);
    check_read(adaptor, "encrypted", NULL);
    assert(atomic_load(&store.calls) == 1);
    atomic_store(&store.deny, true);
    check_read(adaptor, "later", "bigip.archive.decrypt");
    assert(atomic_load(&store.calls) == 2);
    bigip_adaptor_free(adaptor);
    memset(store.value, 0, sizeof(store.value));
    return 0;
}

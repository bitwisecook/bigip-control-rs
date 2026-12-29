// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and lists of drivers in C: what a kept answer can serve, and what always reads the device.

#include "../../bigip.h"

#undef NDEBUG
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

static const char POOL[] = "/P/checkout";
static const char WEB1[] = "/P/web1:8443";
static const uint64_t HOUR = 3600 * 1000;

typedef struct {
    bigip_fixture_device *lab;
    int requests;
    bool drop_switch; /* The device does the next switch, and its reply is lost. */
} exchange;

static bool answer_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    exchange *state = context;
    ++state->requests;
    const bool replied = bigip_fixture_device_answer(state->lab, request, answer);
    if (state->drop_switch && strcmp(request->method, "PATCH") == 0 &&
        strncmp(request->target, "/mgmt/tm/transaction/", strlen("/mgmt/tm/transaction/")) == 0) {
        state->drop_switch = false;
        return false;
    }
    return replied;
}

static bigip_fixture_device *fixture(void) {
    const bigip_fixture_member members[] = {{WEB1, 2}};
    bigip_fixture_device *lab = NULL;
    assert(bigip_fixture_device_pool(POOL, members, 1, &lab, NULL) == BIGIP_SUCCEEDED);
    return lab;
}

static void expect_code(bigip_error *error, const char *code) {
    assert(error != NULL);
    if (strcmp(bigip_error_code(error), code) != 0) {
        fprintf(stderr, "expected %s, got %s: %s\n", code, bigip_error_code(error), bigip_error_message(error));
        assert(0);
    }
    bigip_error_free(error);
}

static bigip_driver *rest_over(exchange *state) {
    const bigip_exchange *carry = bigip_exchange_new(answer_request, state, NULL, NULL);
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    assert(bigip_connection_exchange(carry, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_rest(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
    bigip_exchange_free(carry);
    return driver;
}

static bigip_driver *tmsh_over(const bigip_fixture_device *lab) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    assert(bigip_connection_fixture(lab, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_tmsh(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
    return driver;
}

/* A cache of an hour in front of a driver, which it takes. */
static bigip_driver *cached(bigip_driver *driver) {
    const bigip_cache_options options = {.max_age_ms = HOUR, .max_bytes = 1 << 20};
    bigip_driver *cache = NULL;
    assert(bigip_driver_cached(driver, &options, &cache, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(driver);
    return cache;
}

/* A list of two drivers, which it takes. */
static bigip_driver *list_of(bigip_driver *first, bigip_driver *second) {
    const bigip_driver *const both[] = {first, second};
    bigip_driver *list = NULL;
    assert(bigip_driver_list(both, 2, BIGIP_LIST_ORDERED, &list, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(first);
    bigip_driver_free(second);
    return list;
}

/* Opens an adaptor with one driver, which it takes. */
static bigip_result open_with(bigip_driver *driver, bigip_adaptor **adaptor, bigip_error **error) {
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "east-a", driver, NULL) == BIGIP_SUCCEEDED);
    const bigip_result result = bigip_adaptor_open(drivers, NULL, NULL, adaptor, error);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    return result;
}

typedef struct {
    bigip_adaptor *adaptor;
    bigip_device *device;
    bigip_key *pool;
} site;

static site open_site(bigip_driver *driver) {
    site opened = {0};
    assert(open_with(driver, &opened.adaptor, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_device(opened.adaptor, "east-a", &opened.device, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_device_key(opened.device, "ltm/pool", POOL, &opened.pool, NULL) == BIGIP_SUCCEEDED);
    return opened;
}

static void close_site(site *opened) {
    bigip_key_free(opened->pool);
    bigip_device_free(opened->device);
    bigip_adaptor_free(opened->adaptor);
}

static int64_t ratio_in(const site *opened, const bigip_view *view) {
    const bigip_observation *pool = bigip_view_get(view, opened->pool);
    assert(pool != NULL && bigip_observation_part_count(pool) == 1);
    const bigip_field *ratio = bigip_observation_field(bigip_observation_part_at(pool, 0), "ratio");
    assert(ratio != NULL && ratio->value.type == BIGIP_DATA_INTEGER);
    return ratio->value.integer;
}

static bigip_view *load(const site *opened, uint64_t max_age_ms) {
    const bigip_key *keys[] = {opened->pool};
    const bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_view *view = NULL;
    assert(bigip_device_load_kept(opened->device, &options, max_age_ms, &view, NULL) == BIGIP_SUCCEEDED);
    return view;
}

static int64_t loaded_ratio(const site *opened, uint64_t max_age_ms) {
    bigip_view *view = load(opened, max_age_ms);
    const int64_t ratio = ratio_in(opened, view);
    bigip_view_free(view);
    return ratio;
}

static bigip_transaction *change_of(const site *opened, int64_t value) {
    const char *path[] = {"members", WEB1, "ratio"};
    const bigip_data data = {.type = BIGIP_DATA_INTEGER, .integer = value};
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(opened->device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_set(tx, opened->pool, path, 3, &data, NULL) == BIGIP_SUCCEEDED);
    return tx;
}

static bigip_outcome *commit(const site *opened, int64_t value) {
    bigip_transaction *tx = change_of(opened, value);
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome));
    bigip_transaction_free(tx);
    return outcome;
}

/* A change by another program, which the caches of this one do not see. */
static void change_elsewhere(const bigip_fixture_device *lab, int64_t value) {
    site other = open_site(tmsh_over(lab));
    bigip_outcome_free(commit(&other, value));
    close_site(&other);
}

static bigip_cache_status only_cache(const site *opened) {
    bigip_caches *caches = NULL;
    assert(bigip_device_caches(opened->device, &caches, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_caches_count(caches) == 1 && bigip_caches_at(caches, 1) == NULL);
    const bigip_cache_status status = *bigip_caches_at(caches, 0);
    bigip_caches_free(caches);
    return status;
}

static void a_kept_answer_serves_a_load(void) {
    exchange state = {.lab = fixture()};
    site opened = open_site(cached(rest_over(&state)));
    bigip_view *first = load(&opened, HOUR);
    int64_t first_time = 0, second_time = 0;
    assert(bigip_view_read_at(first, &first_time) && first_time > 0);
    const int requests = state.requests;
    struct timespec answered;
    assert(timespec_get(&answered, TIME_UTC) == TIME_UTC);
    const int64_t answered_ms = (int64_t)answered.tv_sec * 1000 + answered.tv_nsec / 1000000;
    change_elsewhere(state.lab, 5);

    bigip_view *second = load(&opened, HOUR);
    assert(state.requests == requests && ratio_in(&opened, second) == 2);
    assert(bigip_view_read_at(second, &second_time));
    assert(second_time >= first_time && second_time <= answered_ms);
    bigip_cache_status status = only_cache(&opened);
    assert(status.entries > 0 && status.bytes > 0 && status.hits > 0 && status.misses > 0 && status.writes == 0);

    // With no age the device answers, and the cache keeps the new answer.
    assert(loaded_ratio(&opened, 0) == 5 && state.requests > requests);
    assert(loaded_ratio(&opened, HOUR) == 5);

    change_elsewhere(state.lab, 6);
    assert(loaded_ratio(&opened, HOUR) == 5);
    assert(bigip_device_clear_caches(opened.device, NULL) == BIGIP_SUCCEEDED);
    assert(only_cache(&opened).entries == 0);
    assert(loaded_ratio(&opened, HOUR) == 6);

    bigip_view_free(first);
    bigip_view_free(second);
    close_site(&opened);
    bigip_fixture_device_free(state.lab);
}

/* The ratio that an estate load gives. */
static int64_t estate_ratio(const site *opened, const bigip_estate *estate, const uint64_t *max_age_ms) {
    const bigip_key *keys[] = {opened->pool};
    const bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_estate_views *views = NULL;
    assert((max_age_ms ? bigip_estate_load_kept(estate, &options, *max_age_ms, &views, NULL)
                       : bigip_estate_load(estate, &options, &views, NULL)) == BIGIP_SUCCEEDED);
    assert(bigip_estate_views_count(views) == 1);
    bigip_view *view = bigip_estate_views_take(views, 0);
    const int64_t ratio = ratio_in(opened, view);
    bigip_view_free(view);
    bigip_estate_views_free(views);
    return ratio;
}

static void a_load_without_an_age_is_fresh(void) {
    exchange state = {.lab = fixture()};
    site opened = open_site(cached(rest_over(&state)));
    bigip_estate *estate = NULL;
    assert(bigip_estate_open(opened.adaptor, NULL, 0, &estate, NULL) == BIGIP_SUCCEEDED);
    assert(estate_ratio(&opened, estate, &HOUR) == 2);
    change_elsewhere(state.lab, 5);
    assert(estate_ratio(&opened, estate, &HOUR) == 2);
    assert(estate_ratio(&opened, estate, NULL) == 5);

    change_elsewhere(state.lab, 6);
    assert(loaded_ratio(&opened, HOUR) == 5);
    const bigip_key *keys[] = {opened.pool};
    const bigip_load_options options = {.keys = keys, .key_count = 1};
    bigip_view *view = NULL;
    assert(bigip_device_load(opened.device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    assert(ratio_in(&opened, view) == 6);
    bigip_view_free(view);
    bigip_estate_free(estate);
    close_site(&opened);
    bigip_fixture_device_free(state.lab);
}

static void names_come_from_the_cache(void) {
    exchange state = {.lab = fixture()};
    site opened = open_site(cached(rest_over(&state)));
    int requests = 0;
    for (int i = 0; i < 2; ++i) {
        bigip_keys *keys = NULL;
        assert(bigip_device_names_kept(opened.device, "ltm/pool", HOUR, NULL, &keys, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_keys_count(keys) == 1 && bigip_keys_at(keys, 1) == NULL);
        assert(strcmp(bigip_key_name(bigip_keys_at(keys, 0)), POOL) == 0);
        bigip_keys_free(keys);
        if (i == 0) requests = state.requests;
    }
    assert(requests > 0 && state.requests == requests);
    bigip_keys *keys = NULL, *none = NULL;
    assert(bigip_device_names(opened.device, "ltm/pool", NULL, &keys, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_keys_count(keys) == 1 && state.requests > requests);
    bigip_keys_free(keys);
    assert(bigip_device_names(opened.device, "ltm/no-such-kind", NULL, &none, NULL) == BIGIP_FAILED && none == NULL);
    close_site(&opened);
    bigip_fixture_device_free(state.lab);
}

static void a_write_never_uses_a_kept_answer(void) {
    exchange state = {.lab = fixture()};
    site opened = open_site(cached(rest_over(&state)));
    bigip_view *kept = load(&opened, HOUR);
    change_elsewhere(state.lab, 5);
    assert(loaded_ratio(&opened, HOUR) == 2);

    // The value before the change is that of the device, and not the kept one.
    bigip_transaction *tx = change_of(&opened, 7);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_change_at(preview, 0)->before.integer == 5);
    bigip_preview_free(preview);
    bigip_transaction_free(tx);

    // An adoption finds that the device changed after the kept view.
    const bigip_key *keys[] = {opened.pool};
    const bigip_adoption adoption = {.owner = "shop", .actor = "ops", .approval = "CHG-1", .expected = kept};
    bigip_claims *claims = NULL;
    bigip_error *error = NULL;
    assert(bigip_device_adopt(opened.device, keys, 1, &adoption, &claims, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.adopt.changed");

    // The write empties the cache, and its readback comes from the device.
    bigip_outcome *outcome = commit(&opened, 7);
    assert(only_cache(&opened).writes == 0);
    assert(loaded_ratio(&opened, HOUR) == 7);

    // A revert finds a later change by another program, although the cache does not have it.
    change_elsewhere(state.lab, 9);
    assert(loaded_ratio(&opened, HOUR) == 7);
    bigip_outcome *reverted = NULL;
    assert(bigip_outcome_revert(outcome, NULL, &reverted, &error) == BIGIP_FAILED);
    assert(strcmp(bigip_error_class(error), "stale") == 0 || strcmp(bigip_error_class(error), "conflict") == 0);
    bigip_error_free(error);
    assert(loaded_ratio(&opened, 0) == 9);

    bigip_outcome_free(outcome);
    bigip_view_free(kept);
    close_site(&opened);
    bigip_fixture_device_free(state.lab);
}

static void a_recovery_reads_from_the_device(void) {
    exchange state = {.lab = fixture()};
    site opened = open_site(cached(rest_over(&state)));
    assert(loaded_ratio(&opened, HOUR) == 2);
    bigip_transaction *tx = change_of(&opened, 4);
    state.drop_switch = true;
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_FAILED && !state.drop_switch);

    bigip_run_statuses *statuses = NULL;
    assert(bigip_adaptor_recover(opened.adaptor, NULL, &statuses, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_run_statuses_count(statuses) == 1);
    assert(strcmp(bigip_run_status_state(bigip_run_statuses_at(statuses, 0)), "committed") == 0);
    assert(only_cache(&opened).writes == 0 && loaded_ratio(&opened, HOUR) == 4);

    bigip_run_statuses_free(statuses);
    bigip_transaction_free(tx);
    close_site(&opened);
    bigip_fixture_device_free(state.lab);
}

static void caches_and_lists_nest(void) {
    exchange state = {.lab = fixture()};
    site trees[] = {
        open_site(cached(list_of(rest_over(&state), tmsh_over(state.lab)))),
        open_site(list_of(cached(rest_over(&state)), tmsh_over(state.lab))),
        open_site(cached(list_of(cached(rest_over(&state)), cached(tmsh_over(state.lab))))),
    };
    const size_t caches_of[] = {1, 1, 3};
    for (size_t i = 0; i < sizeof trees / sizeof *trees; ++i) {
        bigip_caches *caches = NULL;
        assert(bigip_device_caches(trees[i].device, &caches, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_caches_count(caches) == caches_of[i]);
        bigip_caches_free(caches);
        const int64_t value = 10 + (int64_t)i;
        loaded_ratio(&trees[i], HOUR);
        bigip_outcome_free(commit(&trees[i], value));
        assert(loaded_ratio(&trees[i], HOUR) == value);
        close_site(&trees[i]);
    }
    bigip_fixture_device_free(state.lab);
}

static void a_name_belongs_to_a_real_driver(void) {
    exchange state = {.lab = fixture()};
    bigip_driver *rest = rest_over(&state);
    assert(bigip_driver_set_name(rest, "main", NULL) == BIGIP_SUCCEEDED);
    site opened = open_site(cached(rest));
    bigip_view *view = load(&opened, HOUR);
    assert(strcmp(bigip_observation_source(bigip_view_get(view, opened.pool)), "main") == 0);
    bigip_view_free(view);
    close_site(&opened);

    bigip_adaptor *adaptor = NULL;
    bigip_error *error = NULL;
    bigip_driver *cache = cached(rest_over(&state));
    assert(bigip_driver_set_name(cache, "main", &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    bigip_driver_free(cache);
    assert(open_with(list_of(rest_over(&state), rest_over(&state)), &adaptor, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.adaptor.drivers");
    bigip_fixture_device_free(state.lab);
}

static void a_missing_argument_is_an_error(void) {
    exchange state = {.lab = fixture()};
    bigip_driver *rest = rest_over(&state);
    bigip_error *error = NULL;
    assert(bigip_driver_set_name(NULL, "main", &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    assert(bigip_driver_set_name(rest, NULL, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    bigip_caches *caches = NULL;
    assert(bigip_device_caches(NULL, &caches, &error) == BIGIP_FAILED && caches == NULL);
    expect_code(error, "bigip.c.argument");
    assert(bigip_device_clear_caches(NULL, &error) == BIGIP_FAILED);
    expect_code(error, "bigip.c.argument");
    int64_t time = 0;
    assert(!bigip_view_read_at(NULL, &time));
    assert(bigip_keys_count(NULL) == 0 && bigip_keys_at(NULL, 0) == NULL);
    assert(bigip_caches_count(NULL) == 0 && bigip_caches_at(NULL, 0) == NULL);
    bigip_keys_free(NULL);
    bigip_caches_free(NULL);

    // A driver without a cache has no status, and there is nothing to empty.
    site opened = open_site(rest);
    assert(bigip_device_caches(opened.device, &caches, NULL) == BIGIP_SUCCEEDED && bigip_caches_count(caches) == 0);
    assert(bigip_device_clear_caches(opened.device, NULL) == BIGIP_SUCCEEDED);
    bigip_caches_free(caches);
    close_site(&opened);
    bigip_fixture_device_free(state.lab);
}

int main(void) {
    a_kept_answer_serves_a_load();
    a_load_without_an_age_is_fresh();
    names_come_from_the_cache();
    a_write_never_uses_a_kept_answer();
    a_recovery_reads_from_the_device();
    caches_and_lists_nest();
    a_name_belongs_to_a_real_driver();
    a_missing_argument_is_an_error();
    puts("cache: ok");
    return 0;
}

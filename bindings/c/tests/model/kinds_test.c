// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated headers of the model, over the fixture device. It mirrors
// bindings/python/tests/model/test_kinds.py.

#include "../../bigip.h"
#include "../../bigip/model/catalogue.h"

#undef NDEBUG
#include <assert.h>
#include <stdio.h>
#include <string.h>

static const char POOL[] = "/P/checkout";
static const char WEB1[] = "/P/web1:8443";
static const char WEB2[] = "/P/web2:8443";

typedef struct {
    bigip_fixture_device *fixture;
    bigip_adaptor *adaptor;
    bigip_device *device;
    bigip_key *key;
    bigip_view *view;
} opened;

static opened open_fixture(void) {
    opened o;
    memset(&o, 0, sizeof o);
    const bigip_fixture_member members[] = {{WEB1, 2}, {WEB2, 3}};
    assert(bigip_fixture_device_pool(POOL, members, 2, &o.fixture, NULL) == BIGIP_SUCCEEDED);
    bigip_connection *connection = NULL;
    assert(bigip_connection_fixture(o.fixture, &connection, NULL) == BIGIP_SUCCEEDED);
    bigip_driver *driver = NULL;
    assert(bigip_driver_rest(connection, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "east-a", driver, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(driver);
    assert(bigip_adaptor_open(drivers, NULL, NULL, &o.adaptor, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers_free(drivers);
    assert(bigip_adaptor_device(o.adaptor, "east-a", &o.device, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_device_key(o.device, BIGIP_LTM_POOL_KIND, POOL, &o.key, NULL) == BIGIP_SUCCEEDED);
    return o;
}

static void load(opened *o) {
    const bigip_key *keys[] = {o->key};
    bigip_load_options options;
    memset(&options, 0, sizeof options);
    options.keys = keys;
    options.key_count = 1;
    assert(bigip_device_load(o->device, &options, &o->view, NULL) == BIGIP_SUCCEEDED);
}

static void close_fixture(opened *o) {
    bigip_view_free(o->view);
    bigip_key_free(o->key);
    bigip_device_free(o->device);
    bigip_adaptor_free(o->adaptor);
    bigip_fixture_device_free(o->fixture);
}

static bool failed_with(bigip_error *error, const char *code) {
    const bool same = error != NULL && strcmp(bigip_error_code(error), code) == 0;
    bigip_error_free(error);
    return same;
}

static bigip_ltm_pool pool_of(const opened *o) {
    bigip_ltm_pool pool;
    assert(bigip_ltm_pool_find(o->view, POOL, &pool, NULL) == BIGIP_GOT_VALUE);
    return pool;
}

static void a_struct_reads_typed_fields(void) {
    opened o = open_fixture();
    load(&o);
    const bigip_ltm_pool checkout = pool_of(&o);
    assert(strcmp(bigip_object_name(checkout.object), POOL) == 0);
    bigip_ltm_pool_load_balancing_mode mode = BIGIP_LTM_POOL_LOAD_BALANCING_MODE_UNRECOGNISED;
    assert(bigip_ltm_pool_get_load_balancing_mode(checkout, &mode, NULL) == BIGIP_GOT_VALUE);
    assert(mode == BIGIP_LTM_POOL_LOAD_BALANCING_MODE_ROUND_ROBIN);
    const char *description = "unchanged";
    bigip_error *error = NULL;
    assert(bigip_ltm_pool_get_description(checkout, &description, &error) == BIGIP_GOT_EMPTY && !error);
    assert(strcmp(description, "unchanged") == 0);

    size_t cursor = 0, count = 0;
    const char *names[2] = {NULL, NULL};
    bigip_ltm_pool_member member;
    while (bigip_ltm_pool_next_members(checkout, &cursor, &member, NULL) == BIGIP_GOT_VALUE) {
        assert(count < 2);
        names[count++] = bigip_object_name(member.object);
    }
    assert(count == 2 && strcmp(names[0], WEB1) == 0 && strcmp(names[1], WEB2) == 0);
    int64_t ratio = 0;
    const char *node = NULL;
    assert(bigip_ltm_pool_get_members(checkout, WEB1, &member, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_pool_member_get_ratio(member, &ratio, NULL) == BIGIP_GOT_VALUE && ratio == 2);
    assert(bigip_ltm_pool_member_get_node_name(member, &node, NULL) == BIGIP_GOT_VALUE);
    assert(strcmp(node, "/P/web1") == 0);
    bigip_object parent;
    assert(bigip_object_parent(member.object, &parent) && parent.observation == checkout.object.observation);
    assert(!bigip_object_parent(checkout.object, &parent));
    assert(bigip_ltm_pool_get_members(checkout, "/P/none:80", &member, NULL) == BIGIP_GOT_EMPTY);
    close_fixture(&o);
}

static void a_field_that_the_load_did_not_read_fails_and_is_not_empty(void) {
    opened o = open_fixture();
    load(&o);
    const char *status = NULL;
    bigip_error *error = NULL;
    assert(bigip_ltm_pool_get_traffic_acceleration_status(pool_of(&o), &status, &error) == BIGIP_GOT_FAILED);
    assert(status == NULL && failed_with(error, "bigip.view.not-loaded"));
    bigip_ltm_virtual server;
    size_t cursor = 0;
    assert(bigip_ltm_virtual_next(o.view, &cursor, &server, &error) == BIGIP_GOT_FAILED);
    assert(failed_with(error, "bigip.view.not-loaded"));
    // A loop that goes on after the error stops.
    assert(bigip_ltm_virtual_next(o.view, &cursor, &server, &error) == BIGIP_GOT_EMPTY && !error);
    assert(bigip_ltm_virtual_find(o.view, "/P/web", &server, NULL) == BIGIP_GOT_FAILED);
    close_fixture(&o);
}

static void a_struct_refuses_an_object_or_a_key_of_another_kind(void) {
    opened o = open_fixture();
    load(&o);
    bigip_ltm_virtual virtual_server;
    assert(!bigip_ltm_virtual_of(pool_of(&o).object, &virtual_server));
    bigip_ltm_pool none;
    const bigip_object nothing = {NULL, NULL};
    assert(!bigip_ltm_pool_of(nothing, &none));
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(o.device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    bigip_ltm_virtual_edit edit;
    assert(!bigip_ltm_virtual_edit_of(tx, o.key, &edit));
    bigip_transaction_free(tx);
    close_fixture(&o);
}

static void an_edit_struct_sets_and_clears_through_the_transaction(void) {
    opened o = open_fixture();
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(o.device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    bigip_ltm_pool_edit edit;
    assert(bigip_ltm_pool_edit_of(tx, o.key, &edit));
    assert(bigip_ltm_pool_member_set_ratio(bigip_ltm_pool_edit_members(edit, WEB1), 7, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_ltm_pool_member_clear_ratio(bigip_ltm_pool_edit_members(edit, WEB2), NULL) == BIGIP_SUCCEEDED);
    bigip_error *error = NULL;
    assert(bigip_ltm_pool_set_description(edit, NULL, &error) == BIGIP_FAILED);
    assert(error != NULL && strcmp(bigip_error_class(error), "invalid") == 0);
    bigip_error_free(error);
    assert(bigip_ltm_pool_set_min_up_members_action(edit, BIGIP_LTM_POOL_MIN_UP_MEMBERS_ACTION_UNRECOGNISED, &error) ==
           BIGIP_FAILED);
    assert(failed_with(error, "bigip.view.not-recognised"));
    bigip_outcome *outcome = NULL;
    assert(bigip_transaction_commit(tx, NULL, &outcome, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_outcome_committed(outcome));
    int64_t ratio = 0;
    assert(bigip_fixture_device_ratio(o.fixture, POOL, WEB1, &ratio) && ratio == 7);
    assert(bigip_fixture_device_ratio(o.fixture, POOL, WEB2, &ratio) && ratio == 1);
    bigip_outcome_free(outcome);
    bigip_transaction_free(tx);
    close_fixture(&o);
}

static void an_edit_takes_typed_values(void) {
    // The fixture device writes only members, so this checks the preview.
    opened o = open_fixture();
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(o.device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    bigip_ltm_pool_edit edit;
    assert(bigip_ltm_pool_edit_of(tx, o.key, &edit));
    assert(bigip_ltm_pool_set_description(edit, "checkout", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_ltm_pool_set_min_up_members_action(edit, BIGIP_LTM_POOL_MIN_UP_MEMBERS_ACTION_RESTART_ALL, NULL) ==
           BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_change_count(preview) == 2);
    const bigip_change *change = bigip_preview_change_at(preview, 0);
    assert(change->path_count == 1 && strcmp(change->path[0], "description") == 0);
    bigip_preview_free(preview);
    bigip_transaction_free(tx);
    close_fixture(&o);
}

static void a_word_has_an_enum(void) {
    const bigip_ltm_pool_min_up_members_action action = bigip_ltm_pool_min_up_members_action_from("restart-all");
    assert(action == BIGIP_LTM_POOL_MIN_UP_MEMBERS_ACTION_RESTART_ALL);
    assert(strcmp(bigip_ltm_pool_min_up_members_action_text(action), "restart-all") == 0);
    assert(bigip_ltm_pool_min_up_members_action_from("from-a-later-version") ==
           BIGIP_LTM_POOL_MIN_UP_MEMBERS_ACTION_UNRECOGNISED);
    assert(bigip_ltm_pool_min_up_members_action_text(BIGIP_LTM_POOL_MIN_UP_MEMBERS_ACTION_UNRECOGNISED) == NULL);
}

static void the_kinds_and_the_catalogue_are_there(void) {
    assert(strcmp(BIGIP_LTM_POOL_KIND, "ltm/pool") == 0);
    assert(strcmp(BIGIP_LTM_POOL_ACCESS, "manage") == 0);
    assert(strncmp(BIGIP_MODEL_CATALOGUE, "sha256:", 7) == 0);
}

static void endpoints_are_equal_by_their_parts(void) {
    const struct { const char *one, *other; bool equal; } cases[] = {
        {"/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0", true}, {"[2001:db8:0::1]:443", "2001:db8::1.443", true},
        {"10.0.0.1:443", "10.0.0.1%0:443", false}, {"10.0.0.1:443", "10.0.0.1:80", false},
        {"10.0.0.1:443", "10.0.0.1", false}, {"10.0.0.1:443", "10.0.0.2:443", false},
        {"10.0.0.1:443", "/Common/10.0.0.1:443", false}, {"10.0.0.1:443", "web.example.test:443", false},
    };
    for (size_t i = 0; i < sizeof cases / sizeof *cases; ++i) {
        const bigip_endpoint *one = bigip_endpoint_parse(cases[i].one, NULL);
        const bigip_endpoint *other = bigip_endpoint_parse(cases[i].other, NULL);
        assert(one != NULL && other != NULL);
        assert(bigip_endpoint_equal(one, other) == cases[i].equal);
        assert((bigip_endpoint_hash(one) == bigip_endpoint_hash(other)) == cases[i].equal);
        assert(!bigip_endpoint_equal(one, NULL));
        bigip_endpoint_free(one);
        bigip_endpoint_free(other);
    }
}

int main(void) {
    a_struct_reads_typed_fields();
    a_field_that_the_load_did_not_read_fails_and_is_not_empty();
    a_struct_refuses_an_object_or_a_key_of_another_kind();
    an_edit_struct_sets_and_clears_through_the_transaction();
    an_edit_takes_typed_values();
    a_word_has_an_enum();
    the_kinds_and_the_catalogue_are_there();
    endpoints_are_equal_by_their_parts();
    puts("c model kinds: ok");
    return 0;
}

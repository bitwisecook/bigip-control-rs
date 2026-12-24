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

static void a_struct_reads_typed_fields_of_an_observation(void) {
    opened o = open_fixture();
    load(&o);
    bigip_ltm_pool checkout;
    assert(bigip_ltm_pool_of(bigip_view_get(o.view, o.key), &checkout));
    assert(strcmp(bigip_key_name(bigip_observation_key(checkout.observation)), POOL) == 0);
    const char *mode = NULL;
    assert(bigip_ltm_pool_get_load_balancing_mode(checkout, &mode) == BIGIP_GOT_VALUE);
    assert(strcmp(mode, "round-robin") == 0);
    const char *description = "unchanged";
    assert(bigip_ltm_pool_get_description(checkout, &description) == BIGIP_GOT_EMPTY);
    assert(strcmp(description, "unchanged") == 0);

    size_t cursor = 0;
    const char *names[2] = {NULL, NULL};
    bigip_ltm_pool_members member;
    size_t count = 0;
    while (bigip_ltm_pool_next_members(checkout, &cursor, &names[count], &member)) {
        assert(++count <= 2);
    }
    assert(count == 2 && strcmp(names[0], WEB1) == 0 && strcmp(names[1], WEB2) == 0);
    assert(bigip_ltm_pool_get_members(checkout, WEB1, &member) == BIGIP_GOT_VALUE);
    int64_t ratio = 0;
    assert(bigip_ltm_pool_members_get_ratio(member, &ratio) == BIGIP_GOT_VALUE && ratio == 2);
    const char *node = NULL;
    assert(bigip_ltm_pool_members_get_node(member, &node) == BIGIP_GOT_VALUE);
    assert(strcmp(node, "/P/web1") == 0);
    assert(bigip_ltm_pool_get_members(checkout, WEB2, &member) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_pool_members_get_ratio(member, &ratio) == BIGIP_GOT_VALUE && ratio == 3);
    assert(bigip_ltm_pool_get_members(checkout, "/P/none:80", &member) == BIGIP_GOT_EMPTY);
    close_fixture(&o);
}

static void a_field_that_the_load_did_not_read_is_not_loaded_not_empty(void) {
    opened o = open_fixture();
    load(&o);
    bigip_ltm_pool checkout;
    assert(bigip_ltm_pool_of(bigip_view_get(o.view, o.key), &checkout));
    assert(bigip_observation_field(checkout.observation, "traffic-acceleration-status") == NULL);
    const char *allow = NULL;
    assert(bigip_ltm_pool_get_traffic_acceleration_status(checkout, &allow) == BIGIP_GOT_NOT_LOADED && allow == NULL);
    close_fixture(&o);
}

static void a_struct_refuses_an_observation_or_a_key_of_another_kind(void) {
    opened o = open_fixture();
    load(&o);
    bigip_ltm_virtual virtual_server;
    assert(!bigip_ltm_virtual_of(bigip_view_get(o.view, o.key), &virtual_server));
    bigip_ltm_pool none;
    assert(!bigip_ltm_pool_of(NULL, &none));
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
    assert(bigip_ltm_pool_members_set_ratio(bigip_ltm_pool_edit_members(edit, WEB1), 7, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_ltm_pool_members_clear_ratio(bigip_ltm_pool_edit_members(edit, WEB2), NULL) == BIGIP_SUCCEEDED);
    bigip_error *error = NULL;
    assert(bigip_ltm_pool_set_description(edit, NULL, &error) == BIGIP_FAILED);
    assert(error != NULL && strcmp(bigip_error_class(error), "invalid") == 0);
    bigip_error_free(error);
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

static void an_edit_of_a_pool_field_is_in_the_preview(void) {
    // The fixture device writes only members, so this checks the preview.
    opened o = open_fixture();
    bigip_transaction *tx = NULL;
    assert(bigip_device_transaction(o.device, NULL, &tx, NULL) == BIGIP_SUCCEEDED);
    bigip_ltm_pool_edit edit;
    assert(bigip_ltm_pool_edit_of(tx, o.key, &edit));
    assert(bigip_ltm_pool_set_description(edit, "checkout", NULL) == BIGIP_SUCCEEDED);
    assert(bigip_transaction_load(tx, NULL, NULL) == BIGIP_SUCCEEDED);
    bigip_preview *preview = NULL;
    assert(bigip_transaction_preview(tx, &preview, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_preview_change_count(preview) == 1);
    const bigip_change *change = bigip_preview_change_at(preview, 0);
    assert(change->path_count == 1 && strcmp(change->path[0], "description") == 0);
    bigip_preview_free(preview);
    bigip_transaction_free(tx);
    close_fixture(&o);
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
    a_struct_reads_typed_fields_of_an_observation();
    a_field_that_the_load_did_not_read_is_not_loaded_not_empty();
    a_struct_refuses_an_observation_or_a_key_of_another_kind();
    an_edit_struct_sets_and_clears_through_the_transaction();
    an_edit_of_a_pool_field_is_in_the_preview();
    the_kinds_and_the_catalogue_are_there();
    endpoints_are_equal_by_their_parts();
    puts("c model kinds: ok");
    return 0;
}

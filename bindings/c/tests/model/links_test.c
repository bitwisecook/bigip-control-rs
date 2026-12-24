// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The links between the objects of a view, over fixtures/tls-path/backup.ucs.

#include "archive.h"
#include "c/bigip/model/ltm.h"
#include "c/bigip/model/sys.h"

#include <stdio.h>
#include <time.h>

static bigip_view *load(const bigip_device *device, const char *const *follow, size_t count) {
    static const char *const kinds[] = {BIGIP_LTM_VIRTUAL_KIND};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1, .follow = follow, .follow_count = count};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    return view;
}

static bigip_ltm_virtual server_of(const bigip_view *view, const char *name) {
    bigip_ltm_virtual server;
    assert(bigip_ltm_virtual_find(view, name, &server, NULL) == BIGIP_GOT_VALUE);
    return server;
}

static bigip_ltm_profile_client_ssl profile_of(bigip_ltm_virtual server) {
    bigip_object any;
    bigip_ltm_profile_client_ssl profile;
    size_t cursor = 0;
    assert(bigip_ltm_virtual_next_profiles(server, BIGIP_LTM_PROFILE_CLIENT_SSL_KIND, &cursor, &any, NULL) ==
           BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_client_ssl_of(any, &profile));
    assert(bigip_ltm_virtual_next_profiles(server, BIGIP_LTM_PROFILE_CLIENT_SSL_KIND, &cursor, &any, NULL) ==
           BIGIP_GOT_EMPTY);
    return profile;
}

static void pair_of(bigip_ltm_virtual server, bigip_sys_file_ssl_cert *certificate, bigip_sys_file_ssl_key *key) {
    bigip_ltm_profile_client_ssl_cert_key_chain entry;
    size_t cursor = 0;
    const bigip_ltm_profile_client_ssl profile = profile_of(server);
    assert(bigip_ltm_profile_client_ssl_next_cert_key_chain(profile, &cursor, &entry, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_client_ssl_cert_key_chain_get_cert(entry, certificate, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_client_ssl_cert_key_chain_get_key(entry, key, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_client_ssl_next_cert_key_chain(profile, &cursor, &entry, NULL) == BIGIP_GOT_EMPTY);
}

static void a_virtual_server_leads_to_its_certificate_and_key(const bigip_view *view) {
    static const struct { const char *name, *serial; bool match; } cases[] = {
        {"/Shop/checkout", "4A0FC301", true}, {"/Shop/mismatch", "9B21", false}};
    bigip_sys_file_ssl_cert certificate;
    bigip_sys_file_ssl_key key;
    for (size_t i = 0; i < 2; ++i) {
        pair_of(server_of(view, cases[i].name), &certificate, &key);
        const char *serial = NULL;
        assert(bigip_sys_file_ssl_cert_get_serial_number(certificate, &serial, NULL) == BIGIP_GOT_VALUE);
        assert(strcmp(serial, cases[i].serial) == 0);
        bool matches = !cases[i].match;
        assert(bigip_sys_file_ssl_cert_matches(certificate, key, &matches, NULL) == BIGIP_SUCCEEDED);
        assert(matches == cases[i].match);
        time_t end = 0;
        assert(bigip_sys_file_ssl_cert_get_not_after(certificate, &end, NULL) == BIGIP_GOT_VALUE && end > time(NULL));
    }
    pair_of(server_of(view, "/Shop/locked"), &certificate, &key);
    bigip_error *error = NULL;
    bool matches;
    assert(bigip_sys_file_ssl_cert_matches(certificate, key, &matches, &error) == BIGIP_FAILED);
    assert(failed_with(error, "bigip.view.not-readable"));
}

static void an_object_knows_its_users_and_its_parent(const bigip_view *view) {
    const bigip_ltm_virtual server = server_of(view, "/Shop/checkout");
    bigip_sys_file_ssl_cert certificate;
    bigip_sys_file_ssl_key key;
    pair_of(server, &certificate, &key);
    size_t cursor = 0, count = 0;
    bigip_object user, owner;
    const char *field = NULL;
    bigip_ltm_profile_client_ssl profile;
    while (bigip_object_next_user(certificate.object, &cursor, &user, &field, NULL) == BIGIP_GOT_VALUE) {
        assert(strcmp(field, "cert") == 0 && bigip_object_parent(user, &owner));
        assert(bigip_ltm_profile_client_ssl_of(owner, &profile));
        ++count;
    }
    assert(count > 0 && !bigip_object_parent(server.object, &owner));
}

static void a_missing_object_differs_from_one_that_was_not_loaded(const bigip_view *view) {
    bigip_ltm_virtual server;
    bigip_ltm_pool pool;
    bigip_error *error = NULL;
    size_t cursor = 0, count = 0;
    assert(bigip_ltm_virtual_find(view, "/Shop/nothing", &server, &error) == BIGIP_GOT_EMPTY && !error);
    while (bigip_ltm_virtual_next(view, &cursor, &server, &error) == BIGIP_GOT_VALUE) ++count;
    assert(count == 3 && !error);
    cursor = 0;
    // An archive has every object, so a kind without an object is an empty list.
    assert(bigip_ltm_pool_next(view, &cursor, &pool, &error) == BIGIP_GOT_EMPTY && !error);
}

static void a_field_that_is_not_set_is_empty(const bigip_view *view) {
    const bigip_ltm_virtual server = server_of(view, "/Shop/checkout");
    const char *text = NULL;
    bigip_ltm_pool pool;
    const bigip_endpoint *destination = NULL, *again = NULL;
    assert(bigip_ltm_virtual_get_description(server, &text, NULL) == BIGIP_GOT_EMPTY);
    assert(bigip_ltm_virtual_get_default_pool(server, &pool, NULL) == BIGIP_GOT_EMPTY);
    assert(bigip_ltm_virtual_get_default_pool_name(server, &text, NULL) == BIGIP_GOT_EMPTY && !text);
    assert(bigip_ltm_virtual_get_destination(server, &destination, NULL) == BIGIP_GOT_VALUE);
    assert(destination->port == 443);
    // The view makes a value once.
    assert(bigip_ltm_virtual_get_destination(server, &again, NULL) == BIGIP_GOT_VALUE && again == destination);
}

static void a_link_shows_why_it_leads_nowhere(const bigip_device *device) {
    bigip_view *view = load(device, NULL, 0);
    const bigip_ltm_virtual server = server_of(view, "/Shop/checkout");
    const bigip_links *links = NULL;
    assert(bigip_ltm_virtual_get_profiles(server, &links, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_links_count(links) > 0 && *bigip_links_name_at(links, 0) == '/');
    // Each target has its own error, and the loop can go on.
    size_t cursor = 0, failed = 0, found = 0;
    bigip_object any;
    bigip_error *error = NULL;
    bigip_got got;
    while ((got = bigip_ltm_virtual_next_profiles(server, NULL, &cursor, &any, &error)) != BIGIP_GOT_EMPTY) {
        if (got == BIGIP_GOT_VALUE) {
            ++found;
        } else {
            assert(failed_with(error, "bigip.view.not-loaded"));
            ++failed;
        }
    }
    assert(failed == 1 && found == 1 && bigip_links_count(links) == 2);
    bigip_view_free(view);
}

static void a_network_has_the_text_of_the_device(const bigip_view *view) {
    const bigip_network *one = bigip_view_lend_network(view, "10.1.2.3");
    const bigip_network *same = bigip_view_lend_network(view, "10.1.2.3/32");
    assert(strcmp(one->text, "10.1.2.3") == 0 && strcmp(same->text, "10.1.2.3/32") == 0);
    assert(one->prefix == 32 && same->prefix == 32);
    const bigip_endpoint *inside = bigip_view_lend_address(view, "10.200.0.1");
    assert(bigip_network_contains(bigip_view_lend_network(view, "10.1.2.3%5/8"), inside));
    assert(!bigip_network_contains(bigip_view_lend_network(view, "10.0.0.0/9"), inside));
    assert(!bigip_network_contains(bigip_view_lend_network(view, "::/0"), inside));
    assert(bigip_view_lend_network(view, "any")->prefix == 0 && !bigip_view_lend_network(view, "10.0.0.0/33"));
    const bigip_endpoint *any6 = bigip_view_lend_address(view, "any6");
    assert(any6->family == 6 && strcmp(any6->address, "::") == 0 && !any6->port_spelling);
    assert(!bigip_view_lend_address(view, "ALL") && !bigip_view_lend_address(view, NULL));
}

int main(int argc, char **argv) {
    assert(argc == 2);
    static const char *const follow[] = {"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"};
    bigip_device *device = open_backup(argv[1], "ucs");
    bigip_view *view = load(device, follow, 2);
    a_virtual_server_leads_to_its_certificate_and_key(view);
    an_object_knows_its_users_and_its_parent(view);
    a_missing_object_differs_from_one_that_was_not_loaded(view);
    a_field_that_is_not_set_is_empty(view);
    a_link_shows_why_it_leads_nowhere(device);
    a_network_has_the_text_of_the_device(view);
    bigip_view_free(view);
    bigip_device_free(device);
    puts("c model links: ok");
    return 0;
}

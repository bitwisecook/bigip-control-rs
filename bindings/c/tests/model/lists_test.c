// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold a list, and words that the catalogue does not have. Give it fixtures/lists.scf.

#include "archive.h"
#include "c/bigip/model/ltm.h"
#include "c/bigip/model/sys.h"

#include <stdio.h>

static void a_list_of_texts_has_each_word(const bigip_view *view) {
    static const struct { const char *name; size_t count; } cases[] = {
        {"/Common/two-words", 2}, {"/Common/one-word", 1}, {"/Common/no-word", 0}};
    static const char *const words[] = {"session", "basket"};
    for (size_t i = 0; i < 3; ++i) {
        bigip_ltm_profile_http profile;
        bigip_texts cookies;
        assert(bigip_ltm_profile_http_find(view, cases[i].name, &profile, NULL) == BIGIP_GOT_VALUE);
        assert(bigip_ltm_profile_http_get_encrypt_cookies(profile, &cookies, NULL) == BIGIP_GOT_VALUE);
        assert(cookies.count == cases[i].count && !bigip_texts_at(cookies, cookies.count));
        for (size_t j = 0; j < cookies.count; ++j) assert(strcmp(bigip_texts_at(cookies, j), words[j]) == 0);
    }
}

static void an_open_set_keeps_a_new_word(const bigip_view *view, const bigip_device *device) {
    bigip_ltm_profile_http2 profile;
    bigip_texts modes;
    assert(bigip_ltm_profile_http2_find(view, "/Common/modes", &profile, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_http2_get_activation_modes(profile, &modes, NULL) == BIGIP_GOT_VALUE && modes.count == 2);
    assert(bigip_ltm_profile_http2_activation_modes_from(bigip_texts_at(modes, 0)) ==
           BIGIP_LTM_PROFILE_HTTP2_ACTIVATION_MODES_ALPN);
    assert(bigip_ltm_profile_http2_activation_modes_from(bigip_texts_at(modes, 1)) ==
           BIGIP_LTM_PROFILE_HTTP2_ACTIVATION_MODES_UNRECOGNISED);
    assert(strcmp(bigip_texts_at(modes, 1), "h3") == 0);

    bigip_transaction *tx = NULL;
    bigip_ltm_profile_http2_edit edit;
    const char *const values[] = {
        bigip_ltm_profile_http2_activation_modes_text(BIGIP_LTM_PROFILE_HTTP2_ACTIVATION_MODES_NPN), "h3"};
    assert(bigip_device_transaction(device, "lists-1", &tx, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_ltm_profile_http2_edit_of(tx, bigip_object_ref(profile.object), &edit));
    assert(bigip_ltm_profile_http2_set_activation_modes(edit, values, 2, NULL) == BIGIP_SUCCEEDED);
    bigip_transaction_free(tx);
}

static void a_list_of_integers_or_networks_has_typed_items(const bigip_view *view) {
    bigip_ltm_message_routing_diameter_profile_session session;
    bigip_numbers applications;
    assert(bigip_ltm_message_routing_diameter_profile_session_find(view, "/Common/peer", &session, NULL) ==
           BIGIP_GOT_VALUE);
    assert(bigip_ltm_message_routing_diameter_profile_session_get_array_acct_application_id(
               session, &applications, NULL) == BIGIP_GOT_VALUE);
    assert(applications.count == 2 && !bigip_numbers_at(applications, 1).word);
    assert(bigip_numbers_at(applications, 1).number == 4);

    // The settings of sshd are the only object of their kind, so they have no name.
    bigip_sys_sshd sshd;
    bigip_networks allow;
    assert(bigip_sys_sshd_find(view, NULL, &sshd, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_sys_sshd_get_allow(sshd, &allow, NULL) == BIGIP_GOT_VALUE && allow.count == 3);
    assert(bigip_networks_at(allow, 0)->prefix == 8 && bigip_networks_at(allow, 1)->prefix == 32);
    assert(strcmp(bigip_networks_at(allow, 1)->text, "192.0.2.5") == 0);
    assert(!bigip_networks_at(allow, 2) && strcmp(bigip_texts_at(allow.texts, 2), "ALL") == 0);
}

static void a_monitor_has_the_address_and_the_port_of_its_probes(const bigip_view *view) {
    const bigip_probe_target *target = NULL;
    bigip_ltm_monitor_tcp own;
    assert(bigip_ltm_monitor_tcp_find(view, "/Common/own-port", &own, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_monitor_tcp_get_destination(own, &target, NULL) == BIGIP_GOT_VALUE);
    assert(!target->address && target->has_port && target->port == 8080 && !target->bare);
    bigip_ltm_monitor_https six;
    assert(bigip_ltm_monitor_https_find(view, "/Common/six", &six, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_monitor_https_get_destination(six, &target, NULL) == BIGIP_GOT_VALUE);
    assert(target->address->family == 6 && strcmp(target->address->address, "2001:db8::5") == 0);
    assert(target->port == 443);
    bigip_ltm_monitor_icmp one;
    assert(bigip_ltm_monitor_icmp_find(view, "/Common/one-host", &one, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_monitor_icmp_get_destination(one, &target, NULL) == BIGIP_GOT_VALUE);
    assert(target->bare && !target->has_port && strcmp(target->address->address, "192.0.2.5") == 0);
    assert(!bigip_view_lend_probe_target(view, "*:http") && !bigip_view_lend_probe_target(view, "web"));
}

int main(int argc, char **argv) {
    assert(argc == 2);
    static const char *const kinds[] = {BIGIP_LTM_PROFILE_HTTP_KIND, BIGIP_LTM_PROFILE_HTTP2_KIND,
                                        BIGIP_LTM_MESSAGE_ROUTING_DIAMETER_PROFILE_SESSION_KIND, BIGIP_SYS_SSHD_KIND,
                                        BIGIP_LTM_MONITOR_TCP_KIND, BIGIP_LTM_MONITOR_ICMP_KIND,
                                        BIGIP_LTM_MONITOR_HTTPS_KIND};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 7};
    bigip_device *device = open_backup(argv[1], "scf");
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    a_list_of_texts_has_each_word(view);
    an_open_set_keeps_a_new_word(view, device);
    a_list_of_integers_or_networks_has_typed_items(view);
    a_monitor_has_the_address_and_the_port_of_its_probes(view);
    bigip_view_free(view);
    bigip_device_free(device);
    puts("c model lists: ok");
    return 0;
}

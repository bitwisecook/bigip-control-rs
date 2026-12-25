// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold nested blocks. Give it fixtures/blocks.scf.

#include "archive.h"
#include "c/bigip/model/apm.h"
#include "c/bigip/model/ltm.h"
#include "c/bigip/model/net.h"

#include <stdio.h>

static void one_block_has_typed_fields_and_links(const bigip_view *view) {
    bigip_ltm_profile_http profile;
    bigip_ltm_profile_http_explicit_proxy proxy;
    assert(bigip_ltm_profile_http_find(view, "/Common/plain", &profile, NULL) == BIGIP_GOT_VALUE);
    // The file leaves out the block, so each of its fields is unknown.
    bool enabled = false;
    bigip_error *error = NULL;
    assert(bigip_ltm_profile_http_get_explicit_proxy(profile, &proxy, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_http_explicit_proxy_get_enabled(proxy, &enabled, &error) == BIGIP_GOT_FAILED);
    assert(strcmp(bigip_error_code(error), "bigip.view.not-provided") == 0);
    bigip_error_free(error);
    assert(bigip_ltm_profile_http_find(view, "/Common/proxy", &profile, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_http_get_explicit_proxy(profile, &proxy, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_ltm_profile_http_explicit_proxy_get_enabled(proxy, &enabled, NULL) == BIGIP_GOT_VALUE && enabled);
    bigip_net_tunnels_tunnel tunnel;
    assert(bigip_ltm_profile_http_explicit_proxy_get_tunnel_name(proxy, &tunnel, NULL) == BIGIP_GOT_VALUE);
    assert(strcmp(bigip_object_name(tunnel.object), "/Common/clients") == 0);
}

static void blocks_with_names_are_found_at_each_depth(const bigip_view *view) {
    bigip_net_dns_resolver resolver;
    bigip_net_dns_resolver_forward_zone zone;
    bigip_net_dns_resolver_forward_zone_nameserver server;
    assert(bigip_net_dns_resolver_find(view, "/Common/names", &resolver, NULL) == BIGIP_GOT_VALUE);
    static const char *const names[] = {"example.com", "example.net"};
    static const char *const servers[] = {"192.0.2.53:53", "192.0.2.54:53", "198.51.100.53:53"};
    size_t zones = 0, found = 0;
    for (size_t cursor = 0; bigip_net_dns_resolver_next_forward_zones(resolver, &cursor, &zone, NULL) == BIGIP_GOT_VALUE;) {
        assert(strcmp(bigip_object_name(zone.object), names[zones++]) == 0);
        for (size_t inner = 0;
             bigip_net_dns_resolver_forward_zone_next_nameservers(zone, &inner, &server, NULL) == BIGIP_GOT_VALUE;) {
            assert(strcmp(bigip_object_name(server.object), servers[found++]) == 0);
        }
    }
    assert(zones == 2 && found == 3);
    assert(bigip_net_dns_resolver_get_forward_zones(resolver, "example.net", &zone, NULL) == BIGIP_GOT_VALUE);
    assert(bigip_net_dns_resolver_get_forward_zones(resolver, "example.org", &zone, NULL) == BIGIP_GOT_EMPTY);
}

static void blocks_without_names_keep_their_order(const bigip_view *view) {
    bigip_apm_policy_policy_item start, next;
    bigip_apm_policy_policy_item_rule rule;
    static const char *const names[] = {"/Common/allow", "/Common/deny"};
    size_t rules = 0;
    assert(bigip_apm_policy_policy_item_find(view, "/Common/start", &start, NULL) == BIGIP_GOT_VALUE);
    for (size_t cursor = 0; bigip_apm_policy_policy_item_next_rules(start, &cursor, &rule, NULL) == BIGIP_GOT_VALUE;) {
        assert(bigip_apm_policy_policy_item_rule_get_next_item(rule, &next, NULL) == BIGIP_GOT_VALUE);
        assert(strcmp(bigip_object_name(next.object), names[rules++]) == 0);
    }
    assert(rules == 2);
}

int main(int argc, char **argv) {
    assert(argc == 2);
    static const char *const kinds[] = {BIGIP_LTM_PROFILE_HTTP_KIND, BIGIP_NET_DNS_RESOLVER_KIND,
                                        BIGIP_NET_TUNNELS_TUNNEL_KIND, BIGIP_APM_POLICY_POLICY_ITEM_KIND};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 4};
    bigip_device *device = open_backup(argv[1], "scf");
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    one_block_has_typed_fields_and_links(view);
    blocks_with_names_are_found_at_each_depth(view);
    blocks_without_names_keep_their_order(view);
    bigip_view_free(view);
    bigip_device_free(device);
    puts("c model blocks: ok");
    return 0;
}

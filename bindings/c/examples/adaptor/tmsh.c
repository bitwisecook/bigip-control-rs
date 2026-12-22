// SPDX-License-Identifier: MIT

// Reads a virtual server and each object that it uses with tmsh, over SSH or the REST utility.

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

static const char *field(const bigip_observation *observed, const char *name) {
    const bigip_field *found = bigip_observation_field(observed, name);
    if (!found || found->state != BIGIP_FIELD_KNOWN || !found->value.text) stop(name);
    return found->value.text;
}

static void print_rules(const bigip_device *device, bigip_links rules) {
    for (size_t i = 0; i < rules.count; ++i) {
        const char *const name = rules.items[i].text;
        bigip_view *view = load(device, BIGIP_LTM_RULE_KIND, &name, 1);
        printf("rule %s\n%s\n", name, field(object(device, view, BIGIP_LTM_RULE_KIND, name), "code"));
        bigip_view_free(view);
    }
}

static void print_monitors(const bigip_device *device, const char *expression) {
    static const char *const modes[] = {"", "inherit", "disabled", "all_of", "at_least"};
    char *error = NULL;
    const bigip_monitor_policy *policy = bigip_monitor_policy_parse(expression, &error);
    if (!policy) stop(error ? error : "Cannot parse the monitor");
    printf("monitor policy %s\n", modes[policy->mode]);
    // This program knows that its monitors are TCP monitors. A monitor name does not tell its kind.
    bigip_view *view = policy->monitor_count
        ? load(device, BIGIP_LTM_MONITOR_TCP_KIND, policy->monitors, policy->monitor_count) : NULL;
    for (size_t i = 0; i < policy->monitor_count; ++i) {
        bigip_ltm_monitor_tcp monitor;
        int64_t interval, timeout;
        const char *name = policy->monitors[i];
        if (!bigip_ltm_monitor_tcp_of(object(device, view, BIGIP_LTM_MONITOR_TCP_KIND, name), &monitor) ||
            bigip_ltm_monitor_tcp_get_interval(monitor, &interval) != BIGIP_GOT_VALUE ||
            bigip_ltm_monitor_tcp_get_timeout(monitor, &timeout) != BIGIP_GOT_VALUE) {
            stop("The device did not give the timing of a monitor");
        }
        printf("monitor %s tcp interval %" PRId64 " timeout %" PRId64 "\n", name, interval, timeout);
    }
    bigip_view_free(view);
    bigip_monitor_policy_free(policy);
}

static void print_pool(const bigip_device *device, const char *name) {
    bigip_view *view = load(device, BIGIP_LTM_POOL_KIND, &name, 1);
    bigip_ltm_pool pool;
    if (!bigip_ltm_pool_of(object(device, view, BIGIP_LTM_POOL_KIND, name), &pool)) stop(name);
    printf("pool %s\n", name);
    const char *member_name;
    bigip_ltm_pool_members member;
    for (size_t cursor = 0; bigip_ltm_pool_next_members(pool, &cursor, &member_name, &member);) {
        const char *address = NULL;
        bigip_ltm_pool_members_get_address(member, &address);
        const bigip_endpoint *endpoint = bigip_pool_member_endpoint(member_name, address);
        printf("member %s\n", member_name);
        if (endpoint) printf("member address %s port %u\n", endpoint->address, (unsigned)endpoint->port);
        bigip_endpoint_free(endpoint);
    }
    const char *expression = "default";
    if (bigip_ltm_pool_get_monitor(pool, &expression) == BIGIP_GOT_NOT_LOADED) stop("The monitor is not loaded");
    print_monitors(device, expression);
    bigip_view_free(view);
}

int main(int argc, char **argv) {
    const char *const name = argc > 1 ? argv[1] : "/Common/checkout";
    bigip_device *device = open_device(open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh")));
    bigip_view *view = load(device, BIGIP_LTM_VIRTUAL_KIND, &name, 1);
    bigip_ltm_virtual virtual;
    const char *destination;
    if (!bigip_ltm_virtual_of(object(device, view, BIGIP_LTM_VIRTUAL_KIND, name), &virtual) ||
        bigip_ltm_virtual_get_destination(virtual, &destination) != BIGIP_GOT_VALUE) {
        stop("The virtual server has no destination");
    }
    char *error = NULL;
    const bigip_endpoint *endpoint = bigip_endpoint_parse(destination, &error);
    if (!endpoint) stop(error ? error : "Cannot parse the destination");
    printf("address %s\nfamily %u\n", endpoint->address, (unsigned)endpoint->family);
    if (endpoint->has_route_domain) printf("route domain %" PRIu32 "\n", endpoint->route_domain);
    if (endpoint->port_spelling) printf("port %u\n", (unsigned)endpoint->port);
    bigip_endpoint_free(endpoint);

    bigip_links rules = {NULL, 0};
    if (bigip_ltm_virtual_get_rules(virtual, &rules) == BIGIP_GOT_NOT_LOADED) stop("The iRules are not loaded");
    print_rules(device, rules);
    const char *pool;
    if (bigip_ltm_virtual_get_default_pool(virtual, &pool) == BIGIP_GOT_VALUE) print_pool(device, pool);
    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

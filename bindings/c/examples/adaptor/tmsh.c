// SPDX-License-Identifier: MIT

// Show a virtual server and each object that it uses, read with tmsh.
//
// The program changes nothing. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS
// to use SSH. With BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST.
//
//   ./tmsh /Common/checkout

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

static void print_monitors(const bigip_device *device, bigip_ltm_pool pool) {
    static const char *const modes[] = {"", "inherit", "disabled", "all_of", "at_least"};
    bigip_error *error = NULL;

    // The monitor policy tells how many monitors must succeed. A pool without a monitor has none.
    static const bigip_monitor_policy inherit = {.mode = BIGIP_MONITOR_INHERIT};
    const bigip_monitor_policy *policy = &inherit;
    got(bigip_ltm_pool_get_monitor(pool, &policy, &error), &error);
    printf("monitor policy %s\n", modes[policy->mode]);

    // Load the monitors by their names, and show the timing of each one. The name of a monitor does not
    // tell its kind. This program knows that its monitors are TCP monitors.
    if (policy->monitor_count == 0) return;
    bigip_view *view = load(device, BIGIP_LTM_MONITOR_TCP_KIND, policy->monitors, policy->monitor_count);
    bigip_ltm_monitor_tcp monitor;
    for (size_t i = 0; got(bigip_ltm_monitor_tcp_next(view, &i, &monitor, &error), &error);) {
        int64_t interval, timeout;
        if (!got(bigip_ltm_monitor_tcp_get_interval(monitor, &interval, &error), &error) ||
            !got(bigip_ltm_monitor_tcp_get_timeout(monitor, &timeout, &error), &error)) {
            stop("The device did not give the timing of a monitor");
        }
        printf("monitor %s tcp interval %" PRId64 " timeout %" PRId64 "\n", bigip_object_name(monitor.object),
               interval, timeout);
    }
    bigip_view_free(view);
}

static void print_pool(const bigip_device *device, const char *name) {
    bigip_error *error = NULL;

    // Load the pool with its members.
    bigip_view *view = load(device, BIGIP_LTM_POOL_KIND, &name, 1);
    bigip_ltm_pool pool;
    if (!got(bigip_ltm_pool_find(view, name, &pool, &error), &error)) stop("The device does not have the pool");
    printf("pool %s\n", name);

    // Show each member. The pool has them, so this does not read from the device.
    bigip_ltm_pool_member member;
    for (size_t i = 0; got(bigip_ltm_pool_next_members(pool, &i, &member, &error), &error);) {
        const bigip_endpoint *endpoint;
        printf("member %s\n", bigip_object_name(member.object));
        if (got(bigip_ltm_pool_member_get_endpoint(member, &endpoint, &error), &error)) {
            printf("member address %s port %u\n", endpoint->address, (unsigned)endpoint->port);
        }
    }
    print_monitors(device, pool);
    bigip_view_free(view);
}

static void print_rule(const bigip_device *device, const char *name) {
    bigip_error *error = NULL;

    // Load the iRule, and show its code.
    bigip_view *view = load(device, BIGIP_LTM_RULE_KIND, &name, 1);
    bigip_ltm_rule rule;
    const char *code;
    if (!got(bigip_ltm_rule_find(view, name, &rule, &error), &error) ||
        !got(bigip_ltm_rule_get_definition(rule, &code, &error), &error)) {
        stop("The device did not give the code of an iRule");
    }
    printf("rule %s\n%s\n", name, code);
    bigip_view_free(view);
}

int main(int argc, char **argv) {
    const char *const name = argc > 1 ? argv[1] : "/Common/checkout";
    bigip_error *error = NULL;
    bigip_device *device = open_device(open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh")));

    // Load the virtual server by its name. The driver sends one tmsh command.
    bigip_view *view = load(device, BIGIP_LTM_VIRTUAL_KIND, &name, 1);

    // Show the address that clients connect to.
    bigip_ltm_virtual server;
    const bigip_endpoint *destination;
    if (!got(bigip_ltm_virtual_find(view, name, &server, &error), &error) ||
        !got(bigip_ltm_virtual_get_destination(server, &destination, &error), &error)) {
        stop("The virtual server has no destination");
    }
    printf("address %s\nfamily %u\n", destination->address, (unsigned)destination->family);
    if (destination->has_route_domain) printf("route domain %" PRIu32 "\n", destination->route_domain);
    if (destination->port_spelling) printf("port %u\n", (unsigned)destination->port);

    // Show each iRule. The view has only the virtual server, so each iRule needs a load by its name.
    const bigip_links *rules = NULL;
    got(bigip_ltm_virtual_get_rules(server, &rules, &error), &error);
    for (size_t i = 0; i < bigip_links_count(rules); ++i) print_rule(device, bigip_links_name_at(rules, i));

    // Show the pool. A virtual server can also have no pool.
    const char *pool;
    if (got(bigip_ltm_virtual_get_default_pool_name(server, &pool, &error), &error)) print_pool(device, pool);

    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

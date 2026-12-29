// SPDX-License-Identifier: MIT

// Show the members of a pool with their addresses and ports.
//
// The program reads a device over iControl REST, and it changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD.
//
//   ./pool_members /Common/checkout --with-monitor

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

static void print_member(bigip_ltm_pool_member member) {
    bigip_error *error = NULL;
    const char *name = bigip_object_name(member.object);

    // The address is a value with its parts: the IP address, the route domain and the port.
    const bigip_endpoint *endpoint;
    if (!got(bigip_ltm_pool_member_get_endpoint(member, &endpoint, &error), &error)) {
        printf("%s -\n", name);
        return;
    }
    printf("%s %s ", name, endpoint->address);

    // Show "-" for a route domain or a port that the device does not give.
    if (endpoint->has_route_domain) printf("%" PRIu32, endpoint->route_domain);
    else putchar('-');
    if (endpoint->port_spelling) printf(" %u\n", (unsigned)endpoint->port);
    else puts(" -");
}

static void print_policy(bigip_ltm_pool pool) {
    static const char *const modes[] = {"", "inherit", "disabled", "all_of", "at_least"};
    bigip_error *error = NULL;

    // The monitor policy tells how many monitors must succeed. A pool without a monitor has none.
    static const bigip_monitor_policy inherit = {.mode = BIGIP_MONITOR_INHERIT};
    const bigip_monitor_policy *policy = &inherit;
    got(bigip_ltm_pool_get_monitor(pool, &policy, &error), &error);
    printf("policy %s", modes[policy->mode]);
    if (policy->mode == BIGIP_MONITOR_AT_LEAST) printf(":%zu", policy->minimum);

    // The revision changes when a person or a program changes the configuration of the pool.
    uint64_t revision;
    if (!bigip_observation_revision(pool.object.observation, &revision)) stop("The pool has no revision");
    printf("\nrevision %" PRIu64 "\n", revision);
    for (size_t i = 0; i < policy->monitor_count; ++i) printf("monitor %s\n", policy->monitors[i]);
}

int main(int argc, char **argv) {
    const bool with_monitor = argc == 3 && strcmp(argv[2], "--with-monitor") == 0;
    if (argc != 2 && !with_monitor) stop("usage: pool_members QUALIFIED_POOL [--with-monitor]");
    const char *const name = argv[1];
    bigip_error *error = NULL;

    // Load the pool from the device. One load reads the pool with its members.
    bigip_device *device = open_device(open_rest());
    bigip_view *view = load(device, BIGIP_LTM_POOL_KIND, &name, 1);
    bigip_ltm_pool pool;
    if (!got(bigip_ltm_pool_find(view, name, &pool, &error), &error)) stop("The device does not have the pool");

    // Show each member. If the device did not give the full list, the first call has an error.
    bigip_ltm_pool_member member;
    for (size_t i = 0; got(bigip_ltm_pool_next_members(pool, &i, &member, &error), &error);) print_member(member);
    if (with_monitor) print_policy(pool);

    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

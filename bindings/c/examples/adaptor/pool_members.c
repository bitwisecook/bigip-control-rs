// SPDX-License-Identifier: MIT

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

static void print_member(const char *name, bigip_ltm_pool_members member) {
    const char *address = NULL;
    bigip_ltm_pool_members_get_address(member, &address);
    // Without an address, the name of the member has it.
    const bigip_endpoint *endpoint = bigip_pool_member_endpoint(name, address);
    if (!endpoint) {
        printf("%s -\n", name);
        return;
    }
    printf("%s %s ", name, endpoint->address);
    if (endpoint->has_route_domain) printf("%" PRIu32, endpoint->route_domain);
    else putchar('-');
    if (endpoint->port_spelling) printf(" %u\n", (unsigned)endpoint->port);
    else puts(" -");
    bigip_endpoint_free(endpoint);
}

static void print_policy(bigip_ltm_pool pool, const bigip_observation *observed) {
    static const char *const modes[] = {"", "inherit", "disabled", "all_of", "at_least"};
    const char *expression = "default";
    if (bigip_ltm_pool_get_monitor(pool, &expression) == BIGIP_GOT_NOT_LOADED) stop("The monitor is not loaded");
    char *error = NULL;
    const bigip_monitor_policy *policy = bigip_monitor_policy_parse(expression, &error);
    if (!policy) stop(error ? error : "Cannot parse the monitor");
    printf("policy %s", modes[policy->mode]);
    if (policy->mode == BIGIP_MONITOR_AT_LEAST) printf(":%zu", policy->minimum);
    uint64_t revision;
    if (!bigip_observation_revision(observed, &revision)) stop("The pool has no revision");
    printf("\nrevision %" PRIu64 "\n", revision);
    for (size_t i = 0; i < policy->monitor_count; ++i) printf("monitor %s\n", policy->monitors[i]);
    bigip_monitor_policy_free(policy);
}

int main(int argc, char **argv) {
    const bool with_monitor = argc == 3 && strcmp(argv[2], "--with-monitor") == 0;
    if (argc != 2 && !with_monitor) stop("usage: pool_members QUALIFIED_POOL [--with-monitor]");
    const char *const name = argv[1];
    bigip_device *device = open_device(open_rest());

    // One load reads the pool with its members.
    bigip_view *view = load(device, BIGIP_LTM_POOL_KIND, &name, 1);
    const bigip_observation *observed = object(device, view, BIGIP_LTM_POOL_KIND, name);
    const bigip_field *members = bigip_observation_field(observed, "members");
    if (!members || members->state != BIGIP_FIELD_KNOWN) stop("The member list of the pool is not known");

    bigip_ltm_pool pool;
    if (!bigip_ltm_pool_of(observed, &pool)) stop("The object is not a pool");
    const char *member_name;
    bigip_ltm_pool_members member;
    for (size_t cursor = 0; bigip_ltm_pool_next_members(pool, &cursor, &member_name, &member);) {
        print_member(member_name, member);
    }
    if (with_monitor) print_policy(pool, observed);
    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

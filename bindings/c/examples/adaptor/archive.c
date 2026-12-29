// SPDX-License-Identifier: MIT

// Show a virtual server with its iRules, its pool and its monitors, and some BIG-IP DNS objects.
//
// The program reads an SCF, a UCS or a QKView file. It does not connect to a device.
//
//   ./archive ucs backup.ucs /Tenant/App

#include "../connect.h"
#include "c/bigip/model/gtm.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

// Loads all the objects of one kind, and the objects that the links lead to.
// [c-archive-load]
static bigip_view *load_all(const bigip_device *device, const char *catalogue_kind, const char *const *follow,
                            size_t count) {
    const bigip_load_options options = {.kinds = &catalogue_kind, .kind_count = 1, .follow = follow, .follow_count = count};
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    check(bigip_device_load(device, &options, &view, &error), &error);
    return view;
}
// [c-archive-load]

// Shows the interval and the timeout of a monitor. A monitor has a struct for its type.
static void print_monitor(bigip_object any) {
    bigip_error *error = NULL;
    int64_t interval = 0, timeout = 0;
    bigip_ltm_monitor_http http;
    bigip_ltm_monitor_tcp tcp;
    if (bigip_ltm_monitor_http_of(any, &http)) {
        got(bigip_ltm_monitor_http_get_interval(http, &interval, &error), &error);
        got(bigip_ltm_monitor_http_get_timeout(http, &timeout, &error), &error);
        printf("http %" PRId64 " %" PRId64 "\n", interval, timeout);
    } else if (bigip_ltm_monitor_tcp_of(any, &tcp)) {
        got(bigip_ltm_monitor_tcp_get_interval(tcp, &interval, &error), &error);
        got(bigip_ltm_monitor_tcp_get_timeout(tcp, &timeout, &error), &error);
        printf("tcp %" PRId64 " %" PRId64 "\n", interval, timeout);
    }
}

static void print_pool(bigip_ltm_pool pool) {
    static const char *const modes[] = {"", "inherit", "disabled", "all_of", "at_least"};
    bigip_error *error = NULL;

    // Show each member of the pool with its node.
    bigip_ltm_pool_member member;
    for (size_t i = 0; got(bigip_ltm_pool_next_members(pool, &i, &member, &error), &error);) {
        const char *node = "-";
        got(bigip_ltm_pool_member_get_node_name(member, &node, &error), &error);
        printf("%s %s\n", bigip_object_name(member.object), node);
    }

    // Show the rule for the monitors, and follow the link to each monitor.
    const bigip_monitor_policy *policy;
    if (!got(bigip_ltm_pool_get_monitor(pool, &policy, &error), &error)) return;
    puts(modes[policy->mode]);
    bigip_object monitor;
    for (size_t i = 0; got(bigip_ltm_pool_next_monitor(pool, &i, &monitor, &error), &error);) print_monitor(monitor);
}

static void print_virtual(const bigip_view *view, const char *folder) {
    char name[512];
    bigip_error *error = NULL;
    bigip_ltm_virtual server;
    snprintf(name, sizeof name, "%s/checkout", folder);
    if (!got(bigip_ltm_virtual_find(view, name, &server, &error), &error)) stop("The archive has no virtual server");

    // Show the destination as the device writes it. bigip_ltm_virtual_get_destination() gives its parts.
    const bigip_field *destination = bigip_observation_field(server.object.observation, "destination");
    if (!destination || !destination->value.text) stop("The virtual server has no destination");
    puts(destination->value.text);

    // Follow the link to the default pool.
    bigip_ltm_pool pool;
    if (!got(bigip_ltm_virtual_get_default_pool(server, &pool, &error), &error)) stop("There is no pool");
    puts(bigip_object_name(pool.object));

    // Show each iRule with its code. The order is the order in which the device runs them.
    bigip_ltm_rule rule;
    for (size_t i = 0; got(bigip_ltm_virtual_next_rules(server, &i, &rule, &error), &error);) {
        const char *code = "";
        got(bigip_ltm_rule_get_definition(rule, &code, &error), &error);
        printf("%s\n%s\n", bigip_object_name(rule.object), code);
    }
    print_pool(pool);
}

static void print_dns(const bigip_device *device, const char *folder) {
    char path[512];
    const char *const name = path;
    bigip_error *error = NULL;

    // Show a wide IP, with its load balancing mode and the names of its pools.
    snprintf(path, sizeof path, "%s/checkout.example.test", folder);
    bigip_view *view = load(device, BIGIP_GTM_WIDEIP_A_KIND, &name, 1);
    bigip_gtm_wideip_a wide_ip;
    if (!got(bigip_gtm_wideip_a_find(view, name, &wide_ip, &error), &error)) stop("The archive has no wide IP");
    bigip_gtm_wideip_a_pool_lb_mode mode = BIGIP_GTM_WIDEIP_A_POOL_LB_MODE_UNRECOGNISED;
    got(bigip_gtm_wideip_a_get_pool_lb_mode(wide_ip, &mode, &error), &error);
    printf("%s %s", BIGIP_GTM_WIDEIP_A_KIND, bigip_gtm_wideip_a_pool_lb_mode_text(mode));
    bigip_gtm_wideip_a_pool entry;
    for (size_t i = 0; got(bigip_gtm_wideip_a_next_pools(wide_ip, &i, &entry, &error), &error);) {
        printf(" %s", bigip_object_name(entry.object));
    }
    putchar('\n');
    bigip_view_free(view);

    // Show each DNS pool, with its load balancing mode and the names of its members.
    view = load_all(device, BIGIP_GTM_POOL_A_KIND, NULL, 0);
    bigip_gtm_pool_a pool;
    for (size_t i = 0; got(bigip_gtm_pool_a_next(view, &i, &pool, &error), &error);) {
        bigip_gtm_pool_a_load_balancing_mode method = BIGIP_GTM_POOL_A_LOAD_BALANCING_MODE_UNRECOGNISED;
        got(bigip_gtm_pool_a_get_load_balancing_mode(pool, &method, &error), &error);
        printf("%s %s", BIGIP_GTM_POOL_A_KIND, bigip_gtm_pool_a_load_balancing_mode_text(method));
        bigip_gtm_pool_a_member member;
        for (size_t j = 0; got(bigip_gtm_pool_a_next_members(pool, &j, &member, &error), &error);) {
            printf(" %s", bigip_object_name(member.object));
        }
        putchar('\n');
    }
    bigip_view_free(view);
}

static void print_omitted(const bigip_view *view, const char *folder) {
    char name[512];
    bigip_error *error = NULL;
    bigip_ltm_virtual server;
    snprintf(name, sizeof name, "%s/without-rules", folder);
    if (!got(bigip_ltm_virtual_find(view, name, &server, &error), &error)) stop("The archive has no virtual server");

    // A QKView can leave data out. The field is then unread, and the getter gives an error.
    // An empty list of iRules is different: it shows that the virtual server has none.
    const bigip_links *rules;
    if (bigip_ltm_virtual_get_rules(server, &rules, &error) == BIGIP_GOT_FAILED) {
        puts("rules are unread");
        bigip_error_free(error);
    } else {
        puts("no rules");
    }
}

int main(int argc, char **argv) {
    if (argc != 3 && argc != 4) stop("usage: archive scf|ucs|qkview PATH [FOLDER]");
    const char *folder = argc == 4 ? argv[3] : "/Tenant/App";

    // Open the file as a device. The first load reads it.
    bigip_device *device = open_device(open_archive(argv[1], argv[2]));

    // Load all the virtual servers, and follow the links to their pools, monitors and iRules.
    // The steps for these objects use the view, and do not read the file again.
    static const char *const follow[] = {"default-pool.monitor", "rules"};
    bigip_view *view = load_all(device, BIGIP_LTM_VIRTUAL_KIND, follow, 2);
    print_virtual(view, folder);
    print_dns(device, folder);
    print_omitted(view, folder);

    // The structs above borrowed from the view, so free it last.
    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

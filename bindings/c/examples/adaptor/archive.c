// SPDX-License-Identifier: MIT

// Reads a virtual server with its pool, monitors and iRules from an archive.

#include "../connect.h"
#include "c/bigip/model/gtm.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

static bigip_driver *open_archive(const char *format, const char *path) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    check(bigip_connection_file(path, &connection, &error), &error);
    check(bigip_driver_archive_with_options(connection, format, NULL, &driver, &error), &error);
    bigip_connection_free(connection);
    return driver;
}

static const char *text(bigip_got got, const char *const *value) {
    if (got != BIGIP_GOT_VALUE) stop("The archive does not give a field");
    return *value;
}

static const char *field(const bigip_observation *observed, const char *name) {
    const bigip_field *found = bigip_observation_field(observed, name);
    if (!found || found->state != BIGIP_FIELD_KNOWN || !found->value.text) stop(name);
    return found->value.text;
}

static int64_t number(const bigip_observation *observed, const char *name) {
    const bigip_field *found = bigip_observation_field(observed, name);
    if (!found || found->state != BIGIP_FIELD_KNOWN || found->value.type != BIGIP_DATA_INTEGER) stop(name);
    return found->value.integer;
}

static void print_monitors(const bigip_view *view, const bigip_monitor_policy *policy) {
    static const char prefix[] = "ltm/monitor/";
    // A monitor name does not tell its kind.
    for (size_t i = 0; i < bigip_view_count(view); ++i) {
        const bigip_observation *found = bigip_view_at(view, i);
        const char *kind = bigip_key_kind(bigip_observation_key(found));
        if (strncmp(kind, prefix, sizeof prefix - 1) != 0) continue;
        for (size_t j = 0; j < policy->monitor_count; ++j) {
            if (strcmp(policy->monitors[j], bigip_key_name(bigip_observation_key(found))) != 0) continue;
            printf("%s %" PRId64 " %" PRId64 "\n", kind + sizeof prefix - 1, number(found, "interval"),
                   number(found, "timeout"));
        }
    }
}

static void print_virtual(const bigip_device *device, const char *folder) {
    static const char *const follow[] = {"default-pool.monitor", "rules"};
    static const char *const modes[] = {"", "inherit", "disabled", "all_of", "at_least"};
    const bigip_load_options options = {.kind = BIGIP_LTM_VIRTUAL_KIND, .follow = follow, .follow_count = 2};
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    check(bigip_device_load(device, &options, &view, &error), &error);

    char name[512];
    const char *value;
    bigip_ltm_virtual virtual;
    snprintf(name, sizeof name, "%s/checkout", folder);
    if (!bigip_ltm_virtual_of(object(device, view, BIGIP_LTM_VIRTUAL_KIND, name), &virtual)) stop(name);
    puts(text(bigip_ltm_virtual_get_destination(virtual, &value), &value));

    const char *pool_name = text(bigip_ltm_virtual_get_default_pool(virtual, &value), &value);
    puts(pool_name);
    bigip_names rules = {NULL, 0};
    bigip_ltm_virtual_get_rules(virtual, &rules);
    for (size_t i = 0; i < rules.count; ++i) {
        puts(rules.items[i].text);
        puts(field(object(device, view, BIGIP_LTM_RULE_KIND, rules.items[i].text), "code"));
    }

    bigip_ltm_pool pool;
    if (!bigip_ltm_pool_of(object(device, view, BIGIP_LTM_POOL_KIND, pool_name), &pool)) stop(pool_name);
    const char *member_name;
    bigip_ltm_pool_members member;
    for (size_t cursor = 0; bigip_ltm_pool_next_members(pool, &cursor, &member_name, &member);) {
        printf("%s %s\n", member_name, text(bigip_ltm_pool_members_get_node(member, &value), &value));
    }
    char *problem = NULL;
    const bigip_monitor_policy *policy =
        bigip_monitor_policy_parse(text(bigip_ltm_pool_get_monitor(pool, &value), &value), &problem);
    if (!policy) stop(problem ? problem : "Cannot parse the monitor");
    puts(modes[policy->mode]);
    print_monitors(view, policy);
    bigip_monitor_policy_free(policy);
    bigip_view_free(view);
}

// The mode of a wide IP or a DNS pool, and the names of its pools or members.
static void print_answers(const bigip_observation *observed, const char *mode) {
    printf("%s %s", bigip_key_kind(bigip_observation_key(observed)), mode);
    for (size_t i = 0; i < bigip_observation_part_count(observed); ++i) {
        printf(" %s", bigip_key_name(bigip_observation_key(bigip_observation_part_at(observed, i))));
    }
    putchar('\n');
}

static void print_dns(const bigip_device *device, const char *folder) {
    char path[512];
    const char *const name = path;
    const char *mode;
    snprintf(path, sizeof path, "%s/checkout.example.test", folder);
    bigip_view *view = load(device, BIGIP_GTM_WIDEIP_A_KIND, &name, 1);
    bigip_gtm_wideip_a wide_ip;
    const bigip_observation *found = object(device, view, BIGIP_GTM_WIDEIP_A_KIND, name);
    if (!bigip_gtm_wideip_a_of(found, &wide_ip)) stop(name);
    print_answers(found, text(bigip_gtm_wideip_a_get_pool_lb_mode(wide_ip, &mode), &mode));
    bigip_view_free(view);

    const bigip_load_options options = {.kind = BIGIP_GTM_POOL_A_KIND};
    bigip_error *error = NULL;
    check(bigip_device_load(device, &options, &view, &error), &error);
    for (size_t i = 0; i < bigip_view_count(view); ++i) {
        bigip_gtm_pool_a pool;
        if (!bigip_gtm_pool_a_of(bigip_view_at(view, i), &pool)) continue; // a load gives other kinds too
        print_answers(bigip_view_at(view, i), text(bigip_gtm_pool_a_get_load_balancing_mode(pool, &mode), &mode));
    }
    bigip_view_free(view);
}

static void print_omitted(const bigip_device *device, const char *folder) {
    char path[512];
    const char *const name = path;
    snprintf(path, sizeof path, "%s/without-rules", folder);
    bigip_view *view = load(device, BIGIP_LTM_VIRTUAL_KIND, &name, 1);
    bigip_ltm_virtual virtual;
    if (!bigip_ltm_virtual_of(object(device, view, BIGIP_LTM_VIRTUAL_KIND, name), &virtual)) stop(name);
    bigip_names rules = {NULL, 0};
    // A QKView can leave data out, and then the field is not loaded.
    const bool unread = bigip_ltm_virtual_get_rules(virtual, &rules) == BIGIP_GOT_NOT_LOADED;
    if (unread) puts("rules are unread");
    else if (rules.count == 0) puts("no rules");
    for (size_t i = 0; i < rules.count; ++i) puts(rules.items[i].text);
    bigip_view_free(view);
}

int main(int argc, char **argv) {
    if (argc != 3 && argc != 4) stop("usage: archive scf|ucs|qkview PATH [FOLDER]");
    const char *folder = argc == 4 ? argv[3] : "/Tenant/App";
    bigip_device *device = open_device(open_archive(argv[1], argv[2]));
    print_virtual(device, folder);
    print_dns(device, folder);
    print_omitted(device, folder);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

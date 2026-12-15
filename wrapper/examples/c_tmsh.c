// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

#define COUNT(array) (sizeof(array) / sizeof((array)[0]))

static _Noreturn void fail(const char *fallback, char *error) {
    fprintf(stderr, "%s\n", error ? error : fallback);
    bigip_parse_error_free(error);
    exit(EXIT_FAILURE);
}

static const char *required_env(const char *key) {
    const char *value = getenv(key);
    if (!value || !*value) fail(key, NULL);
    return value;
}

static const bigip_archive_read *read_object(const bigip_session *session, bigip_object_kind kind,
                                            const char *path, const char *const *fields, size_t count) {
    char *error = NULL;
    const bigip_archive_read *read = bigip_session_read_object(session, kind, path, fields, count, &error);
    if (!read) fail("Managed read failed", error);
    if (bigip_read_state(read) != BIGIP_READ_PRESENT) {
        bigip_archive_read_free(read);
        fail("Managed value unavailable", NULL);
    }
    return read;
}

static const char *text(const bigip_archive_value *value) {
    const char *result = bigip_archive_value_text(value);
    if (!result) fail("Expected a text field", NULL);
    return result;
}

static uint64_t number(const bigip_archive_value *value) {
    uint64_t result;
    if (!bigip_archive_value_unsigned(value, &result)) fail("Expected an unsigned field", NULL);
    return result;
}

int main(int argc, char **argv) {
    const char *port_text = getenv("BIGIP_SSH_PORT");
    char *end = NULL;
    long port = port_text ? strtol(port_text, &end, 10) : 22;
    if (port < 1 || port > UINT16_MAX || (port_text && *end)) fail("Invalid BIGIP_SSH_PORT", NULL);
    const bigip_ssh_options options = {
        .host = required_env("BIGIP_HOST"), .username = required_env("BIGIP_USERNAME"),
        .password = required_env("BIGIP_PASSWORD"), .known_hosts = required_env("BIGIP_KNOWN_HOSTS"),
        .port = (uint16_t)port,
    };
    char *error = NULL;
    const bigip_session *session = bigip_session_open_ssh(&options, &error);
    if (!session) fail("Cannot bind tmsh session", error);

    const char *virtual_fields[] = {"destination", "pool", "rule_paths"};
    const char *pool_fields[] = {"member_endpoints", "monitor_policy"};
    const char *rule_fields[] = {"source"};
    const char *monitor_fields[] = {"type", "interval", "timeout"};
    const bigip_archive_read *virtual_read = read_object(session, BIGIP_OBJECT_VIRTUAL,
        argc > 1 ? argv[1] : "/Common/checkout", virtual_fields, COUNT(virtual_fields));
    const bigip_archive_value *virtual_server = bigip_archive_read_value(virtual_read);
    const char *destination = text(bigip_archive_value_field(virtual_server, "destination"));
    const bigip_endpoint *endpoint = bigip_endpoint_parse(destination, &error);
    if (!endpoint) fail("Cannot parse destination", error);
    printf("destination %s\nfamily %u\n", destination, (unsigned)endpoint->family);
    if (endpoint->has_route_domain) printf("route domain %" PRIu32 "\n", endpoint->route_domain);
    if (endpoint->port_spelling) printf("port %u\n", (unsigned)endpoint->port);
    bigip_endpoint_free(endpoint);

    const bigip_archive_value *rules = bigip_archive_value_field(virtual_server, "rule_paths");
    for (size_t i = 0; i < bigip_archive_value_size(rules); ++i) {
        const char *path = text(bigip_archive_value_at(rules, i));
        const bigip_archive_read *rule = read_object(session, BIGIP_OBJECT_RULE, path, rule_fields, COUNT(rule_fields));
        printf("rule %s\n%s\n", path, text(bigip_archive_value_field(bigip_archive_read_value(rule), "source")));
        bigip_archive_read_free(rule);
    }

    const bigip_archive_value *pool_reference = bigip_archive_value_field(virtual_server, "pool");
    if (bigip_archive_value_kind(pool_reference) != BIGIP_VALUE_NULL) {
        const char *path = text(pool_reference);
        const bigip_archive_read *read = read_object(session, BIGIP_OBJECT_POOL, path, pool_fields, COUNT(pool_fields));
        const bigip_archive_value *pool = bigip_archive_read_value(read);
        printf("pool %s\n", path);
        const bigip_archive_value *members = bigip_archive_value_field(pool, "member_endpoints");
        for (size_t i = 0; i < bigip_archive_value_size(members); ++i) {
            const bigip_archive_value *member = bigip_archive_value_at(members, i);
            const bigip_archive_value *address = bigip_archive_value_field(member, "endpoint");
            printf("member %s\n", text(bigip_archive_value_field(member, "name")));
            if (bigip_archive_value_kind(address) != BIGIP_VALUE_NULL) printf("member endpoint %s\n", text(address));
        }
        const bigip_archive_value *policy = bigip_archive_value_field(pool, "monitor_policy");
        printf("monitor policy %s\n", text(bigip_archive_value_field(policy, "mode")));
        const bigip_archive_value *monitors = bigip_archive_value_field(policy, "monitors");
        for (size_t i = 0; i < bigip_archive_value_size(monitors); ++i) {
            const char *name = text(bigip_archive_value_at(monitors, i));
            const bigip_archive_read *monitor_read = read_object(session, BIGIP_OBJECT_MONITOR, name,
                monitor_fields, COUNT(monitor_fields));
            const bigip_archive_value *monitor = bigip_archive_read_value(monitor_read);
            printf("monitor %s %s interval %" PRIu64 " timeout %" PRIu64 "\n", name,
                text(bigip_archive_value_field(monitor, "type")),
                number(bigip_archive_value_field(monitor, "interval")),
                number(bigip_archive_value_field(monitor, "timeout")));
            bigip_archive_read_free(monitor_read);
        }
        bigip_archive_read_free(read);
    }
    bigip_session_free(session);
    bigip_archive_read_free(virtual_read);
    return EXIT_SUCCESS;
}

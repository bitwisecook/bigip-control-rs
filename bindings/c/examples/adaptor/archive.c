// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static _Noreturn void fail(const char *fallback, char *error) {
    fprintf(stderr, "%s\n", error ? error : fallback);
    bigip_parse_error_free(error);
    exit(EXIT_FAILURE);
}

static const bigip_archive_read *read_object(const bigip_archive *archive, bigip_object_kind kind,
                                            const char *path, const char *const *fields, size_t count) {
    char *error = NULL;
    const bigip_archive_read *read = bigip_archive_read_object(archive, kind, path, fields, count, &error);
    if (!read) fail("Archive read failed", error);
    return read;
}

static const char *text(const bigip_archive_value *value) {
    const char *result = bigip_archive_value_text(value);
    if (!result) fail("Expected a text field in the snapshot", NULL);
    return result;
}

static const bigip_archive_value *field(const bigip_archive_read *read, const char *name) {
    return bigip_archive_value_field(bigip_archive_read_value(read), name);
}

static void number(const bigip_archive_value *value) {
    uint64_t result;
    if (!bigip_archive_value_unsigned(value, &result)) fail("Expected an unsigned field", NULL);
    printf("%" PRIu64 "\n", result);
}

int main(int argc, char **argv) {
    if (argc != 3) fail("usage: archive scf|ucs|qkview path", NULL);
    bigip_archive_format format;
    if (strcmp(argv[1], "scf") == 0) format = BIGIP_ARCHIVE_SCF;
    else if (strcmp(argv[1], "ucs") == 0) format = BIGIP_ARCHIVE_UCS;
    else if (strcmp(argv[1], "qkview") == 0) format = BIGIP_ARCHIVE_QKVIEW;
    else fail("Unknown archive format", NULL);

    char *error = NULL;
    const bigip_archive *archive = bigip_archive_open(argv[2], format, NULL, &error);
    if (!archive) fail("Cannot open archive", error);
    const char *virtual_fields[] = {"destination", "pool", "rule_paths"};
    const char *pool_fields[] = {"members", "member_endpoints", "monitor_policy"};
    const char *rule_fields[] = {"source"};
    const char *monitor_fields[] = {"type", "interval", "timeout"};
    const char *wide_ip_fields[] = {"pools", "record_type"};
    const char *dns_pool_fields[] = {"members", "record_type"};
    const char *omitted_fields[] = {"rule_paths"};

    const bigip_archive_read *virtual = read_object(archive, BIGIP_OBJECT_VIRTUAL,
        "/Tenant/App/checkout", virtual_fields, 3);
    const bigip_archive_value *fields = bigip_archive_read_value(virtual);
    const char *first = bigip_archive_value_field_name(fields, 0);
    if (!first || bigip_archive_value_size(fields) != 3 || strcmp(first, "destination") != 0) {
        fail("Unexpected virtual server fields", NULL);
    }
    const char *destination = text(field(virtual, "destination"));
    const bigip_endpoint *parsed = bigip_endpoint_parse(destination, &error);
    if (!parsed) fail("Expected a native destination", error);
    if (parsed->family != 6 || !parsed->has_route_domain || parsed->route_domain != 0 ||
        parsed->port != 443) fail("Unexpected native destination", NULL);
    bigip_endpoint_free(parsed);

    const char *pool_path = text(field(virtual, "pool"));
    const char *rule_path = text(bigip_archive_value_at(field(virtual, "rule_paths"), 0));
    const bigip_archive_read *pool = read_object(archive, BIGIP_OBJECT_POOL, pool_path, pool_fields, 3);
    const bigip_archive_read *rule = read_object(archive, BIGIP_OBJECT_RULE, rule_path, rule_fields, 1);
    const bigip_archive_value *policy = field(pool, "monitor_policy");
    const char *monitor_path = text(bigip_archive_value_at(bigip_archive_value_field(policy, "monitors"), 0));
    const bigip_archive_read *monitor = read_object(archive, BIGIP_OBJECT_MONITOR, monitor_path, monitor_fields, 3);
    const bigip_archive_read *wide_ip = read_object(archive, BIGIP_OBJECT_WIDE_IP,
        "/Tenant/App/checkout.example.test", wide_ip_fields, 2);
    const char *dns_pool_path = text(bigip_archive_value_at(field(wide_ip, "pools"), 0));
    const bigip_archive_read *dns_pool = read_object(archive, BIGIP_OBJECT_DNS_POOL, dns_pool_path, dns_pool_fields, 2);
    const bigip_archive_read *omitted = read_object(archive, BIGIP_OBJECT_VIRTUAL,
        "/Tenant/App/without-rules", omitted_fields, 1);
    bigip_archive_free(archive);

    puts(destination);
    puts(pool_path);
    puts(rule_path);
    puts(text(field(rule, "source")));
    puts(text(bigip_archive_value_at(field(pool, "members"), 0)));
    const bigip_archive_value *member = bigip_archive_value_at(field(pool, "member_endpoints"), 0);
    puts(text(bigip_archive_value_field(member, "name")));
    puts(text(bigip_archive_value_field(member, "endpoint")));
    puts(text(bigip_archive_value_field(policy, "mode")));
    puts(text(field(monitor, "type")));
    number(field(monitor, "interval"));
    number(field(monitor, "timeout"));
    puts(dns_pool_path);
    puts(text(field(wide_ip, "record_type")));
    puts(text(field(dns_pool, "record_type")));
    puts(text(bigip_archive_value_at(field(dns_pool, "members"), 0)));
    puts(bigip_archive_read_value(omitted) ? "present" : "unknown");
    const bigip_archive_read *reads[] = {omitted, dns_pool, wide_ip, monitor, rule, pool, virtual};
    for (size_t index = 0; index < sizeof(reads) / sizeof(*reads); ++index) {
        bigip_archive_read_free(reads[index]);
    }
    return EXIT_SUCCESS;
}

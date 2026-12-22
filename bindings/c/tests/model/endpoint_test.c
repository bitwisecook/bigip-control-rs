// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "../../bigip.h"

#include <assert.h>
#include <string.h>

int main(void) {
    char *message = NULL;
    const bigip_endpoint *endpoint = bigip_endpoint_parse("/Common/apps/[2001:db8::1%0]:any", &message);
    assert(endpoint != NULL && message == NULL);
    assert(endpoint->family == 6 && endpoint->ip_bytes[0] == 0x20 && endpoint->ip_bytes[15] == 1);
    assert(strcmp(endpoint->address, "2001:db8::1") == 0);
    assert(strcmp(endpoint->folder, "/Common/apps") == 0);
    assert(endpoint->has_route_domain && endpoint->route_domain == 0);
    assert(endpoint->port == 0 && strcmp(endpoint->port_spelling, "any") == 0);
    bigip_endpoint_free(endpoint);

    endpoint = bigip_endpoint_parse("192.0.2.3%7:443", NULL);
    assert(endpoint != NULL && endpoint->family == 4);
    assert(memcmp(endpoint->ip_bytes, (const uint8_t[]){192, 0, 2, 3}, 4) == 0);
    assert(endpoint->has_route_domain && endpoint->route_domain == 7);
    assert(endpoint->folder == NULL && endpoint->port == 443);
    bigip_endpoint_free(endpoint);

    endpoint = bigip_endpoint_parse("origin.example.test", NULL);
    assert(endpoint != NULL && endpoint->family == 0 && !endpoint->has_route_domain);
    assert(strcmp(endpoint->address, "origin.example.test") == 0 && endpoint->port_spelling == NULL);
    bigip_endpoint_free(endpoint);

    assert(bigip_endpoint_parse("[invalid]:443", &message) == NULL);
    assert(message != NULL && strstr(message, "Destination:") != NULL);
    bigip_parse_error_free(message);

    assert(bigip_endpoint_parse("\xff", &message) == NULL && message != NULL);
    bigip_parse_error_free(message);
    bigip_endpoint_free(NULL);

    const bigip_monitor_policy *policy = bigip_monitor_policy_parse("min 1 of { /Common/tcp /P/http }", &message);
    assert(policy != NULL && message == NULL && policy->mode == BIGIP_MONITOR_AT_LEAST);
    assert(policy->minimum == 1 && policy->monitor_count == 2 && strcmp(policy->monitors[1], "/P/http") == 0);
    bigip_monitor_policy_free(policy);
    policy = bigip_monitor_policy_parse("default", NULL);
    assert(policy != NULL && policy->mode == BIGIP_MONITOR_INHERIT && policy->monitor_count == 0);
    bigip_monitor_policy_free(policy);
    assert(bigip_monitor_policy_parse("min 0 of { /Common/tcp }", &message) == NULL && message != NULL);
    bigip_parse_error_free(message);
    assert(bigip_monitor_policy_parse("", NULL) == NULL && bigip_monitor_policy_parse(NULL, NULL) == NULL);
    bigip_monitor_policy_free(NULL);
    bigip_parse_error_free(NULL);
    return 0;
}

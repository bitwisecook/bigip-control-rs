// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <c/bigip.h>

#include <assert.h>
#include <string.h>

int main(void) {
    assert(bigip_pool_member_endpoint(NULL, NULL) == NULL);
    assert(bigip_pool_member_endpoint("\xff", NULL) == NULL);
    assert(bigip_pool_member_endpoint("/Common/node:invalid", "192.0.2.1") == NULL);
    assert(bigip_pool_member_endpoint("/Common/node:8443", NULL) == NULL);

    const bigip_endpoint *endpoint = bigip_pool_member_endpoint("/Tenant/App/192.0.2.8%0:8443", NULL);
    assert(endpoint != NULL && endpoint->family == 4);
    assert(memcmp(endpoint->ip_bytes, (const uint8_t[]){192, 0, 2, 8}, 4) == 0);
    assert(strcmp(endpoint->folder, "/Tenant/App") == 0 && endpoint->port == 8443);
    assert(endpoint->has_route_domain && endpoint->route_domain == 0);
    bigip_endpoint_free(endpoint);

    endpoint = bigip_pool_member_endpoint("/Common/node:any", "2001:db8::8%7");
    assert(endpoint != NULL && endpoint->family == 6 && endpoint->ip_bytes[15] == 8);
    assert(endpoint->port == 0 && strcmp(endpoint->port_spelling, "0") == 0);
    assert(endpoint->has_route_domain && endpoint->route_domain == 7);
    bigip_endpoint_free(endpoint);

    endpoint = bigip_pool_member_endpoint("/Common/192.0.2.8%0:443", "192.0.2.9");
    assert(endpoint != NULL && strcmp(endpoint->address, "192.0.2.9") == 0);
    assert(endpoint->port == 443 && endpoint->has_route_domain && endpoint->route_domain == 0);
    bigip_endpoint_free(endpoint);

    endpoint = bigip_pool_member_endpoint("/Common/192.0.2.8", NULL);
    assert(endpoint != NULL && endpoint->port_spelling == NULL);
    bigip_endpoint_free(endpoint);
    return 0;
}

// SPDX-License-Identifier: MIT

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

int main(int argc, char **argv) {
    const bool tmsh = argc == 3 && strcmp(argv[2], "--tmsh") == 0;
    if (argc != 2 && !tmsh) stop("usage: virtual_configuration QUALIFIED_VIRTUAL_SERVER [--tmsh]");
    const char *const name = argv[1];
    bigip_device *device = open_device(tmsh ? open_tmsh("rest") : open_rest());
    bigip_view *view = load(device, BIGIP_LTM_VIRTUAL_KIND, &name, 1);
    const bigip_observation *observed = object(device, view, BIGIP_LTM_VIRTUAL_KIND, name);

    bigip_ltm_virtual virtual;
    const char *destination;
    if (!bigip_ltm_virtual_of(observed, &virtual) ||
        bigip_ltm_virtual_get_destination(virtual, &destination) != BIGIP_GOT_VALUE) {
        stop("The virtual server has no destination");
    }
    // The iRules are not loaded if the device gave one without its folder.
    bigip_names rules = {NULL, 0};
    if (bigip_ltm_virtual_get_rules(virtual, &rules) == BIGIP_GOT_NOT_LOADED) stop("The iRules are not loaded");
    char *error = NULL;
    const bigip_endpoint *listener = bigip_endpoint_parse(destination, &error);
    if (!listener) stop(error ? error : "Cannot parse the destination");
    printf("%s ", listener->address);
    if (listener->has_route_domain) printf("%" PRIu32 " ", listener->route_domain);
    else printf("- ");
    if (listener->port_spelling) printf("%u ", (unsigned)listener->port);
    else printf("- ");
    bigip_endpoint_free(listener);

    uint64_t revision;
    if (bigip_observation_revision(observed, &revision)) printf("%" PRIu64 "\n", revision);
    else puts("-");
    const char *pool;
    const bigip_got found = bigip_ltm_virtual_get_default_pool(virtual, &pool);
    if (found == BIGIP_GOT_NOT_LOADED) stop("The pool is not loaded");
    printf("pool %s\n", found == BIGIP_GOT_VALUE ? pool : "-");
    for (size_t i = 0; i < rules.count; ++i) printf("rule %s\n", rules.items[i].text);
    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

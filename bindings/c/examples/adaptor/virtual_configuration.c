// SPDX-License-Identifier: MIT

// Show the destination, the pool and the iRules of a virtual server.
//
// The program reads a device over iControl REST, and it changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD. With --tmsh, it reads the same data with tmsh commands.
//
//   ./virtual_configuration /Common/frontend

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

int main(int argc, char **argv) {
    const bool tmsh = argc == 3 && strcmp(argv[2], "--tmsh") == 0;
    if (argc != 2 && !tmsh) stop("usage: virtual_configuration QUALIFIED_VIRTUAL_SERVER [--tmsh]");
    const char *const name = argv[1];
    bigip_error *error = NULL;

    // Load the virtual server from the device. The steps after this one use the view.
    bigip_device *device = open_device(tmsh ? open_tmsh("rest") : open_rest());
    bigip_view *view = load(device, BIGIP_LTM_VIRTUAL_KIND, &name, 1);
    bigip_ltm_virtual server;
    const bigip_endpoint *destination;
    if (!got(bigip_ltm_virtual_find(view, name, &server, &error), &error) ||
        !got(bigip_ltm_virtual_get_destination(server, &destination, &error), &error)) {
        stop("The virtual server has no destination");
    }

    // Read the names of the pool and the iRules. The load did not read these objects, so do not
    // follow the links here. The names are in the virtual server itself.
    const char *pool = "-";
    got(bigip_ltm_virtual_get_default_pool_name(server, &pool, &error), &error);
    const bigip_links *rules = NULL;
    got(bigip_ltm_virtual_get_rules(server, &rules, &error), &error);

    // Show the address, the route domain and the port that clients connect to.
    printf("%s ", destination->address);
    if (destination->has_route_domain) printf("%" PRIu32 " ", destination->route_domain);
    else printf("- ");
    if (destination->port_spelling) printf("%u ", (unsigned)destination->port);
    else printf("- ");

    // The revision changes when a person or a program changes the configuration. tmsh does not give it.
    uint64_t revision;
    if (bigip_observation_revision(server.object.observation, &revision)) printf("%" PRIu64 "\n", revision);
    else puts("-");

    // Show the names of the pool and the iRules.
    printf("pool %s\n", pool);
    for (size_t i = 0; i < bigip_links_count(rules); ++i) printf("rule %s\n", bigip_links_name_at(rules, i));

    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

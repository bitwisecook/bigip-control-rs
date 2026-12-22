// SPDX-License-Identifier: MIT

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: monitor_timing QUALIFIED_TCP_MONITOR");
    const char *const name = argv[1];
    bigip_device *device = open_device(open_rest());
    bigip_view *view = load(device, BIGIP_LTM_MONITOR_TCP_KIND, &name, 1);
    const bigip_observation *observed = object(device, view, BIGIP_LTM_MONITOR_TCP_KIND, name);

    bigip_ltm_monitor_tcp monitor;
    int64_t interval, timeout;
    uint64_t revision;
    if (!bigip_ltm_monitor_tcp_of(observed, &monitor) ||
        bigip_ltm_monitor_tcp_get_interval(monitor, &interval) != BIGIP_GOT_VALUE ||
        bigip_ltm_monitor_tcp_get_timeout(monitor, &timeout) != BIGIP_GOT_VALUE ||
        !bigip_observation_revision(observed, &revision)) {
        stop("The device did not give the timing of the monitor");
    }
    printf("%" PRId64 " %" PRId64 " %" PRIu64 "\n", interval, timeout, revision);
    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

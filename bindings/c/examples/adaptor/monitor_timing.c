// SPDX-License-Identifier: MIT

// Show the interval, the timeout and the revision of a TCP monitor.
//
// The program reads a device over iControl REST, and it changes nothing. Set BIGIP_HOST,
// BIGIP_USERNAME and BIGIP_PASSWORD.
//
//   ./monitor_timing /Common/tcp-check

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <inttypes.h>

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: monitor_timing QUALIFIED_TCP_MONITOR");
    const char *const name = argv[1];
    bigip_error *error = NULL;

    // Load the monitor from the device into a view. This is the only step that reads the monitor.
    bigip_device *device = open_device(open_rest());
    bigip_view *view = load(device, BIGIP_LTM_MONITOR_TCP_KIND, &name, 1);

    // Get the monitor and its two times from the view. The times are in seconds.
    bigip_ltm_monitor_tcp monitor;
    int64_t interval, timeout;
    if (!got(bigip_ltm_monitor_tcp_find(view, name, &monitor, &error), &error) ||
        !got(bigip_ltm_monitor_tcp_get_interval(monitor, &interval, &error), &error) ||
        !got(bigip_ltm_monitor_tcp_get_timeout(monitor, &timeout, &error), &error)) {
        stop("The device did not give the timing of the monitor");
    }

    // The revision changes when a person or a program changes the configuration of the monitor.
    uint64_t revision;
    if (!bigip_observation_revision(monitor.object.observation, &revision)) stop("The monitor has no revision");
    printf("%" PRId64 " %" PRId64 " %" PRIu64 "\n", interval, timeout, revision);

    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

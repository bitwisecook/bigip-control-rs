// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the pools of a device from a cache, and then from the device.
//
// The program connects to a device over HTTPS and SSH. It only reads, and it changes nothing.
// Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS first. With
// BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST and does not use SSH.
//
//   ./cached_drivers

#include "../connect.h"
#include "c/bigip/model/ltm.h"

#include <time.h>

int main(void) {
    bigip_error *error = NULL;

    // Make one driver for each connection. This step does not connect to the device.
    bigip_driver *rest = open_rest();
    bigip_driver *tmsh = open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh"));

    // Put the two drivers in a list. A read uses iControl REST first.
    // The tmsh driver gives what iControl REST does not have.
    const bigip_driver *const drivers[] = {rest, tmsh};
    bigip_driver *both = NULL;
    check(bigip_driver_list(drivers, 2, &both, &error), &error);

    // Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
    // The result is a driver, so you can also put it in another list.
    const bigip_cache_options five_minutes = {.max_age_ms = 5 * 60 * 1000};
    bigip_driver *driver = NULL;
    check(bigip_driver_cached(both, &five_minutes, &driver, &error), &error);

    // Open the device. The adaptor does not know that the driver has a cache.
    bigip_device *device = open_device(driver);

    // Load the pools two times. The first load reads from the device.
    // The second load uses the cache and sends no request.
    static const char *const kinds[] = {BIGIP_LTM_POOL_KIND};
    const bigip_load_options pools = {.kinds = kinds, .kind_count = 1};
    bigip_view *first = NULL, *view = NULL;
    check(bigip_device_load(device, &pools, &first, &error), &error);
    check(bigip_device_load(device, &pools, &view, &error), &error);

    // Show each pool. The types and the links are the same as without a cache.
    bigip_ltm_pool pool;
    for (size_t i = 0; got(bigip_ltm_pool_next(view, &i, &pool, &error), &error);) {
        size_t members = 0;
        bigip_ltm_pool_member member;
        for (size_t j = 0; got(bigip_ltm_pool_next_members(pool, &j, &member, &error), &error);) ++members;
        printf("%s: %zu members\n", bigip_object_name(pool.object), members);
    }

    // Show the age of the data. The view keeps the time at which the device answered.
    int64_t read_at_ms;
    if (bigip_view_read_at(view, &read_at_ms)) {
        printf("the data is %.0f seconds old\n", difftime(time(NULL), (time_t)(read_at_ms / 1000)));
    }

    // Load the pools from the device again. Use this step when the age of the data is important.
    // The cache keeps the new answer. A write always reads from the device, so it does not need this step.
    bigip_view *fresh = NULL;
    check(bigip_device_load_kept(device, &pools, 0, &fresh, &error), &error);
    size_t count = 0;
    for (size_t i = 0; got(bigip_ltm_pool_next(fresh, &i, &pool, &error), &error);) ++count;
    printf("the device has %zu pools now\n", count);

    // Show what the cache holds, and how many answers it gave.
    bigip_caches *caches = NULL;
    check(bigip_device_caches(device, &caches, &error), &error);
    for (size_t i = 0; i < bigip_caches_count(caches); ++i) {
        const bigip_cache_status *cache = bigip_caches_at(caches, i);
        printf("%zu answers kept, %llu given\n", cache->entries, (unsigned long long)cache->hits);
    }

    // Free what the program made. open_device() freed the driver with the cache.
    bigip_caches_free(caches);
    bigip_view_free(fresh);
    bigip_view_free(view);
    bigip_view_free(first);
    bigip_device_free(device);
    bigip_driver_free(both);
    bigip_driver_free(tmsh);
    bigip_driver_free(rest);
    return EXIT_SUCCESS;
}

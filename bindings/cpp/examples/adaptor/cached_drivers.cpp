// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the pools of a device from a cache, and then from the device.
//
// The program connects to a device over HTTPS and SSH. It only reads, and it changes nothing.
// Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS first. With
// BIGIP_TMSH_TRANSPORT=rest, it sends the tmsh commands over iControl REST and does not use SSH.
//
//   ./cached_drivers

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

#include <chrono>

int main() {
    return run_example([] {
        namespace ltm = bigip::model::ltm;
        using namespace std::chrono_literals;

        // Make one driver for each connection. This step does not connect to the device.
        const auto rest = open_rest();
        const auto tmsh = open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh"));

        // Put the two drivers in a list. A read uses iControl REST first.
        // The tmsh driver gives what iControl REST does not have.
        const auto both = bigip::Driver::list({rest, tmsh});

        // Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
        // The result is a driver, so you can also put it in another list.
        const auto driver = both.cached(5min);

        // Open the device. The adaptor does not know that the driver has a cache.
        const auto device = open_device(driver);

        // Load the pools two times. The first load reads from the device.
        // The second load uses the cache and sends no request.
        device.load<ltm::Pool>();
        const auto view = device.load<ltm::Pool>();

        // Show each pool. The types and the links are the same as without a cache.
        for (const auto &pool : view.all<ltm::Pool>()) {
            std::cout << pool.name() << ": " << pool.members().size() << " members\n";
        }

        // Show the age of the data. The view keeps the time at which the device answered.
        if (const auto time = view.read_at()) {
            const auto age = std::chrono::system_clock::now() - *time;
            std::cout << "the data is " << std::chrono::duration_cast<std::chrono::seconds>(age).count()
                      << " seconds old\n";
        }

        // Load the pools from the device again. Use this step when the age of the data is important.
        // The cache keeps the new answer. A write always reads from the device, so it does not need this step.
        bigip::LoadOptions from_device;
        from_device.max_age = 0s;
        const auto fresh = device.load<ltm::Pool>({}, from_device);
        std::cout << "the device has " << fresh.all<ltm::Pool>().size() << " pools now\n";

        // Show what the cache holds, and how many answers it gave.
        for (const auto &cache : device.caches()) {
            std::cout << cache.entries << " answers kept, " << cache.hits << " given\n";
        }
    });
}

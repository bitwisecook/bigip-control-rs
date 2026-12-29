// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.time.Duration;
import java.time.Instant;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.driver.CachedDriver;
import io.github.bitwisecook.bigip.driver.DriverList;
import io.github.bitwisecook.bigip.model.ltm.Pool;

/**
 * Shows the pools of a device from a cache, and then from the device. The program connects to a device
 * over HTTPS and SSH. It only reads, and it changes nothing. With {@code BIGIP_TMSH_TRANSPORT=rest}, it
 * sends the tmsh commands over iControl REST and does not use SSH.
 */
public class BigipCachedDrivers {
    public static void main(String[] args) {
        BigipConnect.run(BigipCachedDrivers::show);
    }

    static void show() {
        // Make one driver for each connection. This step does not connect to the device.
        var rest = BigipConnect.rest();
        var tmsh = BigipConnect.tmsh(BigipConnect.setting("BIGIP_TMSH_TRANSPORT", "ssh"));

        // Put the two drivers in a list. A read uses iControl REST first.
        // The tmsh driver gives what iControl REST does not have.
        var both = new DriverList(rest, tmsh);

        // Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
        // The result is a driver, so you can also put it in another list.
        var driver = new CachedDriver(both, Duration.ofMinutes(5));

        // Open the device. The adaptor does not know that the driver has a cache.
        try (var adaptor = BigipConnect.open(driver)) {
            var device = adaptor.device("site");

            // Load the pools two times. The first load reads from the device.
            // The second load uses the cache and sends no request.
            device.load(Pool.class);
            var view = device.load(Pool.class);

            // Show each pool. The types and the links are the same as without a cache.
            for (var pool : view.all(Pool.class)) {
                System.out.println(pool.name() + ": " + pool.members().size() + " members");
            }

            // Show the age of the data. The view keeps the time at which the device answered.
            view.readAt().ifPresent(time -> System.out.println(
                "the data is " + Duration.between(time, Instant.now()).toSeconds() + " seconds old"));

            // Load the pools from the device again. Use this step when the age of the data is important.
            // The cache keeps the new answer. A write always reads from the device, so it does not need this step.
            var fresh = device.load(LoadOptions.of(Pool.class).maxAge(Duration.ZERO));
            System.out.println("the device has " + fresh.all(Pool.class).size() + " pools now");

            // Show what the cache holds, and how many answers it gave.
            for (var cache : device.caches()) {
                System.out.println(cache.entries() + " answers kept, " + cache.hits() + " given");
            }
        }
    }
}

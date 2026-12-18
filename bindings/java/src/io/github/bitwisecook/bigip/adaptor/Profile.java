// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.transport.AsyncRestDriver;
import io.github.bitwisecook.bigip.transport.Callbacks;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import io.github.bitwisecook.bigip.transport.RestDriver;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;

/**
 * How an adaptor reaches one device: your driver of iControl REST, an archive, or the fixture
 * device for tests. Give a profile for each authority to {@link Adaptor#open}.
 */
public abstract sealed class Profile permits Profile.Fixture, Profile.Driver, Profile.ArchiveFile {
    private Profile() {}

    /**
     * Uses the fixture device, for tests. The adaptor shares its state.
     *
     * @param device fixture device
     * @return the profile
     */
    public static Profile fixture(FixtureDevice device) { return new Fixture(device); }

    /**
     * Uses iControl REST through your driver. Each call of the driver runs on a new virtual thread,
     * never on a thread of the core.
     *
     * @param driver driver, which can block
     * @return the profile
     */
    public static Profile driver(RestDriver driver) { return driver(driver, Callbacks.VIRTUAL); }

    /**
     * Uses iControl REST through your driver, on an executor that you give.
     *
     * @param driver driver, which can block
     * @param executor where each call of the driver runs
     * @return the profile
     */
    public static Profile driver(RestDriver driver, Executor executor) {
        Objects.requireNonNull(driver, "driver");
        return new Driver(new AsyncRestDriver() {
            @Override
            public java.util.concurrent.CompletionStage<RestResponse> send(RestRequest request) {
                try {
                    return CompletableFuture.completedFuture(driver.send(request));
                } catch (Exception failure) {
                    return CompletableFuture.failedFuture(failure);
                }
            }

            @Override
            public boolean verifiesTls() { return driver.verifiesTls(); }
        }, executor);
    }

    /**
     * Uses iControl REST through your driver that returns a stage.
     *
     * @param driver driver
     * @param executor where each call of the driver starts
     * @return the profile
     */
    public static Profile asyncDriver(AsyncRestDriver driver, Executor executor) {
        return new Driver(driver, executor);
    }

    /**
     * Uses an archive (UCS or SCF) from bytes. It is read-only.
     *
     * @param name name of the archive, such as {@code east-a.ucs}
     * @param content bytes of the archive
     * @return the profile
     */
    public static Profile archive(String name, byte[] content) { return new ArchiveFile(name, content); }

    abstract void addTo(long profiles, byte[] authority);

    static final class Fixture extends Profile {
        private final FixtureDevice device;

        Fixture(FixtureDevice device) { this.device = Objects.requireNonNull(device, "device"); }

        @Override
        void addTo(long profiles, byte[] authority) {
            long pointer = device.borrow();
            try {
                Front.Native.profilesAddFixture(profiles, authority, pointer);
            } finally {
                device.giveBack();
            }
        }
    }

    static final class Driver extends Profile {
        private final Callbacks.Driver registration;

        Driver(AsyncRestDriver driver, Executor executor) { registration = new Callbacks.Driver(driver, executor); }

        @Override
        void addTo(long profiles, byte[] authority) {
            Front.Native.profilesAddDriver(profiles, authority, registration, registration.driver().verifiesTls());
        }
    }

    static final class ArchiveFile extends Profile {
        private final byte[] name;
        private final byte[] content;

        ArchiveFile(String name, byte[] content) {
            this.name = NativeText.encode(name, "name");
            this.content = content.clone();
        }

        @Override
        void addTo(long profiles, byte[] authority) {
            Front.Native.profilesAddArchive(profiles, authority, name, content);
        }
    }
}

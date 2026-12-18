// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.AsyncRestDriver;
import io.github.bitwisecook.bigip.transport.Callbacks;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import io.github.bitwisecook.bigip.transport.RestDriver;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;

/**
 * How an adaptor reaches one device: your driver of iControl REST, an archive, the fixture device
 * for tests, or more than one driver in order. Give a profile for each authority to
 * {@link Adaptor#open}.
 */
public abstract sealed class Profile
    permits Profile.Fixture, Profile.FixtureTmsh, Profile.Driver, Profile.ArchiveFile, Profile.Ordered {
    private Profile() {}

    /**
     * Uses the fixture device, for tests. The adaptor shares its state.
     *
     * @param device fixture device
     * @return the profile
     */
    public static Profile fixture(FixtureDevice device) { return new Fixture(device); }

    /**
     * Uses tmsh of the fixture device, for tests. The adaptor shares its state.
     *
     * @param device fixture device
     * @return the profile
     */
    public static Profile tmsh(FixtureDevice device) { return new FixtureTmsh(device); }

    /**
     * Uses one device through more than one driver, in this order, such as
     * {@code Profile.ordered(List.of(Profile.driver(driver), Profile.tmsh(fixture)))}. A read uses
     * the next driver only when the one before it did not send. A write goes through the first
     * driver that carries the whole change. When no driver carries it, it runs as the ordered
     * groups that {@link Preview#groups} lists, which need {@link Draft#acceptOrdered}.
     *
     * @param parts each driver, in order: iControl REST or tmsh, not an archive
     * @return the profile
     * @throws io.github.bitwisecook.bigip.errors.InvalidException with the code
     *     {@code bigip.profile.drivers} if a part is an archive
     */
    public static Profile ordered(List<? extends Profile> parts) {
        var copy = List.<Profile>copyOf(parts);
        for (var part : copy) {
            if (part instanceof ArchiveFile) {
                // The same refusal as the core gives for a part that is not REST or tmsh.
                throw BigipException.fromRecord("{\"kind\":\"error\",\"code\":\"bigip.profile.drivers\","
                    + "\"class\":\"invalid\",\"message\":\"an ordered profile takes iControl REST and tmsh, "
                    + "not an archive\"}");
            }
        }
        return new Ordered(copy);
    }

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

    /** {@return a new native profile value, which the caller frees} */
    abstract long value();

    /** Adds the native profile value, and frees it. */
    final void addValue(long profiles, byte[] authority) {
        long profile = value();
        try {
            Front.Native.profilesAdd(profiles, authority, profile);
        } finally {
            Front.Native.profileFree(profile);
        }
    }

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

        @Override
        long value() {
            long pointer = device.borrow();
            try {
                return Front.Native.profileFixture(pointer);
            } finally {
                device.giveBack();
            }
        }
    }

    static final class FixtureTmsh extends Profile {
        private final FixtureDevice device;

        FixtureTmsh(FixtureDevice device) { this.device = Objects.requireNonNull(device, "device"); }

        @Override
        void addTo(long profiles, byte[] authority) { addValue(profiles, authority); }

        @Override
        long value() {
            long pointer = device.borrow();
            try {
                return Front.Native.profileFixtureTmsh(pointer);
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

        @Override
        long value() { return Front.Native.profileDriver(registration, registration.driver().verifiesTls()); }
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

        @Override
        long value() { throw new IllegalStateException("An archive has no profile value"); }
    }

    static final class Ordered extends Profile {
        private final List<Profile> parts;

        Ordered(List<Profile> parts) { this.parts = parts; }

        @Override
        void addTo(long profiles, byte[] authority) { addValue(profiles, authority); }

        @Override
        long value() {
            var values = new long[parts.size()];
            try {
                for (int i = 0; i < values.length; i++) values[i] = parts.get(i).value();
                return Front.Native.profileOrdered(values);
            } finally {
                for (long value : values) if (value != 0) Front.Native.profileFree(value);
            }
        }
    }
}

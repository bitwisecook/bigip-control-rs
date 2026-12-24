// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Locale;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * Compares a manifest with a saved configuration, and shows the steps of the change. The program reads
 * the current state from an SCF. It does not connect to a device, and it changes nothing.
 */
public class BigipEstateReaders {
    public static void main(String[] args) throws Exception {
        if (args.length != 2 && args.length != 3) {
            throw new IllegalArgumentException("usage: BigipEstateReaders MANIFEST.json SNAPSHOT.scf [AUTHORITY]");
        }
        var authority = args.length == 3 ? args[2] : "east";
        // The manifest gives each device a name, its authority. Give a driver for each authority.
        // A live device can take the place of the archive.
        var snapshot = new ArchiveDriver(Connection.file(Path.of(args[1]))).withFormat(ArchiveFormat.SCF);
        // Read the objects of the manifest from the archive, and compare them with the manifest.
        var preview = Estate.preview(Path.of(args[0]), Map.of(authority, snapshot));
        // Show what the change does to each object: create, update or delete, or nothing.
        for (var step : preview.steps()) {
            var object = step.object();
            System.out.printf("preview %s %s %s%n", step.action().name().toLowerCase(Locale.ROOT),
                object.authority(), object.name());
        }
        // Show the objects that the program cannot compare, for example if the archive does not have a field.
        for (var diagnostic : preview.diagnostics()) {
            var object = diagnostic.object();
            System.out.printf("diagnostic %s %s: %s%n", object.authority(), object.name(), diagnostic.message());
        }
    }
}

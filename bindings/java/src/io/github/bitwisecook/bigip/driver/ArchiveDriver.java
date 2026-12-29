// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * The archive driver over a connection: a UCS, an SCF or a QKView. It is read-only, and it is not
 * part of a list of drivers.
 *
 * <pre>{@code
 * var archive = new ArchiveDriver(Connection.file(Path.of("east-a.ucs")));
 * var encrypted = archive.withFormat(ArchiveFormat.UCS).withPassphrase(SecretToken.named("east-a-ucs"));
 * }</pre>
 */
public final class ArchiveDriver extends Driver {
    private final Optional<ArchiveFormat> format;
    private final Optional<SecretToken> passphrase;

    /**
     * Makes the driver.
     *
     * @param connection a file or bytes
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the connection does not carry it
     */
    public ArchiveDriver(Connection connection) {
        this(connection, Optional.empty(), Optional.empty(), Optional.empty());
    }

    private ArchiveDriver(Connection connection, Optional<ArchiveFormat> format, Optional<SecretToken> passphrase,
                          Optional<String> name) {
        super(connection, name, pointer -> Native.archive(pointer,
            format.map(ArchiveFormat::nativeName).map(text -> NativeText.encode(text, "format")).orElse(null),
            passphrase.map(token -> NativeText.encode(token.secret(), "secret")).orElse(null),
            passphrase.flatMap(SecretToken::source).map(text -> NativeText.encode(text, "source")).orElse(null),
            passphrase.flatMap(SecretToken::version).map(text -> NativeText.encode(text, "version")).orElse(null)));
        this.format = format;
        this.passphrase = passphrase;
    }

    /**
     * Returns a copy that refuses an archive of another format. Without this, the driver infers the
     * format.
     *
     * @param format expected format
     * @return the new driver
     */
    public ArchiveDriver withFormat(ArchiveFormat format) {
        return new ArchiveDriver(connection(), Optional.of(Objects.requireNonNull(format, "format")), passphrase, name());
    }

    /**
     * Returns a copy with the passphrase of an encrypted UCS. The resolver of the providers gives the
     * value when the first read opens the file, and never for a plain archive.
     *
     * @param passphrase token of the passphrase
     * @return the new driver
     */
    public ArchiveDriver withPassphrase(SecretToken passphrase) {
        return new ArchiveDriver(connection(), format, Optional.of(Objects.requireNonNull(passphrase, "passphrase")),
            name());
    }

    /**
     * Returns a copy with another name. An authority cannot have two drivers with one name. The name
     * is the source of each fact, and the journal keeps it for a recovery.
     *
     * @param name name
     * @return the new driver
     */
    public ArchiveDriver withName(String name) {
        return new ArchiveDriver(connection(), format, passphrase, Optional.of(Objects.requireNonNull(name, "name")));
    }

    /** {@return the expected format, if there is one} */
    public Optional<ArchiveFormat> format() { return format; }

    /** {@return the token of the passphrase, if there is one} */
    public Optional<SecretToken> passphrase() { return passphrase; }
}

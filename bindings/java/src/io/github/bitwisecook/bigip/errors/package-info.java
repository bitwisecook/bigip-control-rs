// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * The one taxonomy of errors. {@link io.github.bitwisecook.bigip.errors.BigipException} is
 * unchecked and sealed, and each subtype is one class of the taxonomy.
 *
 * <p>For an uncertain result, preserve the run and call
 * {@link io.github.bitwisecook.bigip.adaptor.Adaptor#recover()}. See the
 * <a href="../../../../../../bindings/java/docs/errors.html">worked Java recovery example</a>.
 *
 * <p>A wait that stops is not in this package. An interrupt of a blocking wait and a cancelled
 * future give the JDK {@link java.util.concurrent.CancellationException}. {@code orTimeout} gives
 * the JDK {@link java.util.concurrent.TimeoutException}. The run continues in both cases.
 */
package io.github.bitwisecook.bigip.errors;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Drivers translate adaptor requests to native protocol operations. A leaf such as
 * {@link RestDriver}, {@link TmshDriver} or {@link ArchiveDriver} uses a
 * {@link io.github.bitwisecook.bigip.transport.Connection} for its source.
 * Register one {@link Driver} per authority with the
 * {@link io.github.bitwisecook.bigip.adaptor.Adaptor adaptor}.
 *
 * <p><a href="../../../../../../docs/design/api/adapter.html#driver-composition-diagram">
 * <img src="../../../../../../docs/design/diagrams/driver-composition.svg" alt="One authority has a driver tree with an optional cache">
 * </a></p>
 *
 * <h2 id="java-driver-package-composition">Compose routes and choose read age</h2>
 * <p>{@link Driver#ordered(java.util.List)} retains its child drivers. Add a cache with
 * {@link Driver#cached(java.time.Duration,long)} and register the result for that authority.
 * The adaptor retains its own reference. Use
 * {@link io.github.bitwisecook.bigip.adaptor.Device#loadKept loadKept} to allow an earlier answer.
 *
 * <p><a href="Driver.html#java-driver-composition">Driver registration example</a> ·
 * <a href="../../../../../../bindings/java/docs/getting-started.html#read-a-saved-listener-and-tls-association">Run the saved listener exercise</a>
 */
package io.github.bitwisecook.bigip.driver;

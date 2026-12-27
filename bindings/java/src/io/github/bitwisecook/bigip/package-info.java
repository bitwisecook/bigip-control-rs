// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Reads BIG-IP configuration, and plans changes to it.
 *
 * <p>Each layer has a package, such as {@code io.github.bitwisecook.bigip.adaptor}. This package
 * has the client of the bridge program.
 *
 * <p>Start with the {@link io.github.bitwisecook.bigip.adaptor native adaptor package} to load a
 * saved listener or prepare a checked change. It needs Java 21 or newer.
 *
 * <p>{@link io.github.bitwisecook.bigip.model.Endpoint} parses addresses, and
 * {@link io.github.bitwisecook.bigip.driver.ArchiveDriver} reads saved configuration. These classes
 * and the front door use a native library, which must be on {@code java.library.path}.
 *
 * <p>Put a {@link io.github.bitwisecook.bigip.secret.SecretToken} in a plan in place of a secret. Only
 * the providers of an adaptor have a {@link io.github.bitwisecook.bigip.secret.SecretResolver}, and
 * a secret field of a transaction sends the value to a device.
 *
 * <p>{@link io.github.bitwisecook.bigip.driver.TmshDriver#read} reads any component of tmsh, and
 * {@link io.github.bitwisecook.bigip.driver.TmshWriter} changes a device through it.
 *
 * <p>{@link io.github.bitwisecook.bigip.Client} sends requests of the binding protocol
 * to the bigip-control-bridge program.
 *
 * <pre>{@code
 * var client = new io.github.bitwisecook.bigip.Client("bigip-control-bridge");
 * var response = client.invoke(
 *     "{\"version\":1,\"operation\":\"monitor_policy\",\"input\":\"/Common/tcp\"}");
 * }</pre>
 *
 * <p>Use a JSON library to make the request and to read the reply. The reply contains a
 * result or an error. If the process fails, the client throws an exception.
 */
package io.github.bitwisecook.bigip;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Reads BIG-IP configuration, and plans changes to it.
 *
 * <p>Each layer has a package, such as {@code io.github.bitwisecook.bigip.adaptor}. This package
 * has the client of the bridge program.
 *
 * <p>{@link io.github.bitwisecook.bigip.adaptor.Adaptor} is the front door: it loads views of a
 * device and changes it through a transaction. It needs Java 21.
 *
 * <p>{@link io.github.bitwisecook.bigip.model.Endpoint} parses addresses,
 * {@link io.github.bitwisecook.bigip.adaptor.Archive} reads saved configuration and
 * {@link io.github.bitwisecook.bigip.adaptor.ReadSession} reads a device. These classes use a
 * native library, which must be on {@code java.library.path}.
 *
 * <p>Put a {@link io.github.bitwisecook.bigip.secret.SecretToken} in a plan in place of a secret. Only
 * the providers of an adaptor have a {@link io.github.bitwisecook.bigip.secret.SecretResolver}, and
 * a secret field of a transaction sends the value to a device.
 *
 * <p>{@link io.github.bitwisecook.bigip.adaptor.ReadSession#tmsh} reads any component of tmsh, and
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

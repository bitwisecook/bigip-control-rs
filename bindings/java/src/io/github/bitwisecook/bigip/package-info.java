// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

/**
 * Reads BIG-IP configuration, and plans changes to it.
 *
 * <p>{@link io.github.bitwisecook.bigip.Endpoint} parses addresses,
 * {@link io.github.bitwisecook.bigip.Archive} reads saved configuration and
 * {@link io.github.bitwisecook.bigip.ReadSession} reads a device. These classes use a
 * native library, which must be on {@code java.library.path}.
 *
 * <p>Put a {@link io.github.bitwisecook.bigip.SecretToken} in a plan in place of a secret. Only
 * a session has a {@link io.github.bitwisecook.bigip.SecretResolver}, and
 * {@link io.github.bitwisecook.bigip.ReadSession#writeSecret} sends the value to a device.
 *
 * <p>{@link io.github.bitwisecook.bigip.ReadSession#tmsh} reads any component of tmsh, and
 * {@link io.github.bitwisecook.bigip.TmshWriter} changes a device through it.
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
